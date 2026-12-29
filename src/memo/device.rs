//! The devices on which a user hears of something. Applications set their own alarms and say how far, so the hub only tells those who
//! do not know it yet.

use std::time::Duration;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use uuid::Uuid;

use super::{Memo, notification::Notification};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
    web_push::{Delivered, MAX_MESSAGE_BYTES, Subscription},
};

const MAX_NAME_CHARS: usize = 100;
const MAX_ENDPOINT_BYTES: usize = 2048;
/// A device that has not been there for longest makes room.
const MAX_DEVICES: usize = 20;
/// Whoever turns their computer on later than this finds it in the list.
const LIFETIME: Duration = Duration::from_hours(24);
/// How long a topic can be.
const TOPIC_CHARS: usize = 32;
const MAX_TITLE_CHARS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Platform {
    Web,
    Ios,
    Android,
    Macos,
    Windows,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct DeviceState {
    platform: Platform,
    #[garde(length(chars, max = MAX_NAME_CHARS))]
    #[serde(default)]
    name: String,
    /// What the browser gives when the user allows notifications.
    #[garde(inner(custom(can_be_reached)))]
    #[serde(default)]
    subscription: Option<Subscription>,
    /// Up to which change the application has set its own alarms.
    #[serde(default)]
    armed_seq: u64,
    /// And up to when.
    #[serde(default)]
    armed_until: Option<Timestamp>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    id: String,
    platform: Platform,
    name: String,
    /// Whether the hub can tell it something while it is closed.
    is_reachable: bool,
    armed_seq: u64,
    armed_until: Option<Timestamp>,
    last_used_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceList {
    items: Vec<Device>,
    /// With what browsers subscribe.
    web_push_key: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    is_delivered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

fn can_be_reached(subscription: &Subscription, (): &()) -> garde::Result {
    if subscription.endpoint.len() <= MAX_ENDPOINT_BYTES && subscription.is_valid() {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Memo {
    pub async fn devices(&self, user_id: &str) -> Result<DeviceList> {
        let items = sqlx::query_as!(
            Device,
            r#"SELECT id, platform AS "platform: Platform", name, subscription IS NOT NULL AS "is_reachable!: bool", armed_seq, armed_until, last_used_at
               FROM memo_device WHERE user_id = ? ORDER BY last_used_at DESC, id"#,
            user_id
        );
        Ok(DeviceList {
            items: items.fetch_all(&self.database).await?,
            web_push_key: self.push_sender().ok().map(|sender| sender.public_key().to_owned()),
        })
    }

    /// Notes how a device is now. It says so whenever it is opened.
    pub async fn note_device(&self, user_id: &str, id: Uuid, device: DeviceState) -> Result<()> {
        let id = id.to_string();
        let hash = device.subscription.as_ref().map(|to| hex::encode(Sha256::digest(&to.endpoint)));
        let mut transaction = self.database.begin().await?;
        let owner = sqlx::query_scalar!("SELECT user_id FROM memo_device WHERE id = ? FOR UPDATE", id);
        if owner.fetch_optional(&mut *transaction).await?.is_some_and(|owner| owner != user_id) {
            return Err(AppError::MemoIdTaken);
        }
        // Somebody else has used the same browser before, or it has forgotten its name.
        sqlx::query!("DELETE FROM memo_device WHERE endpoint_hash = ? AND id <> ?", hash, id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!(
            "INSERT INTO memo_device (id, user_id, platform, name, endpoint_hash, subscription, armed_seq, armed_until, last_used_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE platform = new.platform, name = new.name, endpoint_hash = new.endpoint_hash,
                 subscription = new.subscription, armed_seq = new.armed_seq, armed_until = new.armed_until, last_used_at = new.last_used_at",
            id,
            user_id,
            device.platform,
            device.name,
            hash,
            device.subscription.as_ref().map(Json),
            device.armed_seq,
            device.armed_until,
            Timestamp::now()
        )
        .execute(&mut *transaction)
        .await?;
        let ids = sqlx::query_scalar!(
            "SELECT id FROM memo_device WHERE user_id = ? ORDER BY last_used_at DESC, id",
            user_id
        );
        for id in ids.fetch_all(&mut *transaction).await?.iter().skip(MAX_DEVICES) {
            sqlx::query!("DELETE FROM memo_device WHERE id = ?", id)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn forget_device(&self, user_id: &str, id: Uuid) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM memo_device WHERE id = ? AND user_id = ?", id.to_string(), user_id);
        if deleted.execute(&self.database).await?.rows_affected() == 0 {
            return Err(AppError::MemoDeviceNotFound);
        }
        Ok(())
    }

    /// Lets a device show something, so that the user sees whether it arrives.
    pub async fn try_device(&self, user_id: &str, id: Uuid) -> Result<Trial> {
        let id = id.to_string();
        let device = sqlx::query!(
            r#"SELECT subscription AS "subscription: Json<Subscription>" FROM memo_device WHERE id = ? AND user_id = ?"#,
            id,
            user_id
        );
        let device = device.fetch_optional(&self.database).await?.ok_or(AppError::MemoDeviceNotFound)?;
        let Some(Json(to)) = device.subscription else {
            return Ok(Trial {
                is_delivered: false,
                reason: Some("the device is not subscribed".to_owned()),
            });
        };
        let outcome = self.push(&id, &to, &json!({ "kind": "test" }), "test").await?;
        Ok(Trial {
            is_delivered: outcome == Delivered::Yes,
            reason: match outcome {
                Delivered::Yes => None,
                Delivered::Gone => Some("the browser is not subscribed anymore".to_owned()),
                Delivered::No(reason) => Some(reason),
            },
        })
    }

    async fn push(&self, device_id: &str, to: &Subscription, message: &Value, topic: &str) -> Result<Delivered> {
        let message = message.to_string();
        debug_assert!(message.len() <= MAX_MESSAGE_BYTES, "titles are cut");
        let outcome = self
            .push_sender()?
            .send(&self.outbound, to, message.as_bytes(), topic, LIFETIME)
            .await;
        match &outcome {
            Delivered::Yes => {}
            Delivered::Gone => {
                sqlx::query!(
                    "UPDATE memo_device SET subscription = NULL, endpoint_hash = NULL WHERE id = ?",
                    device_id
                )
                .execute(&self.database)
                .await?;
            }
            Delivered::No(reason) => tracing::warn!(reason, device_id, "a device could not be told"),
        }
        Ok(outcome)
    }

    /// Tells the devices of a user of something that has just come. Nobody waits for it, and the list has it anyway.
    pub(super) fn tell_devices(&self, user_id: &str, notification_id: u64) {
        let (memo, user_id) = (self.clone(), user_id.to_owned());
        self.background.spawn("memo-push", async move {
            if let Err(error) = memo.try_tell_devices(&user_id, notification_id).await {
                tracing::warn!(%error, "devices were not told of something");
            }
        });
    }

    async fn try_tell_devices(&self, user_id: &str, notification_id: u64) -> Result<()> {
        let Some(notification) = self.notification(user_id, notification_id).await? else {
            return Ok(());
        };
        let at = notification
            .data
            .as_ref()
            .and_then(|data| data["at"].as_str()?.parse::<Timestamp>().ok());
        let devices = sqlx::query!(
            r#"SELECT id, subscription AS "subscription!: Json<Subscription>" FROM memo_device AS device
               WHERE user_id = ? AND subscription IS NOT NULL AND NOT COALESCE(armed_until >= ? AND armed_seq >= (
                   SELECT seq FROM memo_change WHERE entity = 'schedule' AND entity_id = ? AND space_id = (
                       SELECT id FROM memo_space WHERE user_id = device.user_id
                   )
               ), FALSE)"#,
            user_id,
            at,
            notification.schedule_id
        );
        let topic = topic_of(&notification);
        let hides_titles = self.settings(user_id).await?.hides_titles;
        let message = message_of(&notification, hides_titles);
        for device in devices.fetch_all(&self.database).await? {
            self.push(&device.id, &device.subscription, &message, &topic).await?;
        }
        Ok(())
    }
}

/// What the device shows. It passes the servers of others, though none of them can read it.
fn message_of(notification: &Notification, hides_titles: bool) -> Value {
    // Whoever is invited does not see the page yet.
    let invited_to = notification.data.as_ref().and_then(|data| data["title"].as_str());
    let title = notification.page_title.as_deref().or(invited_to).filter(|_| !hides_titles);
    let title = title.map(|title| title.chars().take(MAX_TITLE_CHARS).collect::<String>());
    let mut data = notification.data.clone();
    if hides_titles && let Some(Json(Value::Object(data))) = &mut data {
        for name in ["title", "text"] {
            data.remove(name);
        }
    }
    json!({
        "kind": notification.kind,
        "notificationId": notification.id,
        "scheduleId": notification.schedule_id,
        "pageId": notification.page_id,
        "title": title,
        "data": data,
    })
}

/// A reminder that rings again takes the place of the last time.
fn topic_of(notification: &Notification) -> String {
    let reason = notification.schedule_id.clone().unwrap_or_else(|| notification.id.to_string());
    let mut topic = hex::encode(Sha256::digest(reason));
    topic.truncate(TOPIC_CHARS);
    topic
}
