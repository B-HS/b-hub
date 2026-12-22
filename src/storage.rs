use std::time::Duration;

use axum::body::Bytes;
use reqwest::{Method, Response, StatusCode, header::CONTENT_TYPE};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle, actions::ListObjectsV2};
use url::Url;

use crate::outbound::Outbound;

/// How long the signature of a request the server itself makes stays valid.
const REQUEST_SIGNATURE_LIFETIME: Duration = Duration::from_secs(300);
const REGION: &str = "auto";

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("object storage is not configured")]
    NotConfigured,
    #[error("object storage request failed: {0}")]
    Request(#[from] reqwest::Error),
    #[error("object storage answered {0}")]
    Status(StatusCode),
    #[error("object storage sent an unreadable list")]
    InvalidList,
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
        format!("{}/{key}", self.public_url)
    }

    /// Stores an object and returns its public address.
    pub async fn upload(&self, key: &str, body: impl Into<Bytes>, content_type: &str) -> Result<String, StorageError> {
        let Access { bucket, credentials } = self.access()?;
        let url = bucket.put_object(Some(credentials), key).sign(REQUEST_SIGNATURE_LIFETIME);
        let request = self
            .outbound
            .request(Method::PUT, url)
            .header(CONTENT_TYPE, content_type)
            .body(body.into());
        successful(request.send().await?)?;
        Ok(self.public_url(key))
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
            .get(self.temporary_url(key, REQUEST_SIGNATURE_LIFETIME)?)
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

    fn access(&self) -> Result<&Access, StorageError> {
        self.access.as_ref().ok_or(StorageError::NotConfigured)
    }
}

fn successful(response: Response) -> Result<Response, StorageError> {
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(StorageError::Status(response.status()))
    }
}
