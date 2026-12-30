//! Addresses that hear of what happens to memos. This knows them and writes down what they have to hear, and [`super::courier`] sends it.

use std::collections::HashSet;

use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{MySqlConnection, types::Json};
use url::Url;
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    activity::{ActivityKind, Source},
    list::Cursor,
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    public_host::is_public,
    time::Timestamp,
};

const MAX_WEBHOOKS: i64 = 20;
const MAX_NAME_CHARS: usize = 100;
const MAX_ADDRESS_BYTES: usize = 2048;
/// How long nobody changes a page before others hear of it.
const QUIET: TimeDelta = TimeDelta::minutes(1);
/// How long they wait at most while somebody keeps writing.
const PATIENCE: TimeDelta = TimeDelta::minutes(10);
/// How long the old secret still signs after there is a new one.
const OLD_SECRET_LASTS: TimeDelta = TimeDelta::days(1);
const SECRET_PREFIX: &str = "whsec_";
const SECRET_BYTES: usize = 32;
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;

/// What others can hear of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Event {
    #[serde(rename = "page.created")]
    Created,
    #[serde(rename = "page.updated")]
    Updated,
    #[serde(rename = "page.moved")]
    Moved,
    #[serde(rename = "page.trashed")]
    Trashed,
    #[serde(rename = "page.restored")]
    Restored,
    #[serde(rename = "page.published")]
    Published,
    #[serde(rename = "page.unpublished")]
    Unpublished,
    #[serde(rename = "reminder.due")]
    ReminderDue,
    #[serde(rename = "comment.created")]
    Commented,
    /// Only sent by automations and buttons that name the webhook.
    #[serde(rename = "automation.run")]
    Automation,
    /// Only sent when the user wants to see whether it arrives.
    #[serde(rename = "ping")]
    Ping,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewWebhook {
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    name: String,
    #[garde(custom(is_address))]
    url: String,
    #[garde(length(min = 1, max = 20), custom(can_be_chosen))]
    events: Vec<Event>,
    /// Only what happens to this page and those below it.
    page_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct WebhookChanges {
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    #[garde(inner(custom(is_address)))]
    url: Option<String>,
    #[garde(inner(length(min = 1, max = 20), custom(can_be_chosen)))]
    events: Option<Vec<Event>>,
    is_active: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Webhook {
    pub id: String,
    name: String,
    url: String,
    events: Json<Vec<Event>>,
    page_id: Option<String>,
    /// Turns off by itself when nothing arrives for days.
    is_active: bool,
    /// Since when nothing has arrived anymore.
    failing_since: Option<Timestamp>,
    created_at: Timestamp,
}

/// A webhook with its secret, which nobody can read again.
#[derive(Debug, Serialize)]
pub struct WebhookWithSecret {
    #[serde(flatten)]
    webhook: Webhook,
    secret: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum DeliveryStatus {
    Waiting,
    Sending,
    Delivered,
    Failed,
}

/// Something that was sent to a webhook, or is about to be.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    id: String,
    event: String,
    payload: Json<Value>,
    status: DeliveryStatus,
    attempts: u8,
    /// When it is sent again.
    next_at: Option<Timestamp>,
    /// What the other server has answered the last time.
    response_status: Option<u16>,
    /// Why there was no answer.
    failure: Option<String>,
    duration_ms: Option<u32>,
    created_at: Timestamp,
}

#[derive(Debug, Deserialize, Validate)]
pub struct DeliveryQuery {
    /// Lists what is older than this.
    #[garde(skip)]
    cursor: Option<Cursor>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
    /// Lists only what is as far as this.
    #[garde(skip)]
    status: Option<DeliveryStatus>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryList {
    items: Vec<Delivery>,
    next_cursor: Option<Cursor>,
}

impl Event {
    /// What an entry of the history is for others, and what of the page has changed.
    fn of(kind: ActivityKind) -> (Self, &'static [&'static str]) {
        match kind {
            ActivityKind::Created => (Self::Created, &[]),
            ActivityKind::Moved => (Self::Moved, &["parentId"]),
            ActivityKind::Trashed => (Self::Trashed, &[]),
            ActivityKind::Restored => (Self::Restored, &[]),
            ActivityKind::Published => (Self::Published, &[]),
            ActivityKind::Unpublished => (Self::Unpublished, &[]),
            ActivityKind::Edited | ActivityKind::VersionRestored => (Self::Updated, &["document"]),
            ActivityKind::ValuesChanged => (Self::Updated, &["values"]),
            ActivityKind::Renamed => (Self::Updated, &["title"]),
            ActivityKind::Archived | ActivityKind::Unarchived => (Self::Updated, &["archivedAt"]),
            ActivityKind::Locked | ActivityKind::Unlocked => (Self::Updated, &["encryption", "document"]),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "page.created",
            Self::Updated => "page.updated",
            Self::Moved => "page.moved",
            Self::Trashed => "page.trashed",
            Self::Restored => "page.restored",
            Self::Published => "page.published",
            Self::Unpublished => "page.unpublished",
            Self::ReminderDue => "reminder.due",
            Self::Commented => "comment.created",
            Self::Automation => "automation.run",
            Self::Ping => "ping",
        }
    }
}

fn can_be_chosen(events: &[Event], (): &()) -> garde::Result {
    let different: HashSet<_> = events.iter().collect();
    let is_sent_anyway = |event: &Event| matches!(event, Event::Ping | Event::Automation);
    if events.iter().any(is_sent_anyway) || different.len() != events.len() {
        return Err(Reason::InvalidValue.into());
    }
    Ok(())
}

/// A rule for addresses. What is sent there is signed but not secret, so it has to be encrypted on its way.
fn is_address(address: &str, (): &()) -> garde::Result {
    let is_usable = address.len() <= MAX_ADDRESS_BYTES && read_address(address).is_some();
    if is_usable { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

/// Reads an address that does not lead into the network of this server, as far as its name tells.
pub fn read_address(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let is_usable =
        url.scheme() == "https" && url.host_str().is_some_and(is_public) && url.username().is_empty() && url.password().is_none();
    is_usable.then_some(url)
}

fn new_secret() -> String {
    let mut secret = [0; SECRET_BYTES];
    getrandom::fill(&mut secret).expect("the operating system provides randomness");
    format!("{SECRET_PREFIX}{}", BASE64_STANDARD.encode(secret))
}

/// The bytes of a secret as it was shown to the user.
pub fn key_of(secret: &str) -> Option<Vec<u8>> {
    BASE64_STANDARD.decode(secret.strip_prefix(SECRET_PREFIX)?).ok()
}

/// Writes down what the webhooks of a user have to hear of a change, together with the change itself.
pub async fn queue(
    connection: &mut MySqlConnection,
    page_id: &str,
    kind: ActivityKind,
    source: Source,
    token_name: Option<&str>,
) -> sqlx::Result<()> {
    let (event, changed) = Event::of(kind);
    let mut details = json!({ "actor": { "source": source, "tokenName": token_name } });
    if !changed.is_empty() {
        details["changed"] = json!(changed);
    }
    announce(connection, page_id, event, details).await
}

/// Writes down that something has happened to a page.
pub async fn announce(connection: &mut MySqlConnection, page_id: &str, event: Event, details: Value) -> sqlx::Result<()> {
    let webhooks = sqlx::query!(
        "SELECT webhook.id, webhook.page_id FROM memo_webhook AS webhook JOIN memo_space AS space ON space.user_id = webhook.user_id
         JOIN memo_page AS page ON page.space_id = space.id
         WHERE page.id = ? AND webhook.is_active AND JSON_CONTAINS(webhook.events, JSON_QUOTE(?))",
        page_id,
        event.name()
    );
    let mut webhooks = webhooks.fetch_all(&mut *connection).await?;
    if webhooks.iter().any(|webhook| webhook.page_id.is_some()) {
        let above = way_up(connection, page_id).await?;
        webhooks.retain(|webhook| webhook.page_id.as_ref().is_none_or(|id| above.contains(id)));
    }
    if webhooks.is_empty() {
        return Ok(());
    }
    let page = sqlx::query!("SELECT title, parent_id, revision FROM memo_page WHERE id = ?", page_id)
        .fetch_one(&mut *connection)
        .await?;
    let now = Timestamp::now();
    let mut payload = json!({
        "event": event,
        "occurredAt": now,
        "page": { "id": page_id, "title": page.title, "parentId": page.parent_id, "revision": page.revision },
    });
    if let (Some(payload), Value::Object(details)) = (payload.as_object_mut(), details) {
        payload.extend(details);
    }
    for webhook in webhooks {
        if event == Event::Updated && extend(connection, &webhook.id, page_id, &payload, now).await? {
            continue;
        }
        let next_at = if event == Event::Updated { now + QUIET } else { now };
        insert(connection, &webhook.id, Some(page_id), event, &payload, next_at).await?;
    }
    Ok(())
}

/// Writes down what an automation sends to one webhook of a user, whatever that listens to otherwise.
pub async fn call(connection: &mut MySqlConnection, id: &str, user_id: &str, page_id: &str, details: Value) -> Result<()> {
    let is_active = sqlx::query_scalar!(
        r#"SELECT is_active AS "is_active: bool" FROM memo_webhook WHERE id = ? AND user_id = ?"#,
        id,
        user_id
    );
    let is_active = is_active
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(AppError::MemoWebhookNotFound)?;
    if !is_active {
        return Err(AppError::MemoWebhookNotFound);
    }
    let now = Timestamp::now();
    let mut payload = json!({ "event": Event::Automation, "occurredAt": now });
    if let (Some(payload), Value::Object(details)) = (payload.as_object_mut(), details) {
        payload.extend(details);
    }
    insert(connection, id, Some(page_id), Event::Automation, &payload, now).await?;
    Ok(())
}

/// Adds to what is waiting already, because somebody who keeps writing is one change for others. Returns whether there was something.
async fn extend(connection: &mut MySqlConnection, webhook_id: &str, page_id: &str, payload: &Value, now: Timestamp) -> sqlx::Result<bool> {
    let waiting = sqlx::query!(
        r#"SELECT id, payload AS "payload: Json<Value>", created_at FROM memo_webhook_delivery
           WHERE page_id = ? AND webhook_id = ? AND event = 'page.updated' AND status = 'waiting' AND attempts = 0
           ORDER BY created_at DESC LIMIT 1 FOR UPDATE"#,
        page_id,
        webhook_id
    );
    let Some(waiting) = waiting.fetch_optional(&mut *connection).await? else {
        return Ok(false);
    };
    let mut payload = payload.clone();
    let new = payload["changed"].as_array().cloned().unwrap_or_default();
    let mut changed = waiting.payload.0["changed"].as_array().cloned().unwrap_or_default();
    changed.extend(
        new.into_iter()
            .filter(|name| !waiting.payload.0["changed"].as_array().is_some_and(|known| known.contains(name))),
    );
    payload["changed"] = changed.into();
    let latest = waiting.created_at + PATIENCE;
    let next_at = if latest - now < QUIET { latest } else { now + QUIET };
    sqlx::query!(
        "UPDATE memo_webhook_delivery SET payload = ?, next_at = ? WHERE id = ?",
        Json(payload),
        next_at,
        waiting.id
    )
    .execute(connection)
    .await?;
    Ok(true)
}

async fn insert(
    connection: &mut MySqlConnection,
    webhook_id: &str,
    page_id: Option<&str>,
    event: Event,
    payload: &Value,
    next_at: Timestamp,
) -> sqlx::Result<String> {
    let id = Uuid::new_v4().to_string();
    sqlx::query!(
        "INSERT INTO memo_webhook_delivery (id, webhook_id, page_id, event, payload, next_at) VALUES (?, ?, ?, ?, ?, ?)",
        id,
        webhook_id,
        page_id,
        event.name(),
        Json(payload),
        next_at
    )
    .execute(connection)
    .await?;
    Ok(id)
}

/// The page itself and those above it.
async fn way_up(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<HashSet<String>> {
    let ids = sqlx::query_scalar!(
        r#"WITH RECURSIVE way (id, parent_id, depth) AS (
               SELECT id, parent_id, 1 FROM memo_page WHERE id = ?
               UNION ALL
               SELECT parent.id, parent.parent_id, way.depth + 1 FROM memo_page AS parent JOIN way ON parent.id = way.parent_id
               WHERE way.depth <= ?
           )
           SELECT id AS "id!" FROM way"#,
        page_id,
        MAX_DEPTH as u64
    );
    Ok(ids.fetch_all(connection).await?.into_iter().collect())
}

macro_rules! select_webhooks {
    ($condition:literal, $user_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            Webhook,
            r#"SELECT id, name, url, events AS "events: Json<Vec<Event>>", page_id, is_active AS "is_active: bool", failing_since, created_at
               FROM memo_webhook WHERE user_id = ? AND "# + $condition,
            $user_id
            $(, $argument)*
        )
    };
}

macro_rules! select_deliveries {
    ($condition:literal, $webhook_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            Delivery,
            r#"SELECT id, event, payload AS "payload: Json<Value>", status AS "status: DeliveryStatus", attempts, next_at, response_status,
                      failure, duration_ms, created_at
               FROM memo_webhook_delivery WHERE webhook_id = ? AND "# + $condition,
            $webhook_id
            $(, $argument)*
        )
    };
}

impl Memo {
    pub async fn webhooks(&self, user_id: &str) -> Result<Vec<Webhook>> {
        let webhooks = select_webhooks!("TRUE ORDER BY created_at, id", user_id);
        Ok(webhooks.fetch_all(&self.database).await?)
    }

    pub(super) async fn webhook(&self, user_id: &str, id: Uuid) -> Result<Webhook> {
        let webhook = select_webhooks!("id = ?", user_id, id.to_string());
        webhook.fetch_optional(&self.database).await?.ok_or(AppError::MemoWebhookNotFound)
    }

    pub async fn add_webhook(&self, user_id: &str, new: NewWebhook) -> Result<WebhookWithSecret> {
        let cipher = self.courier.cipher()?;
        let page_id = match new.page_id {
            Some(id) => Some(self.found(user_id, &id.to_string()).await?.id),
            None => None,
        };
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_webhook WHERE user_id = ?", user_id);
        if count.fetch_one(&self.database).await? >= MAX_WEBHOOKS {
            return Err(AppError::MemoLimitReached);
        }
        let (id, secret) = (Uuid::new_v4(), new_secret());
        sqlx::query!(
            "INSERT INTO memo_webhook (id, user_id, name, url, secret, events, page_id) VALUES (?, ?, ?, ?, ?, ?, ?)",
            id.to_string(),
            user_id,
            new.name,
            new.url,
            cipher.encrypt(&secret).await,
            Json(new.events),
            page_id
        )
        .execute(&self.database)
        .await?;
        Ok(WebhookWithSecret {
            webhook: self.webhook(user_id, id).await?,
            secret,
        })
    }

    pub async fn change_webhook(&self, user_id: &str, id: Uuid, changes: WebhookChanges) -> Result<Webhook> {
        let webhook = self.webhook(user_id, id).await?;
        let is_active = changes.is_active.unwrap_or(webhook.is_active);
        // It gets the same patience as a new one.
        let failing_since = webhook.failing_since.filter(|_| webhook.is_active || !is_active);
        sqlx::query!(
            "UPDATE memo_webhook SET name = ?, url = ?, events = ?, is_active = ?, failing_since = ? WHERE id = ?",
            changes.name.unwrap_or(webhook.name),
            changes.url.unwrap_or(webhook.url),
            changes.events.map_or(webhook.events, Json),
            is_active,
            failing_since,
            webhook.id
        )
        .execute(&self.database)
        .await?;
        if !is_active {
            self.courier.give_up(&webhook.id).await?;
        }
        self.webhook(user_id, id).await
    }

    pub async fn delete_webhook(&self, user_id: &str, id: Uuid) -> Result<()> {
        let webhook = self.webhook(user_id, id).await?;
        sqlx::query!("DELETE FROM memo_webhook WHERE id = ?", webhook.id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Makes another secret. The old one signs as well for a day, so that nothing is refused while the other server changes.
    pub async fn renew_secret(&self, user_id: &str, id: Uuid) -> Result<WebhookWithSecret> {
        let cipher = self.courier.cipher()?;
        let webhook = self.webhook(user_id, id).await?;
        let secret = new_secret();
        sqlx::query!(
            "UPDATE memo_webhook SET previous_secret = secret, previous_secret_until = ?, secret = ? WHERE id = ?",
            Timestamp::now() + OLD_SECRET_LASTS,
            cipher.encrypt(&secret).await,
            webhook.id
        )
        .execute(&self.database)
        .await?;
        Ok(WebhookWithSecret { webhook, secret })
    }

    /// Sends something that means nothing, and tells what came back.
    pub async fn test_webhook(&self, user_id: &str, id: Uuid) -> Result<Delivery> {
        let webhook = self.webhook(user_id, id).await?;
        let payload = json!({ "event": Event::Ping, "occurredAt": Timestamp::now() });
        let mut connection = self.database.acquire().await?;
        let delivery_id = insert(&mut connection, &webhook.id, None, Event::Ping, &payload, Timestamp::now()).await?;
        drop(connection);
        self.courier.send_now(&delivery_id).await?;
        self.delivery(&webhook.id, &delivery_id).await
    }

    async fn delivery(&self, webhook_id: &str, id: &str) -> Result<Delivery> {
        let delivery = select_deliveries!("id = ?", webhook_id, id);
        delivery.fetch_optional(&self.database).await?.ok_or(AppError::MemoWebhookNotFound)
    }

    pub async fn deliveries(&self, user_id: &str, id: Uuid, query: &DeliveryQuery) -> Result<DeliveryList> {
        let webhook = self.webhook(user_id, id).await?;
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let (time, last_id) = query
            .cursor
            .as_ref()
            .map_or((None, None), |cursor| (cursor.time(), Some(cursor.id())));
        let deliveries = select_deliveries!(
            "(? IS NULL OR status = ?) AND (? IS NULL OR (created_at, id) < (?, ?)) ORDER BY created_at DESC, id DESC LIMIT ?",
            webhook.id,
            query.status,
            query.status,
            time,
            time,
            last_id,
            limit + 1
        );
        let mut items = deliveries.fetch_all(&self.database).await?;
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        Ok(DeliveryList {
            next_cursor: items
                .last()
                .filter(|_| has_more)
                .and_then(|last| Cursor::at(last.created_at, &last.id)),
            items,
        })
    }

    /// Sends something once more. It keeps its name, so that the other server can tell that it had it already.
    pub async fn send_again(&self, user_id: &str, id: Uuid) -> Result<Delivery> {
        let id = id.to_string();
        let webhook_id = sqlx::query_scalar!(
            "SELECT webhook.id FROM memo_webhook_delivery AS delivery JOIN memo_webhook AS webhook ON webhook.id = delivery.webhook_id
             WHERE delivery.id = ? AND webhook.user_id = ?",
            id,
            user_id
        );
        let webhook_id = webhook_id
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::MemoWebhookNotFound)?;
        self.courier.send_now(&id).await?;
        self.delivery(&webhook_id, &id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sends_to_servers_of_others() {
        for address in ["https://example.com/hooks/memo?x=1", "https://hooks.example.com:8443/a"] {
            assert!(is_address(address, &()).is_ok(), "{address}");
        }
        for address in [
            "http://example.com/",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://10.0.0.1/",
            "https://user:password@example.com/",
            "example.com",
        ] {
            assert!(is_address(address, &()).is_err(), "{address}");
        }
    }

    #[test]
    fn reads_its_own_secrets() {
        let secret = new_secret();
        assert_eq!(key_of(&secret).unwrap().len(), SECRET_BYTES);
        assert_eq!(key_of("secret"), None);
    }
}
