use std::{env, str::FromStr};

use url::Url;

const DEFAULT_PORT: u16 = 9999;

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
            stand_in: optional("UPSTREAM_ORIGIN")?,
        })
    }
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
