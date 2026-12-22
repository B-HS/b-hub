use chrono::TimeDelta;
use mongodb::bson::doc;
use serde::{Deserialize, Serialize};

use super::{Metrics, log::to_bson_date};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const QUOTA_WINDOW: TimeDelta = TimeDelta::days(1);
const LAST_USED_PRECISION: TimeDelta = TimeDelta::minutes(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, strum::AsRefStr, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Scope {
    /// May only send reports.
    #[default]
    Client,
    Admin,
}

/// A token that was accepted.
#[derive(Clone, Debug)]
pub struct MetricsToken {
    pub id: i32,
    pub alias: String,
    pub scope: Scope,
    daily_limit: i32,
}

pub struct NewMetricsToken {
    pub alias: String,
    pub scope: Scope,
    pub lifetime: Option<TimeDelta>,
    pub daily_limit: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenSummary {
    pub id: i32,
    pub alias: String,
    pub scope: String,
    pub daily_limit: i32,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

impl Metrics {
    pub async fn authenticate(&self, token: &str) -> Result<MetricsToken> {
        let now = Timestamp::now();
        let token = sqlx::query!(
            "SELECT id, alias, scope, daily_limit, last_used_at FROM metrics_token
             WHERE token = ? AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at >= ?)",
            token::hash(token),
            now
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MetricsTokenInvalid)?;

        if token
            .last_used_at
            .is_none_or(|last_used_at| now - last_used_at >= LAST_USED_PRECISION)
        {
            let database = self.database.clone();
            self.background.write("metrics token usage", async move {
                sqlx::query!("UPDATE metrics_token SET last_used_at = ? WHERE id = ?", now, token.id)
                    .execute(&database)
                    .await?;
                Ok(())
            });
        }
        Ok(MetricsToken {
            id: token.id,
            alias: token.alias,
            scope: token.scope.parse().unwrap_or_default(),
            daily_limit: token.daily_limit,
        })
    }

    /// Fails when the token has already sent as many reports as it may in a day.
    pub async fn check_quota(&self, token: &MetricsToken) -> Result<()> {
        let since = to_bson_date(Timestamp::now() - QUOTA_WINDOW);
        let limit = u64::try_from(token.daily_limit).unwrap_or_default();
        let sent = self
            .logs
            .count_documents(doc! { "tokenId": token.id, "receivedAt": { "$gte": since } })
            .limit(limit.max(1))
            .await?;
        if sent >= limit {
            return Err(AppError::MetricsTokenRateLimit);
        }
        Ok(())
    }

    pub async fn tokens(&self) -> sqlx::Result<Vec<TokenSummary>> {
        sqlx::query_as!(
            TokenSummary,
            "SELECT id, alias, scope, daily_limit, expires_at, last_used_at, revoked_at, created_at
             FROM metrics_token ORDER BY created_at DESC, id DESC"
        )
        .fetch_all(&self.database)
        .await
    }

    /// Creates a token and returns it with its identifier. Only its hash is stored.
    pub async fn create_token(&self, new: NewMetricsToken) -> sqlx::Result<(u64, String)> {
        let token = token::generate();
        let inserted = sqlx::query!(
            "INSERT INTO metrics_token (token, alias, scope, daily_limit, expires_at) VALUES (?, ?, ?, COALESCE(?, DEFAULT(daily_limit)), ?)",
            token::hash(&token),
            new.alias,
            new.scope.as_ref(),
            new.daily_limit,
            new.lifetime.map(|lifetime| Timestamp::now() + lifetime)
        )
        .execute(&self.database)
        .await?;
        Ok((inserted.last_insert_id(), token))
    }

    /// Returns whether the token exists.
    pub async fn revoke_token(&self, id: i32) -> sqlx::Result<bool> {
        let updated = sqlx::query!("UPDATE metrics_token SET revoked_at = ? WHERE id = ?", Timestamp::now(), id)
            .execute(&self.database)
            .await?;
        Ok(updated.rows_affected() > 0)
    }
}
