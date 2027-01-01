use std::{sync::Arc, time::Duration};

use axum::body::Bytes;
use percent_encoding::{AsciiSet, percent_decode_str, utf8_percent_encode};
use reqwest::{
    Body, Method, RequestBuilder, Response, StatusCode,
    header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle, actions::ListObjectsV2};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};
use url::Url;

use crate::{
    filename,
    outbound::{self, Outbound, SendError},
    spool::SpooledFile,
    uri::COMPONENT,
};

/// How long the signature of a request the server itself makes stays valid.
const REQUEST_SIGNATURE_LIFETIME: Duration = Duration::from_secs(300);
const REGION: &str = "auto";
const KIB: usize = 1024;
/// How much content may be in memory at once. The largest files fit, but only one of them.
pub const ROOM: usize = 32 * 1024 * KIB;
/// How long somebody waits until there is room for an object.
const PATIENCE: Duration = Duration::from_secs(10);
const COPY_SOURCE: &str = "x-amz-copy-source";
const METADATA_DIRECTIVE: &str = "x-amz-metadata-directive";
const REPLACE_METADATA: &str = "REPLACE";
/// Makes browsers save an object instead of showing it.
const SAVE_ONLY: &str = "attachment";
/// Types that browsers run scripts in, or that make them look into the content for one of those. All that end in `+xml` do so too.
const PAGE_TYPES: [&str; 7] = [
    "text/html",
    "text/xml",
    "text/xsl",
    "application/xml",
    "application/unknown",
    "unknown/unknown",
    "multipart/x-mixed-replace",
];
/// The characters that are escaped in addresses of objects. Slashes separate the parts of a key there as well.
const KEY: &AsciiSet = &COMPONENT.remove(b'/');

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("object storage is not configured")]
    NotConfigured,
    #[error("object storage request failed: {0}")]
    Request(#[source] reqwest::Error),
    #[error("object storage answered {0}")]
    Status(StatusCode),
    #[error("object storage did not take a file")]
    Stalled,
    #[error("object storage sent an unreadable list")]
    InvalidList,
    #[error("object storage did not finish a copy")]
    UnfinishedCopy,
    /// Nothing is wrong with the storage. This server keeps too many objects in memory already.
    #[error("there was no room for the content of an object")]
    NoRoom,
}

impl From<reqwest::Error> for StorageError {
    /// Leaves out the address, because failures are logged and its signature opens the object to everybody who reads that.
    fn from(error: reqwest::Error) -> Self {
        Self::Request(error.without_url())
    }
}

impl From<SendError> for StorageError {
    fn from(error: SendError) -> Self {
        match error {
            SendError::Request(error) => error.into(),
            SendError::Stalled => Self::Stalled,
        }
    }
}

pub struct StorageConfig {
    pub endpoint: Url,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub bucket: String,
}

/// An S3 compatible object store.
#[derive(Clone)]
pub struct Storage {
    access: Option<Access>,
    outbound: Outbound,
    public_url: String,
    /// Where objects could be opened before. Texts may still say so.
    former_urls: Vec<String>,
    room: Arc<Semaphore>,
}

/// Room for content that is about to be read into memory.
pub struct Place(OwnedSemaphorePermit);

/// Content that takes room until nobody needs it anymore.
struct Held {
    content: Bytes,
    _place: OwnedSemaphorePermit,
}

impl AsRef<[u8]> for Held {
    fn as_ref(&self) -> &[u8] {
        &self.content
    }
}

impl Place {
    /// Puts content there, and gives back the room that it does not need.
    pub fn hold(self, content: impl Into<Bytes>) -> Bytes {
        let (mut place, content) = (self.0, content.into());
        drop(place.split(place.num_permits().saturating_sub(content.len().div_ceil(KIB))));
        Bytes::from_owner(Held { content, _place: place })
    }
}

#[derive(Clone)]
struct Access {
    bucket: Bucket,
    credentials: Credentials,
}

impl Storage {
    pub fn new(config: Option<StorageConfig>, public_url: String, outbound: Outbound) -> Self {
        let access = config.and_then(|config| {
            let bucket = Bucket::new(config.endpoint, UrlStyle::Path, config.bucket, REGION).ok()?;
            let credentials = Credentials::new(config.access_key_id, config.secret_access_key);
            Some(Access { bucket, credentials })
        });
        Self {
            access,
            outbound,
            public_url,
            former_urls: Vec::new(),
            room: Arc::new(Semaphore::new(ROOM / KIB)),
        }
    }

    /// Recognizes addresses from before the public address was another one.
    #[must_use]
    pub fn formerly_at(mut self, urls: impl IntoIterator<Item = String>) -> Self {
        self.former_urls = urls.into_iter().filter(|url| *url != self.public_url).collect();
        self
    }

    fn public_urls(&self) -> impl Iterator<Item = Url> {
        let urls = [&self.public_url].into_iter().chain(&self.former_urls);
        urls.filter_map(|url| Url::parse(url).ok())
    }

    /// The key of the object that an address leads to, whether that is a current address or a former one.
    pub fn key_of(&self, address: &str) -> Option<String> {
        let address = Url::parse(address).ok()?;
        let place = |url: &Url| (url.host_str().map(str::to_owned), url.port());
        let found = self.public_urls().find(|url| place(url) == place(&address))?;
        let key = address.path().strip_prefix(found.path())?.trim_start_matches('/');
        let key = percent_decode_str(key).decode_utf8().ok()?;
        (!key.is_empty()).then(|| key.into_owned())
    }

    pub fn bucket_name(&self) -> Option<&str> {
        self.access.as_ref().map(|access| access.bucket.name())
    }

    /// The address at which the content delivery network serves an object.
    pub fn public_url(&self, key: &str) -> String {
        format!("{}/{}", self.public_url, utf8_percent_encode(key, KEY))
    }

    /// Stores an object and returns its public address.
    pub async fn upload(&self, key: &str, body: impl Into<Bytes>, content_type: &str) -> Result<String, StorageError> {
        let request = self.put(key, content_type)?.body(body.into());
        successful(request.send().await?)?;
        Ok(self.public_url(key))
    }

    /// Does the same at a key that does not say what the object is called. Browsers still save it under its name.
    pub async fn upload_named(&self, key: &str, body: impl Into<Bytes>, content_type: &str, name: &str) -> Result<String, StorageError> {
        let request = self.outbound.request_patiently(Method::PUT, self.address_to_put(key)?);
        successful(describe_named(request, content_type, name).body(body.into()).send().await?)?;
        Ok(self.public_url(key))
    }

    /// Stores what another server sends, without keeping all of it in memory.
    pub async fn upload_response(&self, key: &str, content: Response, content_type: &str) -> Result<(), StorageError> {
        // Object storage only accepts content whose length is known from the beginning.
        let Some(length) = content.content_length() else {
            return self.upload(key, content.bytes().await?, content_type).await.map(drop);
        };
        let request = self
            .put(key, content_type)?
            .header(CONTENT_LENGTH, length)
            .body(Body::wrap_stream(content.bytes_stream()));
        successful(request.send().await?)?;
        Ok(())
    }

    /// Stores a file that has arrived here, without reading all of it into memory.
    pub async fn upload_file(&self, key: &str, file: &SpooledFile, content_type: &str) -> Result<(), StorageError> {
        let (content, progress) = file.stream();
        let request = self.outbound.request_to_send(Method::PUT, self.address_to_put(key)?);
        let request = describe(request, content_type)
            .header(CONTENT_LENGTH, file.size())
            .body(Body::wrap_stream(content));
        match outbound::send(request, &progress).await? {
            (status, _) if status.is_success() => Ok(()),
            (status, _) => Err(StorageError::Status(status)),
        }
    }

    /// Begins to store an object.
    fn put(&self, key: &str, content_type: &str) -> Result<RequestBuilder, StorageError> {
        let url = self.address_to_put(key)?;
        Ok(describe(self.outbound.request_patiently(Method::PUT, url), content_type))
    }

    fn address_to_put(&self, key: &str) -> Result<Url, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        Ok(bucket.put_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME))
    }

    /// Makes sure that browsers treat an object as what it is recorded as. Another server stored it with a type that was sent to
    /// it, which may be one that scripts run in. The headers of an object can only be changed by copying it onto itself, so this
    /// returns whether there is a new one.
    pub async fn correct_type(&self, key: &str, content_type: &str) -> Result<bool, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let url = bucket.head_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME);
        let response = self.outbound.request(Method::HEAD, url).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        let response = successful(response)?;
        let has = |name, value: &str| response.headers().get(name).is_some_and(|sent| sent == value);
        let is_harmless = has(CONTENT_DISPOSITION, SAVE_ONLY) || !can_run_scripts(content_type);
        if has(CONTENT_TYPE, content_type) && is_harmless {
            return Ok(false);
        }
        self.copy(key, key, content_type).await
    }

    /// Copies an object to another key, or onto itself, as something of a type. Returns whether there was one.
    pub async fn copy(&self, from: &str, to: &str, content_type: &str) -> Result<bool, StorageError> {
        self.copy_with(from, to, |request| describe(request, content_type)).await
    }

    /// Copies an object to a key that does not say what it is called. Browsers still save it under its name.
    pub async fn copy_named(&self, from: &str, to: &str, content_type: &str, name: &str) -> Result<bool, StorageError> {
        self.copy_with(from, to, |request| describe_named(request, content_type, name))
            .await
    }

    async fn copy_with(&self, from: &str, to: &str, describe: impl FnOnce(RequestBuilder) -> RequestBuilder) -> Result<bool, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let source = format!("/{}/{}", bucket.name(), utf8_percent_encode(from, KEY));
        let headers = [(COPY_SOURCE, source.as_str()), (METADATA_DIRECTIVE, REPLACE_METADATA)];
        let mut action = bucket.put_object(Some(credentials), to);
        for (name, value) in headers {
            action.headers_mut().insert(name, value.to_owned());
        }
        let mut request = self
            .outbound
            .request_patiently(Method::PUT, action.sign(REQUEST_SIGNATURE_LIFETIME))
            .header(CONTENT_LENGTH, 0);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = describe(request).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        // Copying can fail after the answer has begun, which then tells about it.
        if successful(response)?.text().await?.contains("<Error") {
            return Err(StorageError::UnfinishedCopy);
        }
        Ok(true)
    }

    /// How many bytes an object has. Returns `None` when it does not exist.
    pub async fn size_of(&self, key: &str) -> Result<Option<u64>, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let url = bucket.head_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME);
        let response = self.outbound.request(Method::HEAD, url).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = successful(response)?;
        // There is no body, so only the header tells.
        let size = response
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|size| size.to_str().ok()?.parse().ok());
        Ok(size)
    }

    pub async fn delete(&self, key: &str) -> Result<(), StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let url = bucket.delete_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME);
        successful(self.outbound.request(Method::DELETE, url).send().await?)?;
        Ok(())
    }

    /// Deletes an object whose record is deleted anyway. Failures are only logged.
    pub async fn delete_quietly(&self, key: &str) {
        if let Err(error) = self.delete(key).await {
            tracing::warn!(%error, key, "an object without a record could not be deleted");
        }
    }

    /// Opens an object for reading. Returns `None` when it does not exist.
    pub async fn open(&self, key: &str) -> Result<Option<Response>, StorageError> {
        let response = self
            .outbound
            .request_patiently(Method::GET, self.temporary_url(key, REQUEST_SIGNATURE_LIFETIME)?)
            .send()
            .await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        successful(response).map(Some)
    }

    /// Reads an object into memory, as soon as there is room for it.
    pub async fn read(&self, key: &str) -> Result<Option<Bytes>, StorageError> {
        let Some(response) = self.open(key).await? else {
            return Ok(None);
        };
        let size = response
            .content_length()
            .map_or(ROOM, |length| usize::try_from(length).unwrap_or(ROOM));
        let place = self.room_for(size).await?;
        Ok(Some(place.hold(response.bytes().await?)))
    }

    /// Waits until there is room for so much content, wherever it comes from. The largest takes all of it.
    pub async fn room_for(&self, bytes: usize) -> Result<Place, StorageError> {
        let size = u32::try_from(bytes.min(ROOM).div_ceil(KIB)).expect("the room is small");
        let place = timeout(PATIENCE, self.room.clone().acquire_many_owned(size)).await;
        Ok(Place(place.map_err(|_| StorageError::NoRoom)?.expect("nothing closes this")))
    }

    pub async fn list_keys(&self, prefix: &str) -> Result<Vec<String>, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let mut action = bucket.list_objects_v2(Some(credentials));
        action.with_prefix(prefix);
        let response = successful(self.outbound.get(action.sign(REQUEST_SIGNATURE_LIFETIME)).send().await?)?;
        let list = ListObjectsV2::parse_response(&response.text().await?).map_err(|_| StorageError::InvalidList)?;
        Ok(list.contents.into_iter().map(|object| object.key).collect())
    }

    /// Creates an address that gives anyone who has it access to an object for a while.
    pub fn temporary_url(&self, key: &str, lifetime: Duration) -> Result<Url, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        Ok(bucket.get_object(Some(credentials), key).sign(lifetime))
    }

    /// Creates an address at which anyone who has it can store an object for a while.
    pub fn upload_url(&self, key: &str, lifetime: Duration) -> Result<Url, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        Ok(bucket.put_object(Some(credentials), key).sign(lifetime))
    }

    /// Like [`Self::temporary_url`], but makes browsers save the object under a name instead of showing it.
    pub fn download_url(&self, key: &str, name: &str, lifetime: Duration) -> Result<Url, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let disposition = filename::international_attachment(name);
        let disposition = disposition.to_str().expect("escaped names are valid").to_owned();
        let mut action = bucket.get_object(Some(credentials), key);
        action.query_mut().insert("response-content-disposition", disposition);
        Ok(action.sign(lifetime))
    }

    fn access(&self) -> Result<&Access, StorageError> {
        self.access.as_ref().ok_or(StorageError::NotConfigured)
    }
}

/// Says what an object is. Its public address belongs to a site of the hub, where no scripts of users may run.
fn describe(request: RequestBuilder, content_type: &str) -> RequestBuilder {
    let request = request.header(CONTENT_TYPE, content_type);
    if can_run_scripts(content_type) {
        request.header(CONTENT_DISPOSITION, SAVE_ONLY)
    } else {
        request
    }
}

/// Does the same for an object whose key does not say what it is called.
fn describe_named(request: RequestBuilder, content_type: &str, name: &str) -> RequestBuilder {
    let disposition = if can_run_scripts(content_type) {
        filename::international_attachment(name)
    } else {
        filename::international_inline(name)
    };
    request.header(CONTENT_TYPE, content_type).header(CONTENT_DISPOSITION, disposition)
}

/// Browsers read a type with commas as a list and use the last one of it.
fn can_run_scripts(content_type: &str) -> bool {
    content_type.split([',', ';']).any(|part| {
        let part = part.trim().to_ascii_lowercase();
        part.ends_with("+xml") || PAGE_TYPES.contains(&part.as_str())
    })
}

fn successful(response: Response) -> Result<Response, StorageError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(StorageError::Status(response.status()))
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, http::Uri};
    use tokio::net::TcpListener;

    use super::*;
    use crate::error::AppError;

    fn storage() -> Storage {
        storage_at("https://account.r2.example.test")
    }

    fn storage_at(endpoint: &str) -> Storage {
        let config = StorageConfig {
            endpoint: endpoint.parse().unwrap(),
            access_key_id: "id".to_owned(),
            secret_access_key: "secret".to_owned(),
            bucket: "files".to_owned(),
        };
        Storage::new(Some(config), "https://cdn.example.test".to_owned(), Outbound::new(None))
    }

    #[test]
    fn finds_the_key_of_public_addresses_only() {
        let storage = storage().formerly_at(["https://old.example.test".to_owned(), "https://cdn.example.test".to_owned()]);
        for (address, key) in [
            ("https://cdn.example.test/a/b.webp?x=1", "a/b.webp"),
            ("http://old.example.test/a.webp", "a.webp"),
            ("https://cdn.example.test/%EA%B0%80%20b.webp", "가 b.webp"),
        ] {
            assert_eq!(storage.key_of(address).as_deref(), Some(key), "{address}");
        }
        for address in ["https://cdn.example.test/", "https://other.example.test/a.webp", "/a.webp", ""] {
            assert_eq!(storage.key_of(address), None, "{address}");
        }
        assert_eq!(storage.public_url("a.webp"), "https://cdn.example.test/a.webp");
    }

    /// Serves objects whose size is their name.
    async fn serve_objects() -> Storage {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let storage = storage_at(&format!("http://{}", listener.local_addr().unwrap()));
        let answer = async |uri: Uri| vec![b'a'; uri.path().rsplit('/').next().unwrap().parse().unwrap()];
        tokio::spawn(axum::serve(listener, Router::new().fallback(answer)).into_future());
        storage
    }

    #[tokio::test]
    async fn keeps_only_so_much_content_in_memory() {
        const LARGE: usize = ROOM / 2;
        let storage = serve_objects().await;
        let large = LARGE.to_string();
        let first = storage.read(&large).await.unwrap().unwrap();
        let second = storage.read(&large).await.unwrap().unwrap();
        assert_eq!((first.len(), second.len()), (LARGE, LARGE));

        // A part of the content keeps all of it.
        let part = second.slice(..1);
        drop(second);
        let refused = storage.read("1").await.unwrap_err();
        assert!(matches!(refused, StorageError::NoRoom));
        assert!(matches!(AppError::from(refused), AppError::ServiceUnavailable(_)));
        drop(part);
        assert_eq!(storage.read("1").await.unwrap().unwrap(), "a");
        drop(first);
        assert_eq!(storage.read(&(ROOM + 1).to_string()).await.unwrap().unwrap().len(), ROOM + 1);
    }

    #[tokio::test]
    async fn gives_back_the_room_that_content_does_not_need() {
        let storage = storage();
        let content = storage.room_for(ROOM).await.unwrap().hold(vec![b'a'; KIB + 1]);
        assert_eq!((content.len(), storage.room.available_permits()), (KIB + 1, ROOM / KIB - 2));
        let larger = storage.room_for(KIB).await.unwrap().hold(vec![b'a'; 3 * KIB]);
        assert_eq!(storage.room.available_permits(), ROOM / KIB - 3);
        drop((content, larger));
        assert_eq!(storage.room.available_permits(), ROOM / KIB);
    }

    #[test]
    fn escapes_every_part_of_a_public_address() {
        for (key, expected) in [
            ("blog/1.webp", "https://cdn.example.test/blog/1.webp"),
            ("users/1/a #1?.txt", "https://cdn.example.test/users/1/a%20%231%3F.txt"),
            (
                "users/1/보고서 100%.pdf",
                "https://cdn.example.test/users/1/%EB%B3%B4%EA%B3%A0%EC%84%9C%20100%25.pdf",
            ),
            ("", "https://cdn.example.test/"),
        ] {
            assert_eq!(storage().public_url(key), expected, "{key}");
        }
    }

    #[test]
    fn knows_what_scripts_run_in() {
        for content_type in [
            "image/svg+xml",
            "IMAGE/SVG+XML; charset=utf-8",
            "application/xhtml+xml",
            "application/xml",
            "text/xml",
            "application/rss+xml",
            "text/html",
            "text/plain; a, text/html",
            "unknown/unknown",
        ] {
            assert!(can_run_scripts(content_type), "{content_type}");
        }
        for content_type in [
            "image/png",
            "text/plain; charset=utf-8",
            "application/pdf",
            "application/octet-stream",
            "video/mp4",
        ] {
            assert!(!can_run_scripts(content_type), "{content_type}");
        }
    }

    #[tokio::test]
    async fn keeps_signed_addresses_out_of_failures() {
        // Nothing listens there.
        let storage = storage_at("http://127.0.0.1:1");
        let failures = [
            storage.delete("users/1/secret.txt").await.unwrap_err(),
            storage.copy("users/1/secret.txt", "users/1/a.txt", "text/plain").await.unwrap_err(),
            storage.correct_type("users/1/secret.txt", "text/plain").await.unwrap_err(),
            storage.open("users/1/secret.txt").await.unwrap_err(),
            storage.upload("users/1/secret.txt", "content", "text/plain").await.unwrap_err(),
        ];
        for failure in failures {
            let text = format!("{failure} {failure:?}");
            assert!(matches!(failure, StorageError::Request(_)), "{text}");
            for secret in ["X-Amz", "secret.txt", "files"] {
                assert!(!text.contains(secret), "{text}");
            }
        }
    }

    #[test]
    fn signs_under_which_name_an_object_is_saved() {
        let address = storage()
            .download_url("users/1/a.txt", "보고서 \"1\".txt", Duration::from_mins(5))
            .unwrap();
        let find = |name: &str| {
            address
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        assert_eq!(address.path(), "/files/users/1/a.txt");
        assert_eq!(find("X-Amz-Expires").as_deref(), Some("300"));
        assert_eq!(
            find("response-content-disposition").as_deref(),
            Some("attachment; filename=\"___ _1_.txt\"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C%20%221%22.txt")
        );
        assert!(find("X-Amz-Signature").is_some());
    }
}
