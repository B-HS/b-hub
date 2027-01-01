//! The devices on which a user hears of something. Applications set their own alarms and say how far, so the hub only tells those who
//! do not know it yet.

use std::time::Duration;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use uuid::Uuid;

use super::{Memo, alert, notification::Notification};
use crate::{
    apns::{self, Manner},
    error::{AppError, Result},
    extract::Reason,
    text::truncated,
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
    /// What an application from Apple gives instead of it.
    #[garde(dive)]
    #[serde(default)]
    apns: Option<apns::Address>,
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

/// A device to which something goes.
struct Reachable {
    id: String,
    subscription: Option<Json<Subscription>>,
    apns: Option<Json<apns::Address>>,
}

/// What goes there, as each of them wants it.
struct News<'a> {
    of_browsers: Value,
    of_apps: Value,
    /// Of several with the same topic, only the last one counts.
    topic: &'a str,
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
            r#"SELECT id, platform AS "platform: Platform", name, armed_seq, armed_until, last_used_at,
                      (subscription IS NOT NULL OR (? AND apns IS NOT NULL)) AS "is_reachable!: bool"
               FROM memo_device WHERE user_id = ? ORDER BY last_used_at DESC, id"#,
            self.app_sender.is_some(),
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
        // An application has no use for what browsers get.
        let subscription = device.subscription.filter(|_| device.apns.is_none());
        let endpoint = subscription.as_ref().map(|to| &to.endpoint);
        let endpoint = endpoint.or(device.apns.as_ref().map(|to| &to.token));
        let hash = endpoint.map(|endpoint| hex::encode(Sha256::digest(endpoint)));
        let mut transaction = self.database.begin().await?;
        let owner = sqlx::query_scalar!("SELECT user_id FROM memo_device WHERE id = ? FOR UPDATE", id);
        if owner.fetch_optional(&mut *transaction).await?.is_some_and(|owner| owner != user_id) {
            return Err(AppError::MemoIdTaken);
        }
        // Somebody else has used the same browser or application before, or it has forgotten its name.
        sqlx::query!("DELETE FROM memo_device WHERE endpoint_hash = ? AND id <> ?", hash, id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!(
            "INSERT INTO memo_device (id, user_id, platform, name, endpoint_hash, subscription, apns, armed_seq, armed_until, last_used_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE platform = new.platform, name = new.name, endpoint_hash = new.endpoint_hash,
                 subscription = new.subscription, apns = new.apns, armed_seq = new.armed_seq, armed_until = new.armed_until,
                 last_used_at = new.last_used_at",
            id,
            user_id,
            device.platform,
            device.name,
            hash,
            subscription.as_ref().map(Json),
            device.apns.as_ref().map(Json),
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
        let device = sqlx::query_as!(
            Reachable,
            r#"SELECT id, subscription AS "subscription: Json<Subscription>", apns AS "apns: Json<apns::Address>"
               FROM memo_device WHERE id = ? AND user_id = ?"#,
            id.to_string(),
            user_id
        );
        let device = device.fetch_optional(&self.database).await?.ok_or(AppError::MemoDeviceNotFound)?;
        let news = News {
            of_browsers: json!({ "kind": "test" }),
            of_apps: alert::trial(),
            topic: "test",
        };
        let outcome = self.push(&device, &news).await?;
        Ok(Trial {
            is_delivered: outcome == Delivered::Yes,
            reason: match outcome {
                Delivered::Yes => None,
                Delivered::Gone => Some("the device is not subscribed".to_owned()),
                Delivered::No(reason) => Some(reason),
            },
        })
    }

    async fn push(&self, device: &Reachable, news: &News<'_>) -> Result<Delivered> {
        if let Some(Json(to)) = &device.apns {
            let manner = Manner::Alert {
                name: news.topic,
                lifetime: LIFETIME,
            };
            return self.push_to_app(&device.id, to, &news.of_apps, manner).await;
        }
        let Some(Json(to)) = &device.subscription else {
            return Ok(Delivered::Gone);
        };
        let message = news.of_browsers.to_string();
        debug_assert!(message.len() <= MAX_MESSAGE_BYTES, "titles are cut");
        let sender = self.push_sender()?;
        let outcome = sender.send(&self.outbound, to, message.as_bytes(), news.topic, LIFETIME).await;
        self.note_outcome(&device.id, &to.endpoint, &outcome).await?;
        Ok(outcome)
    }

    async fn push_to_app(&self, device_id: &str, to: &apns::Address, message: &Value, manner: Manner<'_>) -> Result<Delivered> {
        debug_assert!(message.to_string().len() <= apns::MAX_MESSAGE_BYTES, "titles are cut");
        let sender = self.app_sender.as_ref().ok_or(AppError::ServiceNotConfigured)?;
        let outcome = sender.send(&self.outbound, to, message, manner).await;
        self.note_outcome(device_id, &to.token, &outcome).await?;
        Ok(outcome)
    }

    /// Forgets how to reach a device that is not there anymore, unless it has said in the meantime where it is now.
    async fn note_outcome(&self, device_id: &str, endpoint: &str, outcome: &Delivered) -> Result<()> {
        match outcome {
            Delivered::Yes => {}
            Delivered::Gone => {
                sqlx::query!(
                    "UPDATE memo_device SET subscription = NULL, apns = NULL, endpoint_hash = NULL WHERE id = ? AND endpoint_hash = ?",
                    device_id,
                    hex::encode(Sha256::digest(endpoint))
                )
                .execute(&self.database)
                .await?;
            }
            Delivered::No(reason) => tracing::warn!(reason, device_id, "a device could not be told"),
        }
        Ok(())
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
        let devices = sqlx::query_as!(
            Reachable,
            r#"SELECT id, subscription AS "subscription: Json<Subscription>", apns AS "apns: Json<apns::Address>" FROM memo_device AS device
               WHERE user_id = ? AND ((? AND subscription IS NOT NULL) OR (? AND apns IS NOT NULL)) AND NOT COALESCE(armed_until >= ? AND armed_seq >= (
                   SELECT seq FROM memo_change WHERE entity = 'schedule' AND entity_id = ? AND space_id = (
                       SELECT id FROM memo_space WHERE user_id = device.user_id
                   )
               ), FALSE)"#,
            user_id,
            self.push_sender.is_some(),
            self.app_sender.is_some(),
            at,
            notification.schedule_id
        );
        let devices = devices.fetch_all(&self.database).await?;
        if devices.is_empty() {
            return Ok(());
        }
        let hides_titles = self.settings(user_id).await?.hides_titles;
        let title = title_of(&notification).filter(|_| !hides_titles);
        let news = News {
            of_browsers: message_of(&notification, title, hides_titles),
            of_apps: alert::message_of(&notification, title, self.unread(user_id).await?),
            topic: &topic_of(&notification),
        };
        for device in &devices {
            self.push(device, &news).await?;
        }
        Ok(())
    }

    /// Lets the applications of a user look at the reminders again, unless they have done so since a change.
    pub(super) async fn wake_devices(&self, user_id: &str, seq: u64) -> Result<()> {
        let devices = sqlx::query!(
            r#"SELECT id, apns AS "apns!: Json<apns::Address>" FROM memo_device WHERE user_id = ? AND apns IS NOT NULL AND armed_seq < ?"#,
            user_id,
            seq
        );
        let message = alert::silent();
        for device in devices.fetch_all(&self.database).await? {
            self.push_to_app(&device.id, &device.apns, &message, Manner::Silent).await?;
        }
        Ok(())
    }
}

fn title_of(notification: &Notification) -> Option<&str> {
    // Whoever is invited does not see the page yet.
    let invited_to = notification.data.as_ref().and_then(|data| data["title"].as_str());
    notification.page_title.as_deref().or(invited_to)
}

/// What a browser shows. It passes the servers of others, though none of them can read it.
fn message_of(notification: &Notification, title: Option<&str>, hides_titles: bool) -> Value {
    let title = title.map(|title| truncated(title, MAX_TITLE_CHARS));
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
