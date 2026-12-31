use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySql, QueryBuilder, types::Json};

use super::{Mail, action::FlagChange, remote::EmailAddress, text::from_html};
use crate::{
    error::{AppError, Result},
    like,
    sql::push_list,
    time::Timestamp,
};

const DEFAULT_LIMIT: u32 = 20;
const MAX_SENDERS: u32 = 10_000;
const SUMMARY_COLUMNS: &str = "message.id, message.account_id, message.folder_id, message.remote_message_id, message.message_id_header, \
     message.thread_id, message.in_reply_to, message.references_header, message.from_address, message.to_addresses, \
     message.cc_addresses, message.bcc_addresses, message.subject, message.snippet, message.is_read, message.is_starred, \
     message.is_draft, message.has_attachments, message.sent_at, message.received_at, message.uid, message.created_at, \
     message.updated_at";

pub type Addresses = Option<Json<Vec<EmailAddress>>>;

#[derive(Clone, FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: i32,
    pub account_id: i32,
    pub folder_id: i32,
    pub remote_message_id: String,
    pub message_id_header: Option<String>,
    pub thread_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references_header: Option<String>,
    pub from_address: Option<Json<EmailAddress>>,
    pub to_addresses: Addresses,
    pub cc_addresses: Addresses,
    pub bcc_addresses: Addresses,
    pub subject: Option<String>,
    pub snippet: Option<String>,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_draft: bool,
    pub has_attachments: bool,
    pub sent_at: Option<Timestamp>,
    pub received_at: Option<Timestamp>,
    pub uid: Option<i32>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub body_html: Option<String>,
    pub body_text: Option<String>,
    #[sqlx(skip)]
    pub attachments: Vec<Attachment>,
}

impl Message {
    /// What is written in it, without any markup.
    pub fn text(&self) -> String {
        let text = self.body_text.as_deref().filter(|text| !text.trim().is_empty());
        text.map(str::to_owned)
            .or_else(|| self.body_html.as_deref().map(from_html))
            .unwrap_or_default()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: i32,
    pub(super) message_id: i32,
    pub remote_attachment_id: Option<String>,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
    pub size_bytes: Option<i32>,
    pub content_id: Option<String>,
    pub(super) is_inline: bool,
    pub r2_key: Option<String>,
    /// The file of the drive that it was saved as. Missing when its owner has deleted that.
    pub asset_id: Option<i32>,
    /// The folder of the drive in which that is now, unless it is at the top.
    pub(super) asset_folder_id: Option<String>,
    pub(super) created_at: Timestamp,
}

#[cfg(test)]
impl Attachment {
    pub fn known(name: &str, size_bytes: i32, content_id: Option<&str>) -> Self {
        Self {
            id: 1,
            message_id: 1,
            remote_attachment_id: None,
            filename: Some(name.to_owned()),
            mime_type: None,
            size_bytes: Some(size_bytes),
            content_id: content_id.map(str::to_owned),
            is_inline: false,
            r2_key: None,
            asset_id: None,
            asset_folder_id: None,
            created_at: Timestamp::now(),
        }
    }
}

/// Someone who has written to the user.
#[derive(FromRow, Serialize)]
pub struct Sender {
    address: String,
    name: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct MessageFilter {
    #[garde(inner(length(chars, min = 1, max = 500)))]
    q: Option<String>,
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    #[garde(inner(range(min = 1)))]
    folder_id: Option<i32>,
    #[garde(inner(length(chars, min = 1, max = 255)))]
    from_address: Option<String>,
    #[garde(inner(length(chars, min = 1, max = 255)))]
    to_address: Option<String>,
    has_attachment: Option<bool>,
    is_read: Option<bool>,
    is_starred: Option<bool>,
    date_from: Option<Timestamp>,
    date_to: Option<Timestamp>,
    /// Leaves out what is in the trash or was reported as spam.
    exclude_junk: Option<bool>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

impl MessageFilter {
    /// The filter for a plain list, which knows fewer criteria than the search.
    pub fn for_list(self) -> Self {
        Self {
            q: None,
            from_address: None,
            to_address: None,
            has_attachment: None,
            date_from: None,
            date_to: None,
            exclude_junk: Some(false),
            ..self
        }
    }

    pub fn for_search(self) -> Self {
        Self {
            exclude_junk: self.exclude_junk.or(Some(true)),
            ..self
        }
    }

    fn push_to(&self, query: &mut QueryBuilder<MySql>, user_id: &str) {
        query
            .push(" WHERE message.account_id IN (SELECT id FROM mail_accounts WHERE user_id = ")
            .push_bind(user_id.to_owned());
        if let Some(id) = self.account_id {
            query.push(" AND id = ").push_bind(id);
        }
        query.push(")");
        if let Some(id) = self.folder_id {
            query.push(" AND message.folder_id = ").push_bind(id);
        }
        if let Some(text) = &self.q {
            query.push(" AND ");
            push_match(query, text);
        }
        if let Some(text) = &self.from_address {
            let text = like::containing(text);
            query
                .push(" AND (message.from_address->>'$.address' LIKE ")
                .push_bind(text.clone())
                .push(" OR message.from_address->>'$.name' LIKE ")
                .push_bind(text)
                .push(")");
        }
        if let Some(text) = &self.to_address {
            query
                .push(" AND JSON_SEARCH(message.to_addresses, 'one', ")
                .push_bind(like::containing(text))
                .push(", NULL, '$[*].address', '$[*].name') IS NOT NULL");
        }
        for (column, value) in [
            ("has_attachments", self.has_attachment),
            ("is_read", self.is_read),
            ("is_starred", self.is_starred),
        ] {
            if let Some(value) = value {
                query.push(" AND message.").push(column).push(" = ").push_bind(value);
            }
        }
        if let Some(date) = self.date_from {
            query.push(" AND message.received_at >= ").push_bind(date);
        }
        if let Some(date) = self.date_to {
            query.push(" AND message.received_at <= ").push_bind(date);
        }
        if self.exclude_junk == Some(true) {
            query.push(" AND message.folder_id NOT IN (SELECT id FROM mail_folders WHERE type IN ('trash', 'spam'))");
        }
    }
}

fn push_match(query: &mut QueryBuilder<MySql>, text: &str) {
    query
        .push("MATCH(message.subject, message.body_text) AGAINST(")
        .push_bind(text.to_owned())
        .push(" IN NATURAL LANGUAGE MODE)");
}

impl Mail {
    /// Returns one page of messages and how many there are in total. A search lists the best matches first.
    pub async fn messages(&self, user_id: &str, filter: &MessageFilter) -> sqlx::Result<(Vec<MessageSummary>, i64)> {
        let mut page = QueryBuilder::new("SELECT ");
        page.push(SUMMARY_COLUMNS).push(" FROM mail_messages message");
        filter.push_to(&mut page, user_id);
        page.push(" ORDER BY ");
        if let Some(text) = &filter.q {
            push_match(&mut page, text);
            page.push(" DESC, ");
        }
        page.push("message.received_at DESC, message.id DESC LIMIT ")
            .push_bind(filter.limit)
            .push(" OFFSET ")
            .push_bind(u64::from(filter.page - 1) * u64::from(filter.limit));
        let mut count = QueryBuilder::new("SELECT COUNT(*) FROM mail_messages message");
        filter.push_to(&mut count, user_id);
        tokio::try_join!(
            page.build_query_as().fetch_all(&self.database),
            count.build_query_scalar().fetch_one(&self.database)
        )
    }

    pub async fn thread(&self, user_id: &str, account_id: i32, thread_id: &str) -> Result<Vec<MessageSummary>> {
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(SUMMARY_COLUMNS)
            .push(" FROM mail_messages message JOIN mail_accounts account ON account.id = message.account_id WHERE account.id = ")
            .push_bind(account_id)
            .push(" AND account.user_id = ")
            .push_bind(user_id)
            .push(" AND message.thread_id = ")
            .push_bind(thread_id)
            .push(" ORDER BY message.sent_at, message.id");
        let messages = query.build_query_as().fetch_all(&self.database).await?;
        if messages.is_empty() {
            self.require_account(account_id, user_id).await?;
        }
        Ok(messages)
    }

    /// Lists who wrote the latest messages, under the names they used last.
    pub async fn senders(&self, user_id: &str, account_id: Option<i32>, limit: Option<u32>) -> sqlx::Result<Vec<Sender>> {
        let mut query = QueryBuilder::new(
            "SELECT COALESCE(message.from_address->>'$.address', '') AS address, COALESCE(message.from_address->>'$.name', '') AS name \
             FROM mail_messages message WHERE message.account_id IN (SELECT id FROM mail_accounts WHERE user_id = ",
        );
        query.push_bind(user_id);
        if let Some(id) = account_id {
            query.push(" AND id = ").push_bind(id);
        }
        query
            .push(") ORDER BY message.received_at DESC LIMIT ")
            .push_bind(limit.unwrap_or(MAX_SENDERS));
        let mut senders: Vec<Sender> = query.build_query_as().fetch_all(&self.database).await?;
        let mut seen = HashSet::new();
        senders.retain(|sender| !sender.address.is_empty() && seen.insert(sender.address.clone()));
        Ok(senders)
    }

    /// Finds those of some messages that the user has, without opening them.
    pub async fn summaries(&self, user_id: &str, ids: &[i32]) -> sqlx::Result<Vec<MessageSummary>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(SUMMARY_COLUMNS)
            .push(" FROM mail_messages message JOIN mail_accounts account ON account.id = message.account_id WHERE account.user_id = ")
            .push_bind(user_id)
            .push(" AND message.id IN ");
        push_list(&mut query, ids);
        query.build_query_as().fetch_all(&self.database).await
    }

    /// Finds a message by the name that its sender has given it. It has another number after the mailbox was read again.
    pub async fn id_of_named(&self, user_id: &str, message_id_header: &str) -> sqlx::Result<Option<i32>> {
        let id = sqlx::query_scalar!(
            "SELECT message.id FROM mail_messages AS message JOIN mail_accounts AS account ON account.id = message.account_id
             WHERE account.user_id = ? AND message.message_id_header = ? ORDER BY message.id DESC LIMIT 1",
            user_id,
            message_id_header
        );
        id.fetch_optional(&self.database).await
    }

    pub async fn message(&self, user_id: &str, id: i32) -> Result<Message> {
        let mut query = QueryBuilder::new("SELECT ");
        query
            .push(SUMMARY_COLUMNS)
            .push(", message.body_html, message.body_text FROM mail_messages message ")
            .push("JOIN mail_accounts account ON account.id = message.account_id WHERE message.id = ")
            .push_bind(id)
            .push(" AND account.user_id = ")
            .push_bind(user_id);
        let attachments = sqlx::query_as!(
            Attachment,
            r#"
            SELECT attachment.id, attachment.message_id, attachment.remote_attachment_id, attachment.filename, attachment.mime_type,
                   attachment.size_bytes, attachment.content_id, attachment.is_inline AS "is_inline: bool", attachment.r2_key,
                   attachment.asset_id, file.folder_id AS asset_folder_id, attachment.created_at
            FROM mail_attachments attachment
            LEFT JOIN cloud_assets file ON file.id = attachment.asset_id
            WHERE attachment.message_id = ?
            ORDER BY attachment.remote_attachment_id
            "#,
            id
        );
        let (message, attachments): (Option<Message>, _) = tokio::try_join!(
            query.build_query_as().fetch_optional(&self.database),
            attachments.fetch_all(&self.database)
        )?;
        let message = message.ok_or(AppError::MailMessageNotFound)?;
        Ok(Message { attachments, ..message })
    }

    /// Opens a message, which marks it as read. The answer still tells whether it was read before.
    pub async fn open_message(&self, user_id: &str, id: i32, marks_read: bool) -> Result<Message> {
        let message = self.message(user_id, id).await?;
        if marks_read {
            self.mark_opened(user_id, &message.summary).await;
        }
        Ok(message)
    }

    pub(super) async fn mark_opened(&self, user_id: &str, message: &MessageSummary) {
        if message.is_read {
            return;
        }
        let id = message.id;
        let mail = self.clone();
        let user_id = user_id.to_owned();
        let marked = async {
            let messages = mail.owned_messages(&user_id, &[id]).await?;
            mail.store_flag(&messages, FlagChange::READ).await?;
            Ok::<_, AppError>(messages)
        };
        match marked.await {
            Ok(messages) => self.background.spawn("mark as read", {
                let mail = self.clone();
                async move {
                    mail.send_flag(&user_id, &messages, FlagChange::READ).await;
                }
            }),
            Err(error) => tracing::error!(%error, "an opened message could not be marked as read"),
        }
    }
}
