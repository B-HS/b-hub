use std::{env, path::PathBuf, str::FromStr};

use sentry::types::Dsn;
use url::Url;

use crate::{auth::ProviderCredentials, iidx::IidxConfig, lazy::LazyConfig, rbms::RbmsConfig, storage::StorageConfig, trip::TripConfig};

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
/// Where files were opened before. Posts and mails that were sent still have these addresses, so they stay open.
pub const FORMER_STORAGE_URLS: [&str; 1] = [DEFAULT_STORAGE_PUBLIC_URL];
const DEFAULT_MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// The only folder that the container can write to is the home of its user.
const DEFAULT_UPLOAD_DIRECTORY: &str = "/home/nonroot/uploads";
/// The largest file fits, and leaves some room to the others.
const DEFAULT_UPLOAD_DISK_BYTES: u64 = 12 * 1024 * 1024 * 1024;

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
    /// Encrypts the credentials of AI providers.
    pub ai_encryption_key: Option<String>,
    /// Encrypts the passwords of mail accounts.
    pub mail_encryption_key: Option<String>,
    /// Shared with whatever starts the scheduled jobs. Without one, no job starts.
    pub cron_secret: Option<String>,
    /// Signs what permits browsers to send files. Without it, no files are taken.
    pub upload_server_secret: Option<String>,
    /// The largest file that somebody can send.
    pub max_upload_bytes: u64,
    /// Where files wait until they are stored.
    pub upload_directory: PathBuf,
    /// How much of the disk all of them may take together.
    pub upload_disk_bytes: u64,
    /// Shared with the collector of trender, which signs what it sends.
    pub trender_webhook_secret: Option<String>,
    pub google_drive_root_folder_id: String,
    pub discord_webhook_url: Option<Url>,
    /// Only counts on the site of the memos. Without it that shows no maps.
    pub apple_maps_token: Option<String>,
    /// Without it nothing asks Apple for anything.
    pub apple_key: Option<AppleKey>,
    /// What Apple knows the weather in the memos by.
    pub apple_weather_service_id: Option<String>,
    /// Receives the errors that this server did not expect.
    pub sentry_dsn: Option<Dsn>,
    pub storage: Option<StorageConfig>,
    pub storage_public_url: String,
    /// Keeps the fonts that badges needed between restarts.
    pub font_directory: Option<PathBuf>,
    /// Replaces every external service in tests.
    pub stand_in: Option<Url>,
    /// Applications that are off whatever the database says.
    pub domains_off: Vec<String>,
    pub apps: AppConfigs,
}

/// The settings of the applications. One of them that cannot be read only keeps its own application from working.
pub struct AppConfigs {
    pub lazy: Result<LazyConfig, ConfigError>,
    pub iidx: Result<IidxConfig, ConfigError>,
    pub trip: Result<TripConfig, ConfigError>,
    pub rbms: Result<RbmsConfig, ConfigError>,
}

#[cfg(test)]
impl Default for AppConfigs {
    fn default() -> Self {
        Self {
            lazy: Ok(LazyConfig::default()),
            iidx: Ok(IidxConfig::default()),
            trip: Ok(TripConfig::default()),
            rbms: Ok(RbmsConfig::default()),
        }
    }
}

impl AppConfigs {
    fn from_env() -> Self {
        Self {
            lazy: LazyConfig::from_env(),
            iidx: IidxConfig::from_env(),
            trip: TripConfig::from_env(),
            rbms: RbmsConfig::from_env(),
        }
    }
}

/// Signs what the hub asks Apple for.
#[derive(Clone)]
pub struct AppleKey {
    pub team_id: String,
    pub key_id: String,
    /// The content of the file that Apple hands out once.
    pub private_key: String,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            port: optional("PORT")?.unwrap_or(DEFAULT_PORT),
            base_url: required("BASE_URL")?,
            database_url: database_url()?,
            auth_secret: required("BETTER_AUTH_SECRET")?,
            cookie_domain: optional("COOKIE_DOMAIN")?,
            trusted_origins: trusted_origins()?,
            console_url: optional("CONSOLE_URL")?,
            caldav_public_url: optional("CALDAV_PUBLIC_URL")?,
            github: provider("GITHUB_CLIENT_ID", "GITHUB_CLIENT_SECRET", &[])?,
            google: provider("GOOGLE_CLIENT_ID", "GOOGLE_CLIENT_SECRET", &GOOGLE_SCOPES)?,
            ai_encryption_key: optional("AI_ENCRYPTION_KEY")?,
            mail_encryption_key: optional("MAIL_ENCRYPTION_KEY")?,
            cron_secret: optional("CRON_SECRET")?,
            upload_server_secret: optional("UPLOAD_SERVER_SECRET")?,
            max_upload_bytes: optional("MAX_UPLOAD_SIZE_BYTES")?.unwrap_or(DEFAULT_MAX_UPLOAD_BYTES),
            upload_directory: optional("UPLOAD_DIRECTORY")?.unwrap_or_else(|| DEFAULT_UPLOAD_DIRECTORY.into()),
            upload_disk_bytes: optional("UPLOAD_DISK_BYTES")?.unwrap_or(DEFAULT_UPLOAD_DISK_BYTES),
            trender_webhook_secret: optional("TRENDER_WEBHOOK_SECRET")?,
            google_drive_root_folder_id: optional("GDRIVE_ROOT_FOLDER_ID")?.unwrap_or_default(),
            discord_webhook_url: optional("DISCORD_WEBHOOK_URL")?,
            apple_maps_token: optional("APPLE_MAPS_TOKEN")?,
            apple_key: apple_key()?,
            apple_weather_service_id: optional("APPLE_WEATHER_SERVICE_ID")?,
            sentry_dsn: optional("SENTRY_DSN")?,
            storage: storage()?,
            storage_public_url: optional("R2_CUSTOM_DOMAIN")?
                .or(optional("R2_CUSTOME_DOMAIN")?)
                .unwrap_or_else(|| DEFAULT_STORAGE_PUBLIC_URL.to_owned()),
            font_directory: optional("FONT_DIRECTORY")?,
            stand_in: optional("UPSTREAM_ORIGIN")?,
            domains_off: comma_separated("HUB_DOMAINS_OFF")?,
            apps: AppConfigs::from_env(),
        })
    }
}

/// The only setting that changing the structure of the database needs.
pub fn database_url() -> Result<String, ConfigError> {
    required("DATABASE_URL")
}

fn trusted_origins() -> Result<Vec<Url>, ConfigError> {
    let origins = comma_separated("TRUSTED_ORIGINS")?;
    origins
        .iter()
        .map(|origin| origin.parse().map_err(|_| ConfigError::Invalid("TRUSTED_ORIGINS")))
        .collect()
}

fn comma_separated(name: &'static str) -> Result<Vec<String>, ConfigError> {
    let list: String = optional(name)?.unwrap_or_default();
    let items = list.split(',').map(str::trim).filter(|item| !item.is_empty());
    Ok(items.map(str::to_owned).collect())
}

pub fn provider(id: &'static str, secret: &'static str, scopes: &[&str]) -> Result<Option<ProviderCredentials>, ConfigError> {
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

/// Part of a key is as good as none, because the hub does without it.
fn apple_key() -> Result<Option<AppleKey>, ConfigError> {
    let ids = optional("APPLE_TEAM_ID")?.zip(optional("APPLE_KEY_ID")?);
    Ok(ids
        .zip(optional("APPLE_PRIVATE_KEY")?)
        .map(|((team_id, key_id), private_key)| AppleKey {
            team_id,
            key_id,
            private_key,
        }))
}

/// Reads a setting. One without content counts as missing.
pub fn optional<T: FromStr>(name: &'static str) -> Result<Option<T>, ConfigError> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| value.parse().map_err(|_| ConfigError::Invalid(name)))
        .transpose()
}

pub fn required<T: FromStr>(name: &'static str) -> Result<T, ConfigError> {
    optional(name)?.ok_or(ConfigError::Missing(name))
}

#[cfg(test)]
mod tests {
    const EXAMPLE: &str = include_str!("../.env.example");
    const TEST_SERVER: &str = include_str!("../deploy/compose.yml");
    const IMAGE: &str = include_str!("../Dockerfile");
    /// What the test server may set for itself. Nothing here may change or sign anything that production uses.
    const SHARED: [&str; 30] = [
        "AI_ENCRYPTION_KEY",
        "BETTER_AUTH_SECRET",
        "CALDAV_PUBLIC_URL",
        "CONSOLE_URL",
        "DATABASE_URL",
        "GDRIVE_ROOT_FOLDER_ID",
        "GITHUB_CLIENT_ID",
        "GITHUB_CLIENT_SECRET",
        "GOOGLE_CLIENT_ID",
        "GOOGLE_CLIENT_SECRET",
        "HUB_DOMAINS_OFF",
        "IIDX_EXTENSION_ORIGINS",
        "IIDX_PUBLIC_URL",
        "LAZY_PUBLIC_URL",
        "MAIL_ENCRYPTION_KEY",
        "MAX_UPLOAD_SIZE_BYTES",
        "R2_BUCKET",
        "R2_CUSTOM_DOMAIN",
        "RBMS_PUBLIC_URL",
        "RBMS_REQUIRE_BUILD_HASH",
        "RBMS_RULES_VERSION",
        "RBMS_SERVER_VERSION",
        "SENTRY_DSN",
        "TRENDER_WEBHOOK_SECRET",
        "TRIP_PUBLIC_URL",
        "TRIP_R2_BUCKET",
        "TRIP_R2_PUBLIC_BASE_URL",
        "TRUSTED_ORIGINS",
        "UPLOAD_DIRECTORY",
        "UPLOAD_DISK_BYTES",
    ];

    /// The allocator reads these when the server starts, so nothing in the server can set them.
    #[test]
    fn the_image_makes_the_allocator_give_memory_back() {
        let settings: Vec<_> = IMAGE
            .lines()
            .filter_map(|line| line.strip_prefix("ENV "))
            .flat_map(str::split_whitespace)
            .collect();
        for name in ["MALLOC_ARENA_MAX=", "MALLOC_MMAP_THRESHOLD_=", "MALLOC_TRIM_THRESHOLD_="] {
            assert!(settings.iter().any(|setting| setting.starts_with(name)), "{name}");
        }
    }

    #[test]
    fn the_test_server_decides_about_every_setting() {
        let names = EXAMPLE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='));
        let undecided: Vec<_> = names
            .map(|(name, _)| name)
            .filter(|name| !SHARED.contains(name) && !TEST_SERVER.contains(&format!("\n            {name}: ")))
            .collect();
        assert!(
            undecided.is_empty(),
            "set these in deploy/compose.yml, or share them if they cannot harm production: {undecided:?}"
        );
    }
}
