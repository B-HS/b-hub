use std::{sync::Arc, time::Duration};

use axum::extract::FromRef;
use better_auth_port::{Auth, AuthConfig};
use sqlx::{Connection, MySqlPool, mysql::MySqlPoolOptions};

use crate::{
    Config,
    background::Background,
    logs::Logs,
    outbound::Outbound,
    weather::{Kma, WeatherKeys},
};

const MAX_DATABASE_CONNECTIONS: u32 = 20;
const DATABASE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections idle for longer are checked before use, which costs an extra round trip.
const TRUSTED_IDLE_TIME: Duration = Duration::from_secs(5);

pub type SharedKma = Arc<Kma>;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub background: Background,
    pub database: MySqlPool,
    pub auth: Auth,
    pub logs: Logs,
    pub secrets: Arc<Secrets>,
    pub kma: SharedKma,
    pub weather_keys: WeatherKeys,
}

pub struct Secrets {
    /// Shared with the upload server and the scheduler.
    pub upload_server: Option<String>,
}

impl AppState {
    pub fn new(config: &Config) -> Result<Self, sqlx::Error> {
        let database = MySqlPoolOptions::new()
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
            .connect_lazy(&config.database_url)?;
        let auth_config = AuthConfig {
            secret: config.auth_secret.clone(),
            use_secure_cookies: config.base_url.scheme() == "https",
        };
        let background = Background::default();
        let outbound = Outbound::new(config.stand_in.clone());
        Ok(Self {
            kma: Arc::new(Kma::new(config.kma_api_key.clone().unwrap_or_default(), outbound.clone())),
            weather_keys: WeatherKeys::new(database.clone(), background.clone()),
            auth: Auth::new(auth_config, database.clone()),
            logs: Logs::new(database.clone(), background.clone(), outbound, config.discord_webhook_url.clone()),
            secrets: Arc::new(Secrets {
                upload_server: config.upload_server_secret.clone(),
            }),
            database,
            background,
        })
    }
}
