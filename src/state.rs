use std::{sync::Arc, time::Duration};

use axum::extract::FromRef;
use better_auth_port::{Auth, AuthConfig};
use sqlx::{Connection, MySqlPool, mysql::MySqlPoolOptions};

use crate::{Config, logs::Logs};

const MAX_DATABASE_CONNECTIONS: u32 = 20;
const DATABASE_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections idle for longer are checked before use, which costs an extra round trip.
const TRUSTED_IDLE_TIME: Duration = Duration::from_secs(5);

#[derive(Clone, FromRef)]
pub struct AppState {
    pub database: MySqlPool,
    pub auth: Auth,
    pub logs: Logs,
    pub secrets: Arc<Secrets>,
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
        Ok(Self {
            auth: Auth::new(auth_config, database.clone()),
            logs: Logs::new(database.clone(), config.discord_webhook_url.clone()),
            secrets: Arc::new(Secrets {
                upload_server: config.upload_server_secret.clone(),
            }),
            database,
        })
    }
}
