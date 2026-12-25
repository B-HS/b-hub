use std::{env, path::PathBuf, str::FromStr};

use sentry::types::Dsn;
use url::Url;

use crate::{auth::ProviderCredentials, storage::StorageConfig};

const DEFAULT_PORT: u16 = 9999;
/// Google sign-in also grants access to the mailbox and the files that this server manages for the user.
const GOOGLE_SCOPES: [&str; 6] = [
    "openid",
    "email",
    "profile",
    "https://www.googleapis.com/auth/gmail.modify",
    "https://www.googleapis.com/auth/gmail.send",
    "https://www.googleapis.com/auth/drive.file",
];
const DEFAULT_BUCKET: &str = "blog-cloud";
const DEFAULT_STORAGE_PUBLIC_URL: &str = "https://blogimg.gumyo.net";
const DEFAULT_MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024 * 1024;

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
    /// Shares the session with all sites below this domain.
    pub cookie_domain: Option<String>,
    pub trusted_origins: Vec<Url>,
    /// Where the pages for managing the hub are.
    pub console_url: Option<Url>,
    /// Where calendar applications find their calendars, if not at the base address.
    pub caldav_public_url: Option<Url>,
    pub github: Option<ProviderCredentials>,
    pub google: Option<ProviderCredentials>,
    pub spotify: Option<ProviderCredentials>,
    /// Encrypts the credentials of AI providers.
    pub ai_encryption_key: Option<String>,
    /// Encrypts the passwords of mail accounts.
    pub mail_encryption_key: Option<String>,
    /// Shared with the upload server and the scheduler.
    pub upload_server_secret: Option<String>,
    pub upload_server_url: String,
    /// The largest file that the upload server accepts.
    pub max_upload_bytes: u64,
    /// Shared with the collector of trender, which signs what it sends.
    pub trender_webhook_secret: Option<String>,
    pub google_drive_root_folder_id: String,
    pub discord_webhook_url: Option<Url>,
    pub kma_api_key: Option<String>,
    /// Receives the errors that this server did not expect.
    pub sentry_dsn: Option<Dsn>,
    pub mongodb_uri: Option<String>,
    pub storage: Option<StorageConfig>,
    pub storage_public_url: String,
    /// Keeps the fonts that badges needed between restarts.
    pub font_directory: Option<PathBuf>,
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
            cookie_domain: optional("COOKIE_DOMAIN")?,
            trusted_origins: trusted_origins()?,
            console_url: optional("CONSOLE_URL")?,
            caldav_public_url: optional("CALDAV_PUBLIC_URL")?,
            github: provider("GITHUB_CLIENT_ID", "GITHUB_CLIENT_SECRET", &[])?,
            google: provider("GOOGLE_CLIENT_ID", "GOOGLE_CLIENT_SECRET", &GOOGLE_SCOPES)?,
            ai_encryption_key: optional("AI_ENCRYPTION_KEY")?,
            mail_encryption_key: optional("MAIL_ENCRYPTION_KEY")?,
            spotify: provider("SPOTIFY_CLIENT_ID", "SPOTIFY_CLIENT_SECRET", &[])?,
            upload_server_secret: optional("UPLOAD_SERVER_SECRET")?,
            upload_server_url: optional("UPLOAD_SERVER_URL")?.unwrap_or_default(),
            max_upload_bytes: optional("MAX_UPLOAD_SIZE_BYTES")?.unwrap_or(DEFAULT_MAX_UPLOAD_BYTES),
            trender_webhook_secret: optional("TRENDER_WEBHOOK_SECRET")?,
            google_drive_root_folder_id: optional("GDRIVE_ROOT_FOLDER_ID")?.unwrap_or_default(),
            discord_webhook_url: optional("DISCORD_WEBHOOK_URL")?,
            kma_api_key: optional("KMA_API_KEY")?,
            sentry_dsn: optional("SENTRY_DSN")?,
            mongodb_uri: optional("MONGODB_URI")?,
            storage: storage()?,
            storage_public_url: optional("R2_CUSTOM_DOMAIN")?
                .or(optional("R2_CUSTOME_DOMAIN")?)
                .unwrap_or_else(|| DEFAULT_STORAGE_PUBLIC_URL.to_owned()),
            font_directory: optional("FONT_DIRECTORY")?,
            stand_in: optional("UPSTREAM_ORIGIN")?,
        })
    }
}

fn trusted_origins() -> Result<Vec<Url>, ConfigError> {
    let origins: String = optional("TRUSTED_ORIGINS")?.unwrap_or_default();
    origins
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(|origin| origin.parse().map_err(|_| ConfigError::Invalid("TRUSTED_ORIGINS")))
        .collect()
}

fn provider(id: &'static str, secret: &'static str, scopes: &[&str]) -> Result<Option<ProviderCredentials>, ConfigError> {
    let Some(client_id) = optional(id)? else {
        return Ok(None);
    };
    Ok(Some(ProviderCredentials {
        client_id,
        client_secret: required(secret)?,
        scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
    }))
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
