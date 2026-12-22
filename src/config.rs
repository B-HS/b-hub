use std::{env, str::FromStr};

use url::Url;

use crate::storage::StorageConfig;

const DEFAULT_PORT: u16 = 9999;
const DEFAULT_BUCKET: &str = "blog-cloud";
const DEFAULT_STORAGE_PUBLIC_URL: &str = "https://blogimg.gumyo.net";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("environment variable {0} is required")]
    Missing(&'static str),
    #[error("environment variable {0} is invalid")]
    Invalid(&'static str),
}

pub struct Config {
    pub port: u16,
    pub base_url: Url,
    pub database_url: String,
    pub auth_secret: String,
    /// Shared with the upload server and the scheduler.
    pub upload_server_secret: Option<String>,
    pub discord_webhook_url: Option<Url>,
    pub kma_api_key: Option<String>,
    pub mongodb_uri: Option<String>,
    pub storage: Option<StorageConfig>,
    pub storage_public_url: String,
    /// Replaces every external service in tests.
    pub stand_in: Option<Url>,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            port: optional("PORT")?.unwrap_or(DEFAULT_PORT),
            base_url: required("BASE_URL")?,
            database_url: required("DATABASE_URL")?,
            auth_secret: required("BETTER_AUTH_SECRET")?,
            upload_server_secret: optional("UPLOAD_SERVER_SECRET")?,
            discord_webhook_url: optional("DISCORD_WEBHOOK_URL")?,
            kma_api_key: optional("KMA_API_KEY")?,
            mongodb_uri: optional("MONGODB_URI")?,
            storage: storage()?,
            storage_public_url: optional("R2_CUSTOM_DOMAIN")?.unwrap_or_else(|| DEFAULT_STORAGE_PUBLIC_URL.to_owned()),
            stand_in: optional("UPSTREAM_ORIGIN")?,
        })
    }
}

fn storage() -> Result<Option<StorageConfig>, ConfigError> {
    let Some(endpoint) = optional("R2_END_POINT")? else {
        return Ok(None);
    };
    Ok(Some(StorageConfig {
        endpoint,
        access_key_id: required("R2_ACCESS_KEY_ID")?,
        secret_access_key: required("R2_SECRET_ACCESS_KEY")?,
        bucket: optional("R2_BUCKET")?.unwrap_or_else(|| DEFAULT_BUCKET.to_owned()),
    }))
}

fn optional<T: FromStr>(name: &'static str) -> Result<Option<T>, ConfigError> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| value.parse().map_err(|_| ConfigError::Invalid(name)))
        .transpose()
}

fn required<T: FromStr>(name: &'static str) -> Result<T, ConfigError> {
    optional(name)?.ok_or(ConfigError::Missing(name))
}
