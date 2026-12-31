use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};

use base64::{
    Engine, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
    prelude::BASE64_URL_SAFE_NO_PAD,
};
use chrono::TimeDelta;
use futures_util::{StreamExt, TryStreamExt, future::try_join_all, stream};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sqlx::MySqlPool;
use tokio::{sync::Mutex, time::sleep};

use super::{
    mailbox::{FolderPosition, MailboxError, Result},
    outgoing::{BlindCopies, OutgoingMessage},
    remote::{
        Batch, Changes, Envelope, Flag, FolderCounts, FolderKind, MovedOut, RemoteAttachment, RemoteFile, RemoteFolder, RemoteMessage,
    },
    text, upload,
};
use crate::{auth::ProviderCredentials, google, outbound::Outbound, text::truncated, time::Timestamp};

const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const RENEWAL_MARGIN: TimeDelta = TimeDelta::minutes(5);
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(3)];
/// Messages with large attachments take a while.
const TIMEOUT: Duration = Duration::from_mins(1);
const PAGE_SIZE: usize = 100;
const MAX_CONCURRENT_REQUESTS: usize = 15;
const MAX_BATCH_CHANGES: usize = 1000;
const MAX_SNIPPET_CHARS: usize = 500;
const FORWARDED_MESSAGE: &str = "message/rfc822";
const UNREAD: &str = "UNREAD";
const STARRED: &str = "STARRED";
const DRAFT: &str = "DRAFT";
/// Labels that describe messages instead of containing them.
const HIDDEN_LABELS: [&str; 9] = [
    "IMPORTANT",
    "CHAT",
    "CATEGORY_PERSONAL",
    "CATEGORY_SOCIAL",
    "CATEGORY_PROMOTIONS",
    "CATEGORY_UPDATES",
    "CATEGORY_FORUMS",
    STARRED,
    UNREAD,
];
/// Gmail does not always pad what it encodes.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

/// The tokens of a Google account that a user has connected.
pub struct GoogleAccount {
    pub email: String,
    pub id: String,
    pub user_id: String,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub expires_at: Option<Timestamp>,
}

pub struct Gmail {
    database: MySqlPool,
    outbound: Outbound,
    credentials: Option<Arc<ProviderCredentials>>,
    account: Mutex<GoogleAccount>,
}

#[derive(Deserialize)]
struct LabelList {
    #[serde(default)]
    labels: Vec<Label>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Label {
    id: String,
    name: String,
    #[serde(default)]
    messages_total: i32,
    #[serde(default)]
    messages_unread: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    history_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageList {
    #[serde(default)]
    messages: Vec<Reference>,
    next_page_token: Option<String>,
    result_size_estimate: Option<i32>,
}

#[derive(Deserialize)]
struct Reference {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryPage {
    #[serde(default)]
    history: Vec<HistoryEntry>,
    history_id: Option<String>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryEntry {
    #[serde(default)]
    messages_added: Vec<HistoryChange>,
    #[serde(default)]
    messages_deleted: Vec<HistoryChange>,
    #[serde(default)]
    labels_added: Vec<HistoryChange>,
    #[serde(default)]
    labels_removed: Vec<HistoryChange>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryChange {
    message: Reference,
    #[serde(default)]
    label_ids: Vec<String>,
}

#[derive(Default)]
struct History {
    changed: BTreeSet<String>,
    left_folder: BTreeSet<String>,
    deleted: BTreeSet<String>,
    latest_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailMessage {
    id: String,
    thread_id: Option<String>,
    #[serde(default)]
    label_ids: Vec<String>,
    snippet: Option<String>,
    internal_date: Option<String>,
    payload: Part,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    headers: Vec<Field>,
    #[serde(default)]
    body: PartBody,
    #[serde(default)]
    parts: Vec<Self>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    value: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartBody {
    attachment_id: Option<String>,
    size: Option<i32>,
    data: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct LabelChanges<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    add_label_ids: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    remove_label_ids: Vec<&'a str>,
}

fn folder_kind(label: &str) -> FolderKind {
    match label {
        "INBOX" => FolderKind::Inbox,
        "SENT" => FolderKind::Sent,
        "DRAFT" => FolderKind::Drafts,
        "TRASH" => FolderKind::Trash,
        "SPAM" => FolderKind::Spam,
        _ => FolderKind::Custom,
    }
}

/// Whether Gmail may still do the same with other messages.
fn concerns_one_message(error: &MailboxError) -> bool {
    match error {
        MailboxError::Gmail(status) => !matches!(
            *status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
        ),
        _ => false,
    }
}

impl Part {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|field| field.name.eq_ignore_ascii_case(name))
            .map(|field| field.value.trim())
    }

    /// Visits this part and everything in it. Forwarded messages are only opened when asked for.
    fn walk<'a>(&'a self, opens_forwarded: bool, visit: &mut impl FnMut(&'a Self)) {
        visit(self);
        if opens_forwarded || self.mime_type != FORWARDED_MESSAGE {
            for part in &self.parts {
                part.walk(opens_forwarded, visit);
            }
        }
    }

    fn body(&self, mime_type: &str) -> Option<String> {
        let mut found = None;
        self.walk(false, &mut |part| {
            if part.mime_type == mime_type
                && let Some(data) = part.body.data.as_deref().filter(|data| !data.is_empty())
            {
                found = Some(data);
            }
        });
        let decoded = BASE64.decode(found?).unwrap_or_default();
        Some(String::from_utf8_lossy(&decoded).into_owned())
    }

    fn attachments(&self, html: Option<&str>) -> Vec<RemoteAttachment> {
        let shown = html.map_or_default(text::referenced_content_ids);
        let mut attachments = Vec::new();
        self.walk(true, &mut |part| {
            let Some(id) = &part.body.attachment_id else {
                return;
            };
            let content_id = part
                .header("Content-Id")
                .map(|id| id.replace(['<', '>'], "").trim().to_owned())
                .filter(|id| !id.is_empty());
            let is_attached = part
                .header("Content-Disposition")
                .is_some_and(|disposition| disposition.to_lowercase().starts_with("attachment"));
            let is_shown = content_id.as_ref().is_some_and(|id| shown.contains(id));
            attachments.push(RemoteAttachment {
                id: id.clone(),
                filename: Some(part.filename.clone()).filter(|name| !name.is_empty()),
                mime_type: Some(part.mime_type.clone()).filter(|mime_type| !mime_type.is_empty()),
                size_bytes: part.body.size,
                is_inline: !is_attached && is_shown,
                is_shown,
                content_id,
            });
        });
        attachments
    }
}

impl GmailMessage {
    fn has_label(&self, label: &str) -> bool {
        self.label_ids.iter().any(|id| id == label)
    }

    fn read(self) -> RemoteMessage {
        let fields = self.payload.headers.iter();
        let html = self.payload.body("text/html");
        RemoteMessage {
            envelope: Envelope::from_fields(fields.map(|field| (field.name.as_str(), field.value.as_str()))),
            text: self.payload.body("text/plain").or_else(|| html.as_deref().map(text::from_html)),
            attachments: self.payload.attachments(html.as_deref()),
            html,
            is_read: !self.has_label(UNREAD),
            is_starred: self.has_label(STARRED),
            is_draft: self.has_label(DRAFT),
            snippet: self.snippet.map(|snippet| truncated(&snippet, MAX_SNIPPET_CHARS)),
            received_at: self
                .internal_date
                .and_then(|millis| millis.parse().ok())
                .and_then(Timestamp::from_millis),
            id: self.id,
            thread_id: self.thread_id,
            uid: None,
        }
    }
}

impl History {
    fn add(&mut self, entry: HistoryEntry, folder_id: &str) {
        let ids = |changes: Vec<HistoryChange>| changes.into_iter().map(|change| change.message.id);
        let changes_state = |labels: &[String]| labels.iter().any(|label| label == UNREAD || label == STARRED);
        self.changed.extend(ids(entry.messages_added));
        self.deleted.extend(ids(entry.messages_deleted));
        for change in entry.labels_added {
            if changes_state(&change.label_ids) || change.label_ids.iter().any(|label| label == folder_id) {
                self.changed.insert(change.message.id);
            }
        }
        for change in entry.labels_removed {
            if change.label_ids.iter().any(|label| label == folder_id) {
                self.left_folder.insert(change.message.id);
            } else if changes_state(&change.label_ids) {
                self.changed.insert(change.message.id);
            }
        }
    }
}

impl Gmail {
    pub fn new(database: MySqlPool, outbound: Outbound, credentials: Option<Arc<ProviderCredentials>>, account: GoogleAccount) -> Self {
        Self {
            database,
            outbound,
            credentials,
            account: Mutex::new(account),
        }
    }

    pub async fn test(&self) -> Result<()> {
        self.request(self.outbound.get(format!("{API}/profile"))).await?;
        Ok(())
    }

    pub async fn folders(&self) -> Result<Vec<RemoteFolder>> {
        let list: LabelList = self.get("/labels", &[]).await?;
        let folders = list.labels.into_iter().filter(|label| !HIDDEN_LABELS.contains(&label.id.as_str()));
        Ok(folders
            .map(|label| RemoteFolder {
                kind: folder_kind(&label.id),
                id: label.id,
                name: label.name,
            })
            .collect())
    }

    pub async fn counts(&self, label_ids: &[&str]) -> Result<Vec<FolderCounts>> {
        let count = |id: &&str| {
            let path = format!("/labels/{id}");
            async move {
                let label: Label = self.get(&path, &[]).await?;
                Ok::<_, MailboxError>(FolderCounts {
                    messages: label.messages_total,
                    unread: label.messages_unread,
                })
            }
        };
        try_join_all(label_ids.iter().map(count)).await
    }

    pub async fn changes(&self, folder: &FolderPosition<'_>) -> Result<Changes> {
        if let Some(cursor) = folder.cursor
            && let Some(history) = self.history(folder.id, cursor).await?
        {
            return self.changes_since(history, folder, cursor).await;
        }
        // Read before the messages, so that nothing that arrives in the meantime is missed.
        let profile: Profile = self.get("/profile", &[]).await?;
        let list = self.list(folder.id, None, PAGE_SIZE).await?;
        let messages = self.messages(list.messages.into_iter().map(|reference| reference.id)).await?;
        Ok(Changes {
            messages: messages.into_iter().map(GmailMessage::read).collect(),
            cursor: Some(profile.history_id),
            ..Changes::default()
        })
    }

    async fn changes_since(&self, history: History, folder: &FolderPosition<'_>, cursor: &str) -> Result<Changes> {
        let History {
            changed,
            left_folder,
            mut deleted,
            latest_id,
        } = history;
        let ids: BTreeSet<_> = changed.union(&left_folder).filter(|id| !deleted.contains(*id)).cloned().collect();
        let mut found: HashMap<_, _> = self
            .messages(ids.iter().cloned())
            .await?
            .into_iter()
            .map(|message| (message.id.clone(), message))
            .collect();
        let mut changes = Changes {
            cursor: Some(latest_id.unwrap_or_else(|| cursor.to_owned())),
            ..Changes::default()
        };
        for id in ids {
            let has_left = left_folder.contains(&id);
            match found.remove(&id) {
                Some(message) if has_left && !message.has_label(folder.id) => changes.moved_out.push(MovedOut {
                    id,
                    remaining_folder_ids: message.label_ids,
                }),
                Some(message) => changes.messages.push(message.read()),
                None if has_left => {
                    deleted.insert(id);
                }
                None => {}
            }
        }
        changes.deleted_ids = deleted.into_iter().collect();
        Ok(changes)
    }

    /// Collects what happened since the cursor. Returns `None` when Gmail no longer knows it.
    async fn history(&self, folder_id: &str, cursor: &str) -> Result<Option<History>> {
        let page_size = PAGE_SIZE.to_string();
        let mut history = History::default();
        let mut page_token: Option<String> = None;
        loop {
            let mut query = vec![("startHistoryId", cursor), ("maxResults", &page_size), ("labelId", folder_id)];
            if let Some(token) = &page_token {
                query.push(("pageToken", token));
            }
            let page: HistoryPage = match self.get("/history", &query).await {
                Ok(page) => page,
                Err(MailboxError::Gmail(StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST)) => return Ok(None),
                Err(error) => return Err(error),
            };
            for entry in page.history {
                history.add(entry, folder_id);
            }
            history.latest_id = page.history_id;
            page_token = page.next_page_token;
            if page_token.is_none() {
                return Ok(Some(history));
            }
        }
    }

    pub async fn older_messages(&self, folder: &FolderPosition<'_>, limit: usize) -> Result<Batch> {
        let list = self.list(folder.id, folder.cursor, limit).await?;
        let messages = self.messages(list.messages.into_iter().map(|reference| reference.id)).await?;
        Ok(Batch {
            messages: messages.into_iter().map(GmailMessage::read).collect(),
            cursor: list.next_page_token,
            total_estimate: list.result_size_estimate,
        })
    }

    async fn list(&self, folder_id: &str, page_token: Option<&str>, limit: usize) -> Result<MessageList> {
        let limit = limit.to_string();
        let mut query = vec![("maxResults", limit.as_str()), ("labelIds", folder_id)];
        query.extend(page_token.map(|token| ("pageToken", token)));
        self.get("/messages", &query).await
    }

    /// Fetches messages. Those that were deleted in the meantime are left out.
    async fn messages(&self, ids: impl Iterator<Item = String>) -> Result<Vec<GmailMessage>> {
        let messages = stream::iter(ids.map(|id| async move { self.message(&id).await }));
        messages
            .buffered(MAX_CONCURRENT_REQUESTS)
            .try_filter_map(|message| async { Ok(message) })
            .try_collect()
            .await
    }

    async fn message(&self, id: &str) -> Result<Option<GmailMessage>> {
        match self.get(&format!("/messages/{id}"), &[("format", "full")]).await {
            Ok(message) => Ok(Some(message)),
            Err(MailboxError::Gmail(StatusCode::NOT_FOUND)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn set_flag(&self, message_ids: &[&str], flag: Flag, is_set: bool) -> Result<()> {
        let (label, is_added) = match flag {
            Flag::Read => (UNREAD, !is_set),
            Flag::Starred => (STARRED, is_set),
        };
        let mut changes = LabelChanges::default();
        if is_added {
            changes.add_label_ids.push(label);
        } else {
            changes.remove_label_ids.push(label);
        }
        self.change_labels(message_ids, &changes).await
    }

    pub async fn move_messages(&self, from: &str, to: &str, message_ids: &[&str]) -> Result<()> {
        let changes = LabelChanges {
            add_label_ids: vec![to],
            remove_label_ids: vec![from],
        };
        self.change_labels(message_ids, &changes).await
    }

    async fn change_labels(&self, message_ids: &[&str], changes: &LabelChanges<'_>) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            ids: &'a [&'a str],
            #[serde(flatten)]
            changes: &'a LabelChanges<'a>,
        }

        for ids in message_ids.chunks(MAX_BATCH_CHANGES) {
            let request = self.outbound.post(format!("{API}/messages/batchModify"));
            self.request(request.json(&Body { ids, changes })).await?;
        }
        Ok(())
    }

    /// Moves messages to the trash and returns those that stayed where they were. Nothing is left to do for those that are gone.
    pub async fn trash<'a>(&self, message_ids: &[&'a str]) -> Vec<&'a str> {
        let trash = |id: &&'a str| {
            let id = *id;
            let request = self.outbound.post(format!("{API}/messages/{id}/trash"));
            async move { (id, self.request(request).await) }
        };
        let requests: Vec<_> = message_ids.iter().map(trash).collect();
        let mut answers = stream::iter(requests).buffer_unordered(MAX_CONCURRENT_REQUESTS);
        let mut kept = message_ids.to_vec();
        while let Some((id, answer)) = answers.next().await {
            match answer {
                Ok(_) | Err(MailboxError::Gmail(StatusCode::NOT_FOUND)) => kept.retain(|kept| *kept != id),
                Err(error) => {
                    tracing::warn!(%error, "a message could not be moved to the trash");
                    if !concerns_one_message(&error) {
                        break;
                    }
                }
            }
        }
        kept
    }

    pub async fn attachment(&self, message_id: &str, attachment_id: &str) -> Result<RemoteFile> {
        let body: PartBody = self
            .get(&format!("/messages/{message_id}/attachments/{attachment_id}"), &[])
            .await?;
        let data = body.data.filter(|data| !data.is_empty()).ok_or(MailboxError::NoAttachment)?;
        let content = BASE64.decode(data).map_err(|_| MailboxError::NoAttachment)?;
        if content.len() > upload::MAX_FILE_BYTES {
            return Err(MailboxError::TooLarge);
        }
        Ok(RemoteFile {
            content: content.into(),
            filename: None,
            mime_type: None,
        })
    }

    /// The files of a message under their current identifiers, which Gmail changes from time to time.
    pub async fn attachments(&self, message_id: &str) -> Result<Vec<RemoteAttachment>> {
        let message = self.message(message_id).await?;
        Ok(message.map_or_default(|message| message.payload.attachments(None)))
    }

    pub async fn send(&self, message: &OutgoingMessage) -> Result<String> {
        let sender = self.account.lock().await.email.clone();
        let composed = message.compose(&sender, BlindCopies::Named)?;
        let raw = BASE64_URL_SAFE_NO_PAD.encode(composed.formatted());
        let body = match &message.thread_id {
            Some(thread_id) => json!({ "raw": raw, "threadId": thread_id }),
            None => json!({ "raw": raw }),
        };
        let request = self.outbound.post(format!("{API}/messages/send")).json(&body);
        let sent: Reference = self.request(request).await?.json().await?;
        Ok(sent.id)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let request = self.outbound.get(format!("{API}{path}")).query(query);
        Ok(self.request(request).await?.json().await?)
    }

    /// Sends a request, once more with a new token when the current one is refused, and later when there were too many.
    async fn request(&self, request: RequestBuilder) -> Result<Response> {
        let mut token = self.token().await?;
        let mut may_renew = true;
        let mut delays = RETRY_DELAYS.into_iter();
        loop {
            let attempt = request.try_clone().expect("no request streams its body").timeout(TIMEOUT);
            let response = attempt.bearer_auth(&token).send().await?;
            match response.status() {
                status if status.is_success() => return Ok(response),
                StatusCode::UNAUTHORIZED if may_renew => {
                    may_renew = false;
                    token = self
                        .replacement(&token)
                        .await?
                        .ok_or(MailboxError::Gmail(StatusCode::UNAUTHORIZED))?;
                }
                status => {
                    let delay = delays.next().filter(|_| status == StatusCode::TOO_MANY_REQUESTS);
                    sleep(delay.ok_or(MailboxError::Gmail(status))?).await;
                }
            }
        }
    }

    /// Returns the access token, renewed when it is about to expire.
    async fn token(&self) -> Result<String> {
        let mut account = self.account.lock().await;
        let current = account.access_token.clone().ok_or(MailboxError::NoToken)?;
        if account
            .expires_at
            .is_none_or(|expires_at| expires_at - Timestamp::now() > RENEWAL_MARGIN)
        {
            return Ok(current);
        }
        match self.renew(&mut account).await {
            Ok(renewed) => Ok(renewed.unwrap_or(current)),
            Err(error) => {
                tracing::warn!(%error, "Google did not renew the access to a mailbox");
                account.expires_at = None;
                Ok(current)
            }
        }
    }

    /// Replaces a token that Gmail refused. Another request may already have done so.
    async fn replacement(&self, refused: &str) -> Result<Option<String>> {
        let mut account = self.account.lock().await;
        match &account.access_token {
            Some(current) if current != refused => Ok(Some(current.clone())),
            _ => self.renew(&mut account).await,
        }
    }

    async fn renew(&self, account: &mut GoogleAccount) -> Result<Option<String>> {
        let Some((credentials, refresh_token)) = self.credentials.as_deref().zip(account.refresh_token.as_deref()) else {
            return Ok(None);
        };
        let renewal = google::renew(&self.outbound, credentials, refresh_token)
            .await
            .map_err(MailboxError::Renewal)?;
        let now = Timestamp::now();
        let expires_at = now + TimeDelta::seconds(renewal.expires_in.into());
        sqlx::query!(
            "UPDATE account SET access_token = ?, access_token_expires_at = ?, updated_at = ? WHERE id = ? AND user_id = ?",
            renewal.access_token,
            expires_at,
            now,
            account.id,
            account.user_id
        )
        .execute(&self.database)
        .await?;
        account.access_token = Some(renewal.access_token.clone());
        account.expires_at = Some(expires_at);
        Ok(Some(renewal.access_token))
    }
}
