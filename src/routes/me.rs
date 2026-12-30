use axum::{Router, extract::State, routing::get};
use chrono::TimeDelta;
use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    AppState, ai::Ai, drive::Drive, error::Result, extract::CurrentUser, mail::Mail, response::Success, spotify::Spotify, time::Timestamp,
};

/// How long before the end of a key its owner is told about it.
const EXPIRY_NOTICE: TimeDelta = TimeDelta::days(14);

pub fn router() -> Router<AppState> {
    Router::new().route("/overview", get(overview))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Service {
    is_configured: bool,
}

/// What this server is able to connect to at all.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Services {
    ai: Service,
    spotify: Service,
    google_mail: Service,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AiConnection {
    id: i32,
    provider: String,
    status: String,
    status_detail: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MailConnection {
    id: i32,
    email: String,
    is_active: bool,
    last_sync_at: Option<Timestamp>,
    last_sync_status: Option<String>,
}

#[derive(Serialize)]
struct StorageUsage {
    used: i64,
    total: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    api_tokens: i64,
    weather_keys: i64,
    spotify_keys: i64,
    widget_tokens: i64,
    spotify_accounts: i64,
    events: i64,
    calendar_groups: i64,
    folders: i64,
    assets: i64,
    resumes: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExpiringKey {
    kind: String,
    id: i32,
    name: Option<String>,
    expires_at: Timestamp,
}

#[derive(Serialize)]
struct Overview {
    services: Services,
    ai: Vec<AiConnection>,
    mail: Vec<MailConnection>,
    drive: StorageUsage,
    counts: Counts,
    expiring: Vec<ExpiringKey>,
}

async fn overview(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    State(ai): State<Ai>,
    State(spotify): State<Spotify>,
    State(mail): State<Mail>,
    State(drive): State<Drive>,
) -> Result<Success<Overview>> {
    let (connections, accounts, counts, expiring) = tokio::try_join!(
        ai.connections(&user.id),
        mail.accounts(&user.id),
        count_belongings(&database, &user.id),
        expiring_keys(&database, &user.id),
    )?;
    let quota = drive.quota(&user.id).await?;
    let service = |is_configured| Service { is_configured };
    let connections = connections.into_iter().map(|connection| AiConnection {
        id: connection.id,
        provider: connection.provider,
        status: connection.status,
        status_detail: connection.status_detail,
    });
    let accounts = accounts.into_iter().map(|account| MailConnection {
        id: account.id,
        email: account.email,
        is_active: account.is_active,
        last_sync_at: account.last_sync_at,
        last_sync_status: account.last_sync_status,
    });
    Ok(Success(Overview {
        services: Services {
            ai: service(ai.is_configured()),
            spotify: service(spotify.is_configured()),
            google_mail: service(mail.is_google_configured()),
        },
        ai: connections.collect(),
        mail: accounts.collect(),
        drive: StorageUsage {
            used: quota.used,
            total: quota.total,
        },
        counts,
        expiring,
    }))
}

async fn count_belongings(database: &MySqlPool, user_id: &str) -> sqlx::Result<Counts> {
    sqlx::query_as!(
        Counts,
        r#"
        SELECT (SELECT COUNT(*) FROM api_token WHERE user_id = user.id) AS "api_tokens!",
               (SELECT COUNT(*) FROM weather_api_key WHERE user_id = user.id) AS "weather_keys!",
               (SELECT COUNT(*) FROM spotify_api_keys WHERE user_id = user.id) AS "spotify_keys!",
               (SELECT COUNT(*) FROM spotify_widget_tokens WHERE user_id = user.id) AS "widget_tokens!",
               (SELECT COUNT(*) FROM spotify_accounts WHERE user_id = user.id) AS "spotify_accounts!",
               (SELECT COUNT(*) FROM calendar_event WHERE user_id = user.id) AS "events!",
               (SELECT COUNT(*) FROM calendar_group WHERE user_id = user.id) AS "calendar_groups!",
               (SELECT COUNT(*) FROM drive_folders WHERE user_id = user.id) AS "folders!",
               (SELECT COUNT(*) FROM cloud_assets WHERE user_id = user.id AND purpose IN ('drive', 'memo')) AS "assets!",
               (SELECT COUNT(*) FROM resumes WHERE user_id = user.id) AS "resumes!"
        FROM user
        WHERE id = ?
        "#,
        user_id
    )
    .fetch_one(database)
    .await
}

/// Finds the keys that still work, but not for much longer.
async fn expiring_keys(database: &MySqlPool, user_id: &str) -> sqlx::Result<Vec<ExpiringKey>> {
    let now = Timestamp::now();
    sqlx::query_as!(
        ExpiringKey,
        r#"
        SELECT kind AS "kind!", id AS "id!", name, expires_at AS "expires_at!"
        FROM (SELECT 'apiToken' AS kind, id, user_id, name, expires_at FROM api_token
              UNION ALL
              SELECT 'weatherKey', id, user_id, name, expires_at FROM weather_api_key
              UNION ALL
              SELECT 'spotifyKey', id, user_id, name, expires_at FROM spotify_api_keys) AS issued
        WHERE user_id = ? AND expires_at BETWEEN ? AND ?
        ORDER BY expires_at, kind, id
        "#,
        user_id,
        now,
        now + EXPIRY_NOTICE
    )
    .fetch_all(database)
    .await
}
