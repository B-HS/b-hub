use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    access::{self, Action, Resource},
    error::{AppError, Result},
    time::Timestamp,
};

/// What users get until an administrator decides otherwise. Visitors get as much at the addresses that are open to everybody.
pub const DEFAULT_PER_MINUTE: u32 = 60;
pub const MAX_PER_MINUTE: u32 = 10_000;

/// How many requests the programs of a user may send together. Administrators decide it, and have no limit themselves.
#[derive(Clone)]
pub struct ApiLimits {
    database: MySqlPool,
}

/// What administrators have decided.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiLimitOverview {
    default_per_minute: u32,
    max_per_minute: u32,
    /// Only those with a limit of their own.
    users: Vec<UserLimit>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserLimit {
    user_id: String,
    user_email: String,
    per_minute: u32,
    /// Whether the limit does not count at the moment, because the user is an administrator.
    is_unlimited: bool,
    updated_at: Timestamp,
}

/// The limit that counts for somebody with these roles, or `None` when there is none. Whoever may set limits is not held to one.
pub fn effective(roles: Option<&str>, own: Option<u32>, default: Option<u32>) -> Option<u32> {
    let sets_limits = access::allows(roles, Resource::ApiToken, Action::Write);
    (!sets_limits).then(|| own.or(default).unwrap_or(DEFAULT_PER_MINUTE))
}

impl ApiLimits {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    async fn default(&self) -> sqlx::Result<u32> {
        let stored = sqlx::query_scalar!("SELECT requests_per_minute FROM api_limit_default");
        Ok(stored.fetch_optional(&self.database).await?.unwrap_or(DEFAULT_PER_MINUTE))
    }

    /// The limit of one user, as [`effective`] tells it.
    pub async fn of(&self, user_id: &str, roles: Option<&str>) -> sqlx::Result<Option<u32>> {
        let own = sqlx::query_scalar!("SELECT requests_per_minute FROM api_limit WHERE user_id = ?", user_id);
        let own = own.fetch_optional(&self.database);
        let (own, default) = tokio::try_join!(own, self.default())?;
        Ok(effective(roles, own, Some(default)))
    }

    pub async fn overview(&self) -> sqlx::Result<ApiLimitOverview> {
        let rows = sqlx::query!(
            r#"
            SELECT api_limit.user_id, user.email, user.role, api_limit.requests_per_minute AS per_minute,
                   api_limit.updated_at AS "updated_at: Timestamp"
            FROM api_limit JOIN user ON user.id = api_limit.user_id
            ORDER BY user.email, user.id
            "#
        );
        let (rows, default_per_minute) = tokio::try_join!(rows.fetch_all(&self.database), self.default())?;
        let users = rows.into_iter().map(|row| UserLimit {
            is_unlimited: effective(row.role.as_deref(), None, None).is_none(),
            user_id: row.user_id,
            user_email: row.email,
            per_minute: row.per_minute,
            updated_at: row.updated_at,
        });
        Ok(ApiLimitOverview {
            default_per_minute,
            max_per_minute: MAX_PER_MINUTE,
            users: users.collect(),
        })
    }

    /// Changes the limit of everybody who has none of their own.
    pub async fn change_default(&self, per_minute: u32) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO api_limit_default (id, requests_per_minute, updated_at) VALUES (1, ?, ?) AS new
             ON DUPLICATE KEY UPDATE requests_per_minute = new.requests_per_minute, updated_at = new.updated_at",
            per_minute,
            Timestamp::now()
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Gives a user a limit of their own, or takes it away so that the default counts again.
    pub async fn change(&self, user_id: &str, per_minute: Option<u32>) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        // Requests about the same user wait for each other here, so none of them undoes the other.
        sqlx::query!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(AppError::NotFound)?;
        match per_minute {
            Some(per_minute) => sqlx::query!(
                "INSERT INTO api_limit (user_id, requests_per_minute, updated_at) VALUES (?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE requests_per_minute = new.requests_per_minute, updated_at = new.updated_at",
                user_id,
                per_minute,
                Timestamp::now()
            ),
            None => sqlx::query!("DELETE FROM api_limit WHERE user_id = ?", user_id),
        }
        .execute(&mut *transaction)
        .await?;
        Ok(transaction.commit().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spares_administrators() {
        for (roles, own, default, expected) in [
            (None, None, None, Some(DEFAULT_PER_MINUTE)),
            (Some("user"), None, Some(30), Some(30)),
            (Some("user"), Some(5), Some(30), Some(5)),
            (Some("editor,operator"), None, Some(30), Some(30)),
            (Some("admin"), None, Some(30), None),
            (Some("admin"), Some(5), Some(30), None),
            (Some("editor,admin"), Some(5), None, None),
            (Some("Admin"), None, None, Some(DEFAULT_PER_MINUTE)),
        ] {
            assert_eq!(effective(roles, own, default), expected, "{roles:?} {own:?} {default:?}");
        }
    }
}
