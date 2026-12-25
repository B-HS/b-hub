//! What administrators see and change of the keys of all users.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{WeatherKeySummary, WeatherKeys};
use crate::{
    error::{AppError, Result},
    listing::{Listing, MAX_LIMIT, Order, Paging, Until, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

/// Records of requests are read in bulk.
const MAX_REQUESTS: u32 = 200;
const DEFAULT_REQUESTS: u32 = 30;
const FIRST_FAILURE: i64 = 400;

fn default_requests() -> u32 {
    DEFAULT_REQUESTS
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum KeySort {
    #[default]
    CreatedAt,
    LastUsedAt,
    Usage,
}

impl KeySort {
    fn column(self) -> &'static str {
        match self {
            Self::CreatedAt => "weather_api_key.created_at",
            Self::LastUsedAt => "weather_api_key.last_used_at",
            Self::Usage => "today_usage",
        }
    }
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct KeyQuery {
    q: Option<String>,
    user_id: Option<String>,
    #[serde(default)]
    sort: KeySort,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct RequestQuery {
    q: Option<String>,
    status: Option<i32>,
    #[serde(default)]
    failed_only: bool,
    key_id: Option<i32>,
    user_id: Option<String>,
    from: Option<Timestamp>,
    to: Option<Until>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_requests")]
    #[garde(range(min = 1, max = MAX_REQUESTS))]
    limit: u32,
}

/// A key with the user it belongs to.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnedWeatherKey {
    user_id: String,
    user_email: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    key: WeatherKeySummary,
}

/// A request that was made with a key. Keys and users may be gone since.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct RecordedRequest {
    id: i32,
    key_id: Option<i32>,
    key_name: Option<String>,
    user_id: Option<String>,
    user_email: Option<String>,
    endpoint: String,
    nx: Option<i32>,
    ny: Option<i32>,
    status_code: i32,
    duration_ms: Option<i32>,
    error_code: Option<String>,
    ip: Option<String>,
    created_at: Timestamp,
}

impl WeatherKeys {
    pub async fn all_keys(&self, query: &KeyQuery) -> sqlx::Result<Page<OwnedWeatherKey>> {
        let listing = Listing {
            // Usage is counted over the same time as the quota of a key.
            columns: "weather_api_key.id, weather_api_key.user_id, user.email AS user_email, weather_api_key.name, \
                      weather_api_key.daily_limit, weather_api_key.expires_at, weather_api_key.last_used_at, weather_api_key.created_at, \
                      (SELECT COUNT(*) FROM weather_api_log \
                       WHERE weather_api_log.key_id = weather_api_key.id \
                         AND weather_api_log.created_at >= NOW() - INTERVAL 1 DAY) AS today_usage",
            from: "weather_api_key JOIN user ON user.id = weather_api_key.user_id",
            order: &query.order.by(query.sort.column(), "weather_api_key.id"),
        };
        listing
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["user.email", "weather_api_key.name"], query.q.as_deref());
                rows.equals("weather_api_key.user_id", query.user_id.clone());
            })
            .await
    }

    /// Deletes a key, whoever it belongs to.
    pub async fn delete_any(&self, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM weather_api_key WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    /// Lists requests. Who made them and from where is only for those who may look at users.
    pub async fn requests(&self, query: &RequestQuery, may_see_users: bool) -> sqlx::Result<Page<RecordedRequest>> {
        let listing = Listing {
            // With joins, the database would sort all requests instead of reading the latest ones from the index.
            columns: "weather_api_log.id, weather_api_log.key_id, \
                      (SELECT name FROM weather_api_key WHERE weather_api_key.id = weather_api_log.key_id) AS key_name, \
                      weather_api_log.user_id, (SELECT email FROM user WHERE user.id = weather_api_log.user_id) AS user_email, \
                      weather_api_log.endpoint, weather_api_log.nx, weather_api_log.ny, weather_api_log.status_code, \
                      weather_api_log.duration_ms, weather_api_log.error_code, weather_api_log.ip, weather_api_log.created_at",
            from: "weather_api_log",
            order: "weather_api_log.created_at DESC, weather_api_log.id DESC",
        };
        let mut requests: Page<RecordedRequest> = listing
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["weather_api_log.endpoint"], query.q.as_deref());
                rows.equals("weather_api_log.status_code", query.status);
                rows.at_least("weather_api_log.status_code", query.failed_only.then_some(FIRST_FAILURE));
                rows.equals("weather_api_log.key_id", query.key_id);
                rows.equals("weather_api_log.user_id", query.user_id.clone());
                rows.between("weather_api_log.created_at", query.from, query.to.map(Timestamp::from));
            })
            .await?;
        if !may_see_users {
            for request in &mut requests.items {
                request.user_email = None;
                request.ip = None;
            }
        }
        Ok(requests)
    }
}
