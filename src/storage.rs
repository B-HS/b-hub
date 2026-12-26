use std::time::Duration;

use axum::body::Bytes;
use percent_encoding::{AsciiSet, utf8_percent_encode};
use reqwest::{
    Body, Method, RequestBuilder, Response, StatusCode,
    header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle, actions::ListObjectsV2};
use url::Url;

use crate::{filename, outbound::Outbound, uri::COMPONENT};

/// How long the signature of a request the server itself makes stays valid.
const REQUEST_SIGNATURE_LIFETIME: Duration = Duration::from_secs(300);
const REGION: &str = "auto";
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
    #[error("object storage sent an unreadable list")]
    InvalidList,
    #[error("object storage did not finish a copy")]
    UnfinishedCopy,
}

impl From<reqwest::Error> for StorageError {
    /// Leaves out the address, because failures are logged and its signature opens the object to everybody who reads that.
    fn from(error: reqwest::Error) -> Self {
        Self::Request(error.without_url())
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
        }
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

    /// Begins to store an object.
    fn put(&self, key: &str, content_type: &str) -> Result<RequestBuilder, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let url = bucket.put_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME);
        Ok(describe(self.outbound.request_patiently(Method::PUT, url), content_type))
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
        let response = describe(request, content_type).send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        // Copying can fail after the answer has begun, which then tells about it.
        if successful(response)?.text().await?.contains("<Error") {
            return Err(StorageError::UnfinishedCopy);
        }
        Ok(true)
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

    pub async fn read(&self, key: &str) -> Result<Option<Bytes>, StorageError> {
        match self.open(key).await? {
            Some(response) => Ok(Some(response.bytes().await?)),
            None => Ok(None),
        }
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
    use super::*;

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
