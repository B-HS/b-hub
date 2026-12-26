//! How much of the AI services players may use, as an administrator and they themselves decide.

use serde::Serialize;

use super::{Ai, Provider};
use crate::{rbms::error::Result, time::Timestamp};

/// There is only one row with the limits of everybody.
const EVERYBODY: &str = "global";
const DAILY_CALLS: i32 = 30;
const CONCURRENT_RUNS: i32 = 1;

/// The limits of everybody who has none of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OperatorLimits {
    pub daily_calls: i32,
    pub concurrent_runs: i32,
    pub default_monthly_token_limit: Option<i64>,
    pub updated_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UserSetting {
    pub monthly_token_limit: Option<i64>,
    /// Which service answers if there are keys for several.
    pub default_provider: Option<Provider>,
    pub updated_at: Option<i64>,
}

/// What applies to one player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct EffectiveLimits {
    pub daily_calls: i32,
    pub concurrent_runs: i32,
    pub monthly_token_limit: Option<i64>,
}

impl Default for OperatorLimits {
    fn default() -> Self {
        Self {
            daily_calls: DAILY_CALLS,
            concurrent_runs: CONCURRENT_RUNS,
            default_monthly_token_limit: None,
            updated_at: None,
        }
    }
}

impl Ai {
    pub async fn operator_limits(&self) -> Result<OperatorLimits> {
        let limits = sqlx::query_as!(
            OperatorLimits,
            r#"SELECT daily_calls, concurrent_runs, default_monthly_token_limit, updated_at AS "updated_at?"
               FROM rbms_ai_setting WHERE id = ?"#,
            EVERYBODY
        );
        Ok(limits.fetch_optional(&self.database).await?.unwrap_or_default())
    }

    /// Changes the limits of everybody. The administrator does not need a game account, whose id would be remembered.
    pub async fn set_operator_limits(&self, limits: OperatorLimits, account_id: Option<&str>) -> Result<OperatorLimits> {
        let now = Timestamp::now().millis();
        let stored = sqlx::query!(
            "INSERT INTO rbms_ai_setting (id, daily_calls, concurrent_runs, default_monthly_token_limit, updated_at, updated_by_account_id)
             VALUES (?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE daily_calls = new.daily_calls, concurrent_runs = new.concurrent_runs,
                default_monthly_token_limit = new.default_monthly_token_limit, updated_at = new.updated_at,
                updated_by_account_id = new.updated_by_account_id",
            EVERYBODY,
            limits.daily_calls,
            limits.concurrent_runs,
            limits.default_monthly_token_limit,
            now,
            account_id
        );
        stored.execute(&self.database).await?;
        Ok(OperatorLimits {
            updated_at: Some(now),
            ..limits
        })
    }

    pub async fn user_setting(&self, account_id: &str) -> Result<UserSetting> {
        let row = sqlx::query!(
            "SELECT monthly_token_limit, default_provider, updated_at FROM rbms_ai_user_setting WHERE account_id = ?",
            account_id
        );
        let row = row.fetch_optional(&self.database).await?;
        Ok(row.map_or_else(UserSetting::default, |row| UserSetting {
            monthly_token_limit: row.monthly_token_limit,
            default_provider: row.default_provider.and_then(|provider| provider.parse().ok()),
            updated_at: Some(row.updated_at),
        }))
    }

    pub async fn set_user_setting(&self, account_id: &str, setting: UserSetting) -> Result<UserSetting> {
        let now = Timestamp::now().millis();
        let stored = sqlx::query!(
            "INSERT INTO rbms_ai_user_setting (account_id, monthly_token_limit, default_provider, updated_at) VALUES (?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE monthly_token_limit = new.monthly_token_limit, default_provider = new.default_provider,
                updated_at = new.updated_at",
            account_id,
            setting.monthly_token_limit,
            setting.default_provider.map(Provider::name),
            now
        );
        stored.execute(&self.database).await?;
        Ok(UserSetting {
            updated_at: Some(now),
            ..setting
        })
    }

    /// The monthly limit of a player counts before the one of everybody, even if it is higher.
    pub async fn limits(&self, account_id: &str) -> Result<EffectiveLimits> {
        let operator = self.operator_limits().await?;
        let user = self.user_setting(account_id).await?;
        Ok(EffectiveLimits {
            daily_calls: operator.daily_calls,
            concurrent_runs: operator.concurrent_runs,
            monthly_token_limit: user.monthly_token_limit.or(operator.default_monthly_token_limit),
        })
    }
}
