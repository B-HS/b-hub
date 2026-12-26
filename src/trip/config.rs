use url::Url;

use super::picture::PictureStorageConfig;
use crate::{
    config::{ConfigError, optional},
    storage::StorageConfig,
};

/// The settings of this application. All of them are optional, so that only what needs a missing one is unavailable. The hub starts
/// without the application when one of them cannot be read.
#[derive(Default)]
pub struct TripConfig {
    /// Where visitors find the application. Addresses are made with it, because requests can claim any host.
    pub public_url: Option<Url>,
    /// Where the pictures of the visitors are.
    pub pictures: Option<Box<PictureStorageConfig>>,
    /// Whether pictures that nothing shows are deleted. Deleted files never come back, so this has to be asked for.
    pub deletes_pictures: bool,
    /// Encrypts the keys that users have for AI services. While it is unusable, only the AI is off.
    pub encryption_key: Option<String>,
}

impl TripConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            public_url: optional("TRIP_PUBLIC_URL")?,
            pictures: pictures()?,
            deletes_pictures: optional("TRIP_DELETE_PICTURES")?.unwrap_or(false),
            encryption_key: optional("TRIP_APP_ENCRYPTION_KEY")?,
        })
    }
}

/// Without any one of the settings, nobody can upload anything.
fn pictures() -> Result<Option<Box<PictureStorageConfig>>, ConfigError> {
    let account: Option<String> = optional("TRIP_R2_ACCOUNT_ID")?;
    let access_key_id: Option<String> = optional("TRIP_R2_ACCESS_KEY_ID")?;
    let secret_access_key: Option<String> = optional("TRIP_R2_SECRET_ACCESS_KEY")?;
    let bucket: Option<String> = optional("TRIP_R2_BUCKET")?;
    let public_url: Option<Url> = optional("TRIP_R2_PUBLIC_BASE_URL")?;
    let (Some(account), Some(access_key_id), Some(secret_access_key), Some(bucket), Some(public_url)) =
        (account, access_key_id, secret_access_key, bucket, public_url)
    else {
        return Ok(None);
    };
    let endpoint = format!("https://{account}.r2.cloudflarestorage.com").parse();
    Ok(Some(Box::new(PictureStorageConfig {
        storage: StorageConfig {
            endpoint: endpoint.map_err(|_| ConfigError::Invalid("TRIP_R2_ACCOUNT_ID"))?,
            access_key_id,
            secret_access_key,
            bucket,
        },
        public_url: public_url.as_str().trim_end_matches('/').to_owned(),
    })))
}
