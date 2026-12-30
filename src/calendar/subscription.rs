use chrono::TimeDelta;
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use super::Calendar;
use crate::{
    error::{AppError, InvalidField, Result},
    extract::Reason,
    time::Timestamp,
    token,
};

const DEFAULT_NAME: &str = "Schedule";
/// What applications call a calendar that has no name.
const NAME_IN_APPLICATIONS: &str = "My Calendar";
const MAX_NAME_LENGTH: usize = 255;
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
    pub created_at: Timestamp,
}

impl Subscription {
    /// What applications call the calendar.
    pub fn shown_name(&self) -> &str {
        self.name.as_deref().unwrap_or(NAME_IN_APPLICATIONS)
    }
}

#[derive(Default, Deserialize)]
pub struct NewSubscription {
    pub name: Option<String>,
}

#[derive(Deserialize, Validate)]
pub struct SubscriptionChanges {
    #[garde(length(chars, min = 1, max = MAX_NAME_LENGTH))]
    name: String,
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
            created_at: Timestamp::now(),
        }
    }
}

macro_rules! select_subscription {
    ($condition:literal $(+ $more:literal)*, $($argument:expr),+) => {
        sqlx::query_as!(
            Subscription,
            "SELECT subscription.user_id, subscription.token, subscription.ics_token, subscription.name, subscription.ctag, user.timezone,
                    subscription.is_active AS `is_active: bool`,
                    subscription.last_accessed_at, subscription.created_at
             FROM calendar_subscription AS subscription
             JOIN user ON user.id = subscription.user_id
             WHERE "
                + $condition
                $(+ $more)*,
            $($argument),+
        )
    };
}

/// Finds the calendar that an address opens, unless it was turned off or its user is banned.
macro_rules! select_open_subscription {
    ($condition:literal, $token:expr) => {
        select_subscription!(
            "subscription.is_active
               AND NOT (COALESCE(user.banned, FALSE) AND (user.ban_expires IS NULL OR user.ban_expires >= ?)) AND "
                + $condition,
            Timestamp::now(),
            $token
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
        if new.name.as_ref().is_some_and(|name| name.chars().count() > MAX_NAME_LENGTH) {
            let too_long = InvalidField::new("name", Reason::TooLong).with_limit(MAX_NAME_LENGTH);
            return Err(AppError::invalid_fields(vec![too_long]));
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

    /// Renames a calendar. Subscribed clients learn the new name when they notice that something has changed.
    pub async fn change_subscription(&self, user_id: &str, SubscriptionChanges { name }: SubscriptionChanges) -> Result<Subscription> {
        let mut calendar = self.begin_change(user_id).await?;
        sqlx::query!("UPDATE calendar_subscription SET name = ? WHERE user_id = ?", name, user_id)
            .execute(calendar.connection())
            .await?;
        calendar.notify_clients();
        calendar.finish().await?;
        self.subscription(user_id).await
    }

    /// Finds the calendar that a calendar application has access to.
    pub async fn authenticate(&self, token: &str) -> Result<Subscription> {
        let subscription = select_open_subscription!("subscription.token = ?", token)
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
        select_open_subscription!("subscription.ics_token = ?", ics_token)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::CalendarSubscriptionNotFound)
    }

    /// Closes the address for calendar applications and opens another one. A calendar that was turned off stays that way.
    pub async fn replace_token(&self, user_id: &str) -> Result<Subscription> {
        sqlx::query!(
            "UPDATE calendar_subscription SET token = ?, updated_at = ? WHERE user_id = ?",
            token::generate(),
            Timestamp::now(),
            user_id
        )
        .execute(&self.database)
        .await?;
        self.subscription(user_id).await
    }

    /// Does the same for the address that only shows the calendar.
    pub async fn replace_ics_token(&self, user_id: &str) -> Result<Subscription> {
        sqlx::query!(
            "UPDATE calendar_subscription SET ics_token = ?, updated_at = ? WHERE user_id = ?",
            token::generate(),
            Timestamp::now(),
            user_id
        )
        .execute(&self.database)
        .await?;
        self.subscription(user_id).await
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
