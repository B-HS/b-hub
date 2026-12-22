use chrono::TimeDelta;
use serde::Serialize;

use super::Logs;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const QUOTA_WINDOW: TimeDelta = TimeDelta::days(1);
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(1);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceKeySummary {
    id: i32,
    device_id: Option<String>,
    label: Option<String>,
    daily_limit: i32,
    last_used_at: Option<Timestamp>,
    revoked_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl Logs {
    /// Resolves a device key to the identity its events are stored under.
    pub async fn authenticate_device(&self, key: &str) -> Result<String> {
        let now = Timestamp::now();
        let key = sqlx::query!(
            r#"
            SELECT id, COALESCE(device_id, CONCAT('key:', id)) AS "identity!", daily_limit AS "daily_limit!", last_used_at,
                   (SELECT COUNT(*) FROM log_events
                    WHERE log_events.device_id = COALESCE(device_key.device_id, CONCAT('key:', device_key.id))
                      AND log_events.created_at >= ?) AS "used!: i64"
            FROM device_key
            WHERE token = ? AND revoked_at IS NULL
            "#,
            now - QUOTA_WINDOW,
            token::hash(key)
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::LogDeviceKeyInvalid)?;

        if key
            .last_used_at
            .is_none_or(|last_used_at| now - last_used_at >= LAST_USED_PRECISION)
        {
            sqlx::query!("UPDATE device_key SET last_used_at = ? WHERE id = ?", now, key.id)
                .execute(&self.database)
                .await?;
        }
        if key.used >= i64::from(key.daily_limit) {
            return Err(AppError::LogDeviceKeyRateLimit);
        }
        Ok(key.identity)
    }

    pub async fn device_keys(&self) -> sqlx::Result<Vec<DeviceKeySummary>> {
        sqlx::query_as!(
            DeviceKeySummary,
            "SELECT id, device_id, label, daily_limit, last_used_at, revoked_at, created_at
             FROM device_key ORDER BY created_at DESC, id DESC"
        )
        .fetch_all(&self.database)
        .await
    }

    /// Creates a key and returns it. Only its hash is stored.
    pub async fn create_device_key(&self, device_id: Option<&str>, label: Option<&str>) -> sqlx::Result<String> {
        let key = token::generate();
        sqlx::query!(
            "INSERT INTO device_key (token, device_id, label) VALUES (?, ?, ?)",
            token::hash(&key),
            device_id,
            label
        )
        .execute(&self.database)
        .await?;
        Ok(key)
    }

    pub async fn revoke_device_key(&self, id: i32) -> sqlx::Result<()> {
        sqlx::query!("UPDATE device_key SET revoked_at = ? WHERE id = ?", Timestamp::now(), id)
            .execute(&self.database)
            .await?;
        Ok(())
    }
}
