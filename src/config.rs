use std::env;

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
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let port = match env::var("PORT") {
            Ok(value) => value.parse().map_err(|_| ConfigError::Invalid("PORT"))?,
            Err(_) => DEFAULT_PORT,
        };
        Ok(Self {
            port,
            base_url: required("BASE_URL")?.parse().map_err(|_| ConfigError::Invalid("BASE_URL"))?,
            database_url: required("DATABASE_URL")?,
            auth_secret: required("BETTER_AUTH_SECRET")?,
        })
    }
}

fn required(name: &'static str) -> Result<String, ConfigError> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or(ConfigError::Missing(name))
}
