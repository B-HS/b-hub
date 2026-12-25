use std::{sync::Arc, time::Duration};

use axum::extract::FromRef;
use sqlx::{Connection, MySqlPool, mysql::MySqlPoolOptions};

use crate::{
    Config, PublicUrl,
    ai::Ai,
    api_token::ApiTokens,
    auth::{Auth, AuthConfig},
    background::Background,
    badge::Badges,
    blog::Blog,
    calendar::Calendar,
    console::Console,
    drive::{Drive, GoogleDrive, UploadConfig},
    logs::Logs,
    mail::{Mail, MailConfig},
    metrics::Metrics,
    outbound::Outbound,
    pages::Csrf,
    public_url::CaldavUrl,
    rate_limit::RateLimits,
    resume::Resumes,
    spotify::Spotify,
    storage::Storage,
    trender::Trender,
    weather::{Kma, WeatherKeys},
};

const MAX_DATABASE_CONNECTIONS: u32 = 20;
const DATABASE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections idle for longer are checked before use, which costs an extra round trip.
const TRUSTED_IDLE_TIME: Duration = Duration::from_secs(5);

/// Sites that may keep users signed in and send them here to sign in.
const TRUSTED_DOMAINS: [&str; 3] = ["gumyo.net", "hyns.dev", "seok.dev"];

pub type SharedKma = Arc<Kma>;
pub type SharedMetrics = Arc<Metrics>;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the database address is invalid")]
    Database(#[from] sqlx::Error),
    #[error("the metrics database address is invalid")]
    MetricsDatabase(#[from] mongodb::error::Error),
}

#[derive(Clone, FromRef)]
pub struct AppState {
    pub background: Background,
    pub database: MySqlPool,
    pub auth: Auth,
    pub logs: Logs,
    pub upload_server: Arc<UploadServer>,
    pub limits: Arc<RateLimits>,
    pub csrf: Csrf,
    pub public_url: PublicUrl,
    pub caldav_url: CaldavUrl,
    pub console: Console,
    pub badges: Badges,
    pub blog: Blog,
    pub calendar: Calendar,
    pub drive: Drive,
    pub spotify: Spotify,
    pub trender: Trender,
    pub ai: Ai,
    pub mail: Mail,
    pub kma: SharedKma,
    pub weather_keys: WeatherKeys,
    pub api_tokens: ApiTokens,
    pub resumes: Resumes,
    pub storage: Storage,
    /// Missing when no metrics database is configured.
    pub metrics: Option<SharedMetrics>,
}

/// The server that receives large files from browsers.
pub struct UploadServer {
    pub url: String,
    /// Shared with the upload server and the scheduler.
    pub secret: Option<String>,
}

/// Prepares connections to the database, which are opened when they are needed.
fn connect(database_url: &str) -> sqlx::Result<MySqlPool> {
    MySqlPoolOptions::new()
        .max_connections(MAX_DATABASE_CONNECTIONS)
        .acquire_timeout(DATABASE_ACQUIRE_TIMEOUT)
        .test_before_acquire(false)
        .before_acquire(|connection, metadata| {
            Box::pin(async move {
                if metadata.idle_for > TRUSTED_IDLE_TIME {
                    connection.ping().await?;
                }
                Ok(true)
            })
        })
        .connect_lazy(database_url)
}

impl AppState {
    pub async fn new(config: Config) -> Result<Self, StartError> {
        let database = connect(&config.database_url)?;
        let background = Background::default();
        let outbound = Outbound::new(config.stand_in);
        let storage = Storage::new(config.storage, config.storage_public_url, outbound.clone());
        let google_drive = GoogleDrive::new(
            database.clone(),
            outbound.clone(),
            config.google.clone(),
            config.google_drive_root_folder_id,
        );
        let public_url = PublicUrl::new(&config.base_url);
        let caldav_url = CaldavUrl::new(config.caldav_public_url.as_ref().unwrap_or(&config.base_url));
        let console = Console::new(config.console_url);
        let logs = Logs::new(database.clone(), background.clone(), outbound.clone(), config.discord_webhook_url);
        let ai = Ai::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            storage.clone(),
            logs.clone(),
            config.ai_encryption_key.as_deref(),
        );
        let mail = Mail::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            storage.clone(),
            MailConfig {
                google: config.google.clone(),
                encryption_secret: config.mail_encryption_key.as_deref(),
                state_secret: &config.auth_secret,
                public_url: public_url.clone(),
                console: console.clone(),
            },
        );
        let spotify = Spotify::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            config.spotify,
            &config.auth_secret,
            public_url.clone(),
            console.clone(),
        );
        let csrf = Csrf::new(&config.auth_secret);
        let auth_config = AuthConfig {
            base_url: config.base_url,
            secret: config.auth_secret,
            cookie_domain: config.cookie_domain,
            trusted_domains: TRUSTED_DOMAINS.map(str::to_owned).to_vec(),
            trusted_origins: config.trusted_origins,
            console: console.clone(),
            github: config.github,
            google: config.google,
        };
        let uploads = UploadConfig {
            server_url: &config.upload_server_url,
            max_bytes: config.max_upload_bytes,
        };
        let drive = Drive::new(database.clone(), background.clone(), storage.clone(), google_drive, &uploads);
        let mut metrics = None;
        if let Some(uri) = &config.mongodb_uri {
            let connected = Metrics::connect(uri, database.clone(), storage.clone(), background.clone()).await?;
            metrics = Some(Arc::new(connected));
        }
        Ok(Self {
            metrics,
            kma: Arc::new(Kma::new(config.kma_api_key.unwrap_or_default(), outbound.clone())),
            weather_keys: WeatherKeys::new(database.clone(), background.clone()),
            api_tokens: ApiTokens::new(database.clone()),
            resumes: Resumes::new(database.clone()),
            auth: Auth::new(auth_config, database.clone(), outbound.clone()),
            logs,
            ai,
            mail,
            upload_server: Arc::new(UploadServer {
                url: config.upload_server_url,
                secret: config.upload_server_secret,
            }),
            limits: Arc::default(),
            csrf,
            spotify,
            public_url,
            caldav_url,
            console,
            calendar: Calendar::new(database.clone(), background.clone()),
            badges: Badges::new(background.clone(), outbound.clone(), config.font_directory),
            blog: Blog::new(database.clone(), background.clone(), storage.clone()),
            trender: Trender::new(database.clone(), background.clone(), config.trender_webhook_secret),
            drive,
            storage,
            database,
            background,
        })
    }
}
