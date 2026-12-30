use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{FromRow, MySqlPool};

use super::Grid;
use crate::{
    background::Background,
    error::{AppError, Result},
    extract::first_address,
    sql,
    text::truncated,
    time::Timestamp,
    token,
};

/// As many keys as a user may have at the same time.
const MAX_KEYS: i64 = 20;
const QUOTA_WINDOW: TimeDelta = TimeDelta::days(1);
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(1);
const MAX_ENDPOINT_LENGTH: usize = 50;
const MAX_IP_LENGTH: usize = 45;
const MAX_USER_AGENT_LENGTH: usize = 512;

/// The keys that give devices and sites access to the weather API.
#[derive(Clone)]
pub struct WeatherKeys {
    pub(super) database: MySqlPool,
    background: Background,
}

/// A key that was accepted and has quota left.
#[derive(Clone)]
pub struct WeatherKey {
    id: i32,
    user_id: String,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct WeatherKeySummary {
    pub id: i32,
    pub name: Option<String>,
    pub daily_limit: i32,
    pub today_usage: i64,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

/// A new key. Only its hash is stored, so it cannot be shown again.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedWeatherKey {
    pub key: String,
    id: i32,
    name: Option<String>,
    daily_limit: i32,
    expires_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// A finished request, kept for quotas and statistics.
pub struct WeatherRequest {
    pub endpoint: String,
    /// The cell that the request was about, if it got that far.
    pub grid: Option<Grid>,
    pub status: u16,
    pub client_ip: Option<String>,
    pub user_agent: Option<String>,
    pub duration_ms: i32,
    pub error_code: Option<&'static str>,
}

impl WeatherKeys {
    pub fn new(database: MySqlPool, background: Background) -> Self {
        Self { database, background }
    }

    pub async fn authenticate(&self, key: &str) -> Result<WeatherKey> {
        let now = Timestamp::now();
        let key = sqlx::query!(
            r#"
            SELECT id AS "id!", user_id AS "user_id!", daily_limit AS "daily_limit!", expires_at, last_used_at,
                   (SELECT COUNT(*) FROM weather_api_log
                    WHERE weather_api_log.key_id = weather_api_key.id AND weather_api_log.created_at >= ?) AS "used!: i64"
            FROM weather_api_key
            WHERE token = ?
            "#,
            now - QUOTA_WINDOW,
            token::hash(key)
        )
        .fetch_optional(&self.database)
        .await?
        .filter(|key| key.expires_at.is_none_or(|expires_at| expires_at >= now))
        .ok_or(AppError::WeatherKeyInvalid)?;

        if key
            .last_used_at
            .is_none_or(|last_used_at| now - last_used_at >= LAST_USED_PRECISION)
        {
            self.touch(key.id, now);
        }
        if key.used >= i64::from(key.daily_limit) {
            return Err(AppError::WeatherKeyRateLimit);
        }
        Ok(WeatherKey {
            id: key.id,
            user_id: key.user_id,
        })
    }

    /// Records a request without delaying its response.
    pub fn record(&self, key: WeatherKey, request: WeatherRequest) {
        let database = self.database.clone();
        self.background.write("weather request", async move {
            let client_ip = request
                .client_ip
                .as_deref()
                .and_then(first_address)
                .map(|address| truncated(address, MAX_IP_LENGTH));
            sqlx::query!(
                "INSERT INTO weather_api_log (key_id, user_id, endpoint, nx, ny, status_code, ip, user_agent, duration_ms, error_code)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                key.id,
                key.user_id,
                truncated(&request.endpoint, MAX_ENDPOINT_LENGTH),
                request.grid.map(|grid| grid.x),
                request.grid.map(|grid| grid.y),
                request.status,
                client_ip,
                request.user_agent.as_deref().map(|agent| truncated(agent, MAX_USER_AGENT_LENGTH)),
                request.duration_ms,
                request.error_code
            )
            .execute(&database)
            .await?;
            Ok(())
        });
    }

    pub async fn list(&self, user_id: &str) -> sqlx::Result<Vec<WeatherKeySummary>> {
        sqlx::query_as!(
            WeatherKeySummary,
            r#"
            SELECT id AS "id!", name, daily_limit AS "daily_limit!",
                   (SELECT COUNT(*) FROM weather_api_log
                    WHERE weather_api_log.key_id = weather_api_key.id AND weather_api_log.created_at >= ?) AS "today_usage!: i64",
                   expires_at, last_used_at, created_at AS "created_at!"
            FROM weather_api_key
            WHERE user_id = ?
            ORDER BY id
            "#,
            Timestamp::now() - QUOTA_WINDOW,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    /// Creates a key, which works forever unless it is given a lifetime.
    pub async fn create(&self, user_id: &str, name: Option<&str>, lifetime: Option<TimeDelta>) -> Result<CreatedWeatherKey> {
        let mut transaction = sql::begin_for_user(&self.database, user_id).await?;
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM weather_api_key WHERE user_id = ?", user_id);
        if count.fetch_one(&mut *transaction).await? >= MAX_KEYS {
            return Err(AppError::CredentialLimitExceeded);
        }

        let key = token::generate();
        let created_at = Timestamp::now();
        let expires_at = lifetime.map(|lifetime| created_at + lifetime);
        let inserted = sqlx::query!(
            "INSERT INTO weather_api_key (user_id, token, name, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
            user_id,
            token::hash(&key),
            name,
            expires_at,
            created_at
        )
        .execute(&mut *transaction)
        .await?;
        let id = sql::new_id(&inserted);
        let daily_limit = sqlx::query_scalar!("SELECT daily_limit FROM weather_api_key WHERE id = ?", id)
            .fetch_one(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(CreatedWeatherKey {
            key,
            id,
            name: name.map(str::to_owned),
            daily_limit,
            expires_at,
            created_at,
        })
    }

    pub async fn delete(&self, user_id: &str, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM weather_api_key WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    pub async fn set_daily_limit(&self, id: i32, daily_limit: i32) -> Result<()> {
        let changed = sqlx::query!("UPDATE weather_api_key SET daily_limit = ? WHERE id = ?", daily_limit, id)
            .execute(&self.database)
            .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    fn touch(&self, id: i32, now: Timestamp) {
        let database = self.database.clone();
        self.background.write("weather key usage", async move {
            sqlx::query!("UPDATE weather_api_key SET last_used_at = ? WHERE id = ?", now, id)
                .execute(&database)
                .await?;
            Ok(())
        });
    }
}
