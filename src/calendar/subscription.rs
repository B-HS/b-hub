use chrono::TimeDelta;
use serde::Deserialize;
use uuid::Uuid;

use super::Calendar;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

const DEFAULT_NAME: &str = "Schedule";
/// Applications poll often, so most of their requests are not recorded.
const ACCESS_RECORD_INTERVAL: TimeDelta = TimeDelta::minutes(5);

/// Lets calendar applications read and change the calendar of a user with a secret address.
pub struct Subscription {
    pub user_id: String,
    pub token: String,
    /// Grants read access only.
    pub ics_token: String,
    pub name: Option<String>,
    pub ctag: String,
    pub timezone: String,
    pub is_active: bool,
    pub last_accessed_at: Option<Timestamp>,
}

#[derive(Default, Deserialize)]
pub struct NewSubscription {
    pub name: Option<String>,
}

#[cfg(test)]
impl Subscription {
    pub fn for_test(name: &str) -> Self {
        Self {
            user_id: "user".to_owned(),
            token: "token".to_owned(),
            ics_token: "ics-token".to_owned(),
            name: Some(name.to_owned()),
            ctag: "0".to_owned(),
            timezone: "Asia/Seoul".to_owned(),
            is_active: true,
            last_accessed_at: None,
        }
    }
}

macro_rules! select_subscription {
    ($condition:literal, $argument:expr) => {
        sqlx::query_as!(
            Subscription,
            "SELECT subscription.user_id, subscription.token, subscription.ics_token, subscription.name, subscription.ctag, user.timezone,
                    subscription.is_active AS `is_active: bool`,
                    subscription.last_accessed_at
             FROM calendar_subscription AS subscription
             JOIN user ON user.id = subscription.user_id
             WHERE "
                + $condition,
            $argument
        )
    };
}

impl Calendar {
    pub async fn subscription(&self, user_id: &str) -> Result<Subscription> {
        self.find_subscription(user_id).await?.ok_or(AppError::CalendarSubscriptionNotFound)
    }

    async fn find_subscription(&self, user_id: &str) -> sqlx::Result<Option<Subscription>> {
        select_subscription!("subscription.user_id = ?", user_id)
            .fetch_optional(&self.database)
            .await
    }

    /// Returns the subscription of a user, creating it when there is none.
    pub async fn subscribe(&self, user_id: &str, new: NewSubscription) -> Result<Subscription> {
        if let Some(existing) = self.find_subscription(user_id).await? {
            return Ok(existing);
        }
        sqlx::query!(
            "
            INSERT INTO calendar_subscription (id, user_id, token, ics_token, name)
            VALUES (?, ?, ?, ?, ?)
            ON DUPLICATE KEY UPDATE user_id = calendar_subscription.user_id
            ",
            Uuid::new_v4().to_string(),
            user_id,
            token::generate(),
            token::generate(),
            new.name.as_deref().unwrap_or(DEFAULT_NAME)
        )
        .execute(&self.database)
        .await?;
        self.subscription(user_id).await
    }

    /// Finds the calendar that a calendar application has access to.
    pub async fn authenticate(&self, token: &str) -> Result<Subscription> {
        let subscription = select_subscription!("subscription.token = ? AND subscription.is_active", token)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::CalendarSubscriptionNotFound)?;
        let now = Timestamp::now();
        if subscription
            .last_accessed_at
            .is_none_or(|last| now - last >= ACCESS_RECORD_INTERVAL)
        {
            self.record_access(token.to_owned(), now);
        }
        Ok(subscription)
    }

    pub async fn authenticate_reader(&self, ics_token: &str) -> Result<Subscription> {
        select_subscription!("subscription.ics_token = ? AND subscription.is_active", ics_token)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::CalendarSubscriptionNotFound)
    }

    pub async fn replace_token(&self, user_id: &str) -> Result<String> {
        let token = token::generate();
        let updated = sqlx::query!(
            "UPDATE calendar_subscription SET token = ?, updated_at = ? WHERE user_id = ?",
            token,
            Timestamp::now(),
            user_id
        )
        .execute(&self.database)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(AppError::CalendarSubscriptionNotFound);
        }
        Ok(token)
    }

    pub async fn replace_ics_token(&self, user_id: &str) -> Result<String> {
        let token = token::generate();
        let updated = sqlx::query!(
            "UPDATE calendar_subscription SET ics_token = ?, updated_at = ? WHERE user_id = ?",
            token,
            Timestamp::now(),
            user_id
        )
        .execute(&self.database)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(AppError::CalendarSubscriptionNotFound);
        }
        Ok(token)
    }

    fn record_access(&self, token: String, now: Timestamp) {
        let database = self.database.clone();
        self.background.write("calendar access", async move {
            sqlx::query!(
                "UPDATE calendar_subscription SET last_accessed_at = ?, updated_at = ? WHERE token = ?",
                now,
                now,
                token
            )
            .execute(&database)
            .await
            .map(drop)
        });
    }
}
