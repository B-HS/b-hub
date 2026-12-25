use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Mail,
    folder::recount,
    message::Addresses,
    remote::EmailAddress,
    sending::{references, single_line},
    text,
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// The folder for drafts in accounts whose mail server has none.
const LOCAL_FOLDER_ID: &str = "__local_drafts__";
const LOCAL_FOLDER_NAME: &str = "Drafts";
const REMOTE_ID_PREFIX: &str = "local-draft:";
/// Finds the messages that are only here, as [`is_local`] does.
pub const LOCAL_ID_PATTERN: &str = "local-draft:%";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    id: i32,
    account_id: i32,
    folder_id: i32,
    subject: Option<String>,
    snippet: Option<String>,
    from_address: Option<Json<EmailAddress>>,
    to_addresses: Json<Vec<EmailAddress>>,
    cc_addresses: Json<Vec<EmailAddress>>,
    bcc_addresses: Json<Vec<EmailAddress>>,
    body_html: Option<String>,
    body_text: Option<String>,
    is_read: bool,
    is_starred: bool,
    is_draft: bool,
    has_attachments: bool,
    thread_id: Option<String>,
    message_id_header: Option<String>,
    in_reply_to: Option<String>,
    references: Option<String>,
    sent_at: Option<Timestamp>,
    received_at: Option<Timestamp>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewDraft {
    #[garde(range(min = 1))]
    account_id: i32,
    #[serde(default)]
    #[garde(dive)]
    to: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    cc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    bcc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(length(chars, max = 1000), custom(single_line))]
    subject: String,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_html: Option<String>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_text: Option<String>,
    #[garde(inner(length(chars, max = 500), custom(single_line)))]
    in_reply_to: Option<String>,
    #[garde(inner(length(chars, max = 2000), custom(single_line)))]
    references: Option<String>,
    #[garde(inner(range(min = 1)))]
    reply_to_message_id: Option<i32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct DraftChanges {
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    #[garde(dive)]
    to: Option<Vec<EmailAddress>>,
    #[garde(dive)]
    cc: Option<Vec<EmailAddress>>,
    #[garde(dive)]
    bcc: Option<Vec<EmailAddress>>,
    #[garde(inner(length(chars, max = 1000), custom(single_line)))]
    subject: Option<String>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_html: Option<String>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_text: Option<String>,
    #[garde(inner(length(chars, max = 500), custom(single_line)))]
    in_reply_to: Option<String>,
    #[garde(inner(length(chars, max = 2000), custom(single_line)))]
    references: Option<String>,
}

/// Whether a message was written here and is not on any mail server, even if its folder is.
pub fn is_local(remote_message_id: &str) -> bool {
    remote_message_id.starts_with(REMOTE_ID_PREFIX)
}

/// Where the drafts of an account are kept, and who writes them.
struct Desk {
    folder_id: i32,
    author: EmailAddress,
}

/// The conversation to which a draft belongs.
#[derive(Default)]
struct Conversation {
    message_id: Option<String>,
    references: Option<String>,
    thread_id: Option<String>,
}

fn list(addresses: Addresses) -> Json<Vec<EmailAddress>> {
    addresses.unwrap_or_default()
}

impl Mail {
    async fn desk(&self, user_id: &str, account_id: i32) -> Result<Desk> {
        let account = sqlx::query!(
            r#"
            SELECT email, display_name,
                   (SELECT id FROM mail_folders WHERE account_id = account.id AND type = 'drafts' ORDER BY id LIMIT 1) AS folder_id
            FROM mail_accounts account
            WHERE id = ? AND user_id = ?
            "#,
            account_id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailAccountNotFound)?;
        let folder_id = match account.folder_id {
            Some(id) => id,
            None => self.create_drafts_folder(account_id).await?,
        };
        Ok(Desk {
            folder_id,
            author: EmailAddress {
                name: account.display_name.unwrap_or_default(),
                address: account.email,
            },
        })
    }

    async fn create_drafts_folder(&self, account_id: i32) -> Result<i32> {
        let inserted = sqlx::query!(
            "
            INSERT INTO mail_folders (account_id, remote_folder_id, name, type)
            VALUES (?, ?, ?, 'drafts')
            ON DUPLICATE KEY UPDATE id = LAST_INSERT_ID(id), type = 'drafts'
            ",
            account_id,
            LOCAL_FOLDER_ID,
            LOCAL_FOLDER_NAME
        )
        .execute(&self.database)
        .await?;
        Ok(i32::try_from(inserted.last_insert_id()).expect("id is an INT column"))
    }

    async fn conversation(&self, user_id: &str, message_id: i32) -> Result<Conversation> {
        let original = sqlx::query!(
            "
            SELECT message.message_id_header, message.references_header, message.thread_id
            FROM mail_messages message
            JOIN mail_accounts account ON account.id = message.account_id
            WHERE message.id = ? AND account.user_id = ?
            ",
            message_id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailMessageNotFound)?;
        Ok(Conversation {
            references: references(original.references_header.as_deref(), original.message_id_header.as_deref()),
            message_id: original.message_id_header,
            thread_id: original.thread_id,
        })
    }

    pub async fn create_draft(&self, user_id: &str, new: NewDraft) -> Result<Draft> {
        let conversation = async {
            match new.reply_to_message_id {
                Some(id) => self.conversation(user_id, id).await,
                None => Ok(Conversation::default()),
            }
        };
        let (desk, conversation) = tokio::try_join!(self.desk(user_id, new.account_id), conversation)?;
        let mut draft = Draft {
            id: 0,
            account_id: new.account_id,
            folder_id: desk.folder_id,
            snippet: text::snippet(new.body_text.as_deref(), new.body_html.as_deref()),
            subject: Some(new.subject),
            from_address: Some(Json(desk.author)),
            to_addresses: Json(new.to),
            cc_addresses: Json(new.cc),
            bcc_addresses: Json(new.bcc),
            body_html: new.body_html,
            body_text: new.body_text,
            is_read: true,
            is_starred: false,
            is_draft: true,
            has_attachments: false,
            thread_id: conversation.thread_id,
            message_id_header: None,
            in_reply_to: new.in_reply_to.or(conversation.message_id),
            references: new.references.or(conversation.references),
            sent_at: None,
            received_at: Some(Timestamp::now()),
        };
        let mut transaction = self.database.begin().await?;
        let inserted = sqlx::query!(
            "
            INSERT INTO mail_messages (account_id, folder_id, remote_message_id, thread_id, in_reply_to, references_header, from_address,
                                       to_addresses, cc_addresses, bcc_addresses, subject, body_html, body_text, snippet, is_read,
                                       is_draft, received_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 1, ?)
            ",
            draft.account_id,
            draft.folder_id,
            format!("{REMOTE_ID_PREFIX}{}", Uuid::new_v4()),
            draft.thread_id,
            draft.in_reply_to,
            draft.references,
            draft.from_address as _,
            draft.to_addresses as _,
            draft.cc_addresses as _,
            draft.bcc_addresses as _,
            draft.subject,
            draft.body_html,
            draft.body_text,
            draft.snippet,
            draft.received_at
        )
        .execute(&mut *transaction)
        .await?;
        recount(&mut transaction, &[draft.folder_id]).await?;
        transaction.commit().await?;
        draft.id = i32::try_from(inserted.last_insert_id()).expect("id is an INT column");
        Ok(draft)
    }

    async fn draft(&self, user_id: &str, id: i32) -> Result<Draft> {
        let draft = sqlx::query!(
            r#"
            SELECT message.account_id, message.folder_id, message.subject, message.snippet,
                   message.from_address AS "from_address: Json<EmailAddress>",
                   message.to_addresses AS "to_addresses: Json<Vec<EmailAddress>>",
                   message.cc_addresses AS "cc_addresses: Json<Vec<EmailAddress>>",
                   message.bcc_addresses AS "bcc_addresses: Json<Vec<EmailAddress>>",
                   message.body_html, message.body_text, message.is_read AS "is_read: bool", message.is_starred AS "is_starred: bool",
                   message.has_attachments AS "has_attachments: bool", message.thread_id, message.message_id_header,
                   message.in_reply_to, message.references_header, message.sent_at, message.received_at
            FROM mail_messages message
            JOIN mail_accounts account ON account.id = message.account_id
            WHERE message.id = ? AND message.is_draft = 1 AND account.user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailMessageNotFound)?;
        Ok(Draft {
            id,
            account_id: draft.account_id,
            folder_id: draft.folder_id,
            subject: draft.subject,
            snippet: draft.snippet,
            from_address: draft.from_address,
            to_addresses: list(draft.to_addresses),
            cc_addresses: list(draft.cc_addresses),
            bcc_addresses: list(draft.bcc_addresses),
            body_html: draft.body_html,
            body_text: draft.body_text,
            is_read: draft.is_read,
            is_starred: draft.is_starred,
            is_draft: true,
            has_attachments: draft.has_attachments,
            thread_id: draft.thread_id,
            message_id_header: draft.message_id_header,
            in_reply_to: draft.in_reply_to,
            references: draft.references_header,
            sent_at: draft.sent_at,
            received_at: draft.received_at,
        })
    }

    pub async fn change_draft(&self, user_id: &str, id: i32, changes: DraftChanges) -> Result<Draft> {
        let mut draft = self.draft(user_id, id).await?;
        let old_folder_id = draft.folder_id;
        if let Some(account_id) = changes.account_id.filter(|id| *id != draft.account_id) {
            let desk = self.desk(user_id, account_id).await?;
            draft.account_id = account_id;
            draft.folder_id = desk.folder_id;
            draft.from_address = Some(Json(desk.author));
        }
        if changes.body_html.is_some() || changes.body_text.is_some() {
            draft.body_html = changes.body_html.or(draft.body_html);
            draft.body_text = changes.body_text.or(draft.body_text);
            draft.snippet = text::snippet(draft.body_text.as_deref(), draft.body_html.as_deref());
        }
        draft.to_addresses = changes.to.map_or(draft.to_addresses, Json);
        draft.cc_addresses = changes.cc.map_or(draft.cc_addresses, Json);
        draft.bcc_addresses = changes.bcc.map_or(draft.bcc_addresses, Json);
        draft.subject = changes.subject.or(draft.subject);
        draft.in_reply_to = changes.in_reply_to.or(draft.in_reply_to);
        draft.references = changes.references.or(draft.references);

        let mut connection = self.database.acquire().await?;
        sqlx::query!(
            "
            UPDATE mail_messages
            SET account_id = ?, folder_id = ?, from_address = ?, to_addresses = ?, cc_addresses = ?, bcc_addresses = ?, subject = ?,
                body_html = ?, body_text = ?, snippet = ?, in_reply_to = ?, references_header = ?, updated_at = ?
            WHERE id = ?
            ",
            draft.account_id,
            draft.folder_id,
            draft.from_address as _,
            draft.to_addresses as _,
            draft.cc_addresses as _,
            draft.bcc_addresses as _,
            draft.subject,
            draft.body_html,
            draft.body_text,
            draft.snippet,
            draft.in_reply_to,
            draft.references,
            Timestamp::now(),
            id
        )
        .execute(&mut *connection)
        .await?;
        if draft.folder_id != old_folder_id {
            recount(&mut connection, &[old_folder_id, draft.folder_id]).await?;
        }
        Ok(draft)
    }

    pub async fn delete_draft(&self, user_id: &str, id: i32) -> Result<()> {
        let folder_id = sqlx::query_scalar!(
            "
            SELECT message.folder_id
            FROM mail_messages message
            JOIN mail_accounts account ON account.id = message.account_id
            WHERE message.id = ? AND message.is_draft = 1 AND account.user_id = ?
            ",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailMessageNotFound)?;
        let mut connection = self.database.acquire().await?;
        sqlx::query!("DELETE FROM mail_messages WHERE id = ?", id)
            .execute(&mut *connection)
            .await?;
        recount(&mut connection, &[folder_id]).await?;
        Ok(())
    }
}
