//! Locked pages, whose text only the devices of the user can read. The hub keeps it as one piece, and forgets all that it knew of it.

use std::collections::HashSet;

use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DOCUMENT_BYTES, SCHEMA_VERSION,
    content::{Document, check_update},
    store::{EMPTY, Receipt},
};
use crate::{
    domain::Domain,
    error::{AppError, Result, retry_locked},
    heavy::{self, Lane},
    memo::{
        Memo,
        activity::{self, ActivityKind},
        chunk::write_chunks,
        file,
        mutation::split,
        page::{Page, PageKind, SystemName},
        schedule::{self, Part},
        search,
        space::Space,
        vault::{self, WrappedKey},
    },
    time::Timestamp,
};

/// Stands for a text that the hub cannot read. It is above every version there will be, so that nobody writes updates to it, not even
/// a server that does not know of locked pages.
pub const LOCKED: u16 = u16::MAX;
/// The vector and the tag that AES-256-GCM adds.
const MIN_CONTENT_BYTES: usize = 12 + 16;
const MAX_CONTENT_BYTES: usize = MAX_DOCUMENT_BYTES + 1024;
const MAX_FILES: usize = 1000;

/// With what a page is encrypted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Encryption {
    /// The key of the user that has wrapped the one of the page.
    key_id: Uuid,
    wrapped_key: WrappedKey,
}

/// The text of a page as a device has encrypted it.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewLock {
    encryption: Encryption,
    /// The text that was encrypted. If somebody has written in the meantime, that would be lost.
    revision: u32,
    /// In base64: the vector, the text and the tag.
    content: String,
    /// The files in the text, which the device has encrypted as well.
    #[garde(length(max = MAX_FILES))]
    #[serde(default)]
    file_ids: HashSet<Uuid>,
}

/// What a device has written on a locked page.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct LockedContent {
    content: String,
    #[garde(length(max = MAX_FILES))]
    #[serde(default)]
    file_ids: HashSet<Uuid>,
    /// Another key for the page. It has to be one that the current key of the user has wrapped.
    #[serde(default)]
    encryption: Option<Encryption>,
}

/// The text of a page that shall be readable again.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct Unlock {
    #[garde(skip)]
    revision: u32,
    #[garde(range(min = 1, max = SCHEMA_VERSION))]
    schema_version: u16,
    /// The whole text as one update of Yjs, in base64.
    #[garde(skip)]
    update: String,
}

/// What replaces the text of a page.
struct Replacement {
    revision: u32,
    schema_version: u16,
    state: Vec<u8>,
    encryption: Option<Encryption>,
    change: Change,
}

enum Change {
    Lock(HashSet<Uuid>),
    Write(HashSet<Uuid>),
    Unlock,
}

fn decode_content(content: &str) -> Result<Vec<u8>> {
    let content = BASE64_STANDARD.decode(content).map_err(|_| AppError::MemoInvalidUpdate)?;
    if content.len() < MIN_CONTENT_BYTES {
        Err(AppError::MemoInvalidUpdate)
    } else if content.len() > MAX_CONTENT_BYTES {
        Err(AppError::MemoDocumentTooLarge)
    } else {
        Ok(content)
    }
}

impl Memo {
    /// Locks a page. In the same moment the hub forgets its text, its history and whatever follows from them.
    pub async fn lock(&self, user_id: &str, page_id: Uuid, new: NewLock) -> Result<Receipt> {
        let replacement = Replacement {
            revision: new.revision,
            schema_version: LOCKED,
            state: decode_content(&new.content)?,
            encryption: Some(new.encryption),
            change: Change::Lock(new.file_ids),
        };
        self.replace_text(user_id, page_id, &replacement).await
    }

    /// Writes the text of a locked page, if it is still the one that the device has read.
    pub async fn write_locked(&self, user_id: &str, page_id: Uuid, revision: u32, new: LockedContent) -> Result<Receipt> {
        let replacement = Replacement {
            revision,
            schema_version: LOCKED,
            state: decode_content(&new.content)?,
            encryption: new.encryption,
            change: Change::Write(new.file_ids),
        };
        self.replace_text(user_id, page_id, &replacement).await
    }

    /// Makes a locked page an ordinary one again. Everything that follows from its text comes back a little later.
    pub async fn unlock(&self, user_id: &str, page_id: Uuid, new: Unlock) -> Result<Receipt> {
        let update = BASE64_STANDARD.decode(&new.update).map_err(|_| AppError::MemoInvalidUpdate)?;
        if update.len() > MAX_DOCUMENT_BYTES {
            return Err(AppError::MemoDocumentTooLarge);
        }
        let read = move || -> Result<Vec<u8>> {
            check_update(&EMPTY, &[], &update)?;
            Ok(Document::load(&EMPTY, &[update])?.encode())
        };
        let replacement = Replacement {
            revision: new.revision,
            schema_version: new.schema_version,
            state: heavy::run(Domain::Memo, Lane::Large, read).await??,
            encryption: None,
            change: Change::Unlock,
        };
        let receipt = self.replace_text(user_id, page_id, &replacement).await?;
        self.projector.schedule(self.clone(), page_id);
        Ok(receipt)
    }

    async fn replace_text(&self, user_id: &str, page_id: Uuid, new: &Replacement) -> Result<Receipt> {
        self.space(user_id).await?;
        let id = page_id.to_string();
        let (receipt, lost) = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            let mut space = Space::lock(&mut transaction, user_id).await?;
            match split(new.write(&mut transaction, &mut space, &id).await)? {
                Ok(lost) => {
                    space.save(&mut transaction).await?;
                    transaction.commit().await?;
                    Ok(Ok((
                        Receipt {
                            revision: new.revision + 1,
                            seq: space.seq,
                            schema_version: new.schema_version,
                        },
                        (space, lost),
                    )))
                }
                Err(refusal) => Ok(Err(refusal)),
            }
        })
        .await??;
        self.live.changed(user_id, receipt.seq);
        let (space, lost) = lost;
        if space.changes_reminders {
            self.nudge(user_id, space.seq);
        }
        if !lost.is_empty() {
            self.delete_lost_files(&space, lost);
        }
        self.bell.notify_one();
        Ok(receipt)
    }
}

impl Replacement {
    /// Returns the files that nobody needs anymore because they are there encrypted now.
    async fn write(&self, connection: &mut MySqlConnection, space: &mut Space, page_id: &str) -> Result<HashSet<String>> {
        let user_id = space.user_id.clone();
        let page = Page::find(connection, &space.id, page_id).await?;
        self.check(connection, &page).await?;
        if let Some(encryption) = &self.encryption {
            vault::check_current(connection, &user_id, encryption.key_id).await?;
        }
        let revision = sqlx::query_scalar!("SELECT revision FROM memo_document WHERE page_id = ? FOR UPDATE", page_id);
        if revision.fetch_optional(&mut *connection).await?.unwrap_or(0) != self.revision {
            return Err(AppError::MemoStaleDocument);
        }
        let mut lost = HashSet::new();
        let kind = match &self.change {
            Change::Lock(file_ids) => {
                lost = forget_text(connection, space, page_id).await?;
                file::write_uses(connection, page_id, file_ids).await?;
                ActivityKind::Locked
            }
            Change::Write(file_ids) => {
                file::write_uses(connection, page_id, file_ids).await?;
                ActivityKind::Edited
            }
            Change::Unlock => ActivityKind::Unlocked,
        };
        // Nothing follows from a text that cannot be read, so its tables are never behind.
        let projection_version = if matches!(self.change, Change::Unlock) { 0 } else { LOCKED };
        sqlx::query!(
            "INSERT INTO memo_document (page_id, state, schema_version, size, projection_version) VALUES (?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE state = new.state, schema_version = new.schema_version, size = new.size, snippet = '', digest = NULL,
                                     projection_version = new.projection_version, revision = memo_document.revision + 1",
            page_id,
            self.state,
            self.schema_version,
            u32::try_from(self.state.len()).unwrap_or(u32::MAX),
            projection_version
        )
        .execute(&mut *connection)
        .await?;
        let encryption = match (&self.change, &self.encryption) {
            (Change::Unlock, _) => None,
            (_, Some(encryption)) => Some(Json(encryption.clone())),
            (_, None) => page.encryption,
        };
        sqlx::query!(
            "UPDATE memo_page SET encryption = ?, origin = IF(? IS NULL, origin, NULL), updated_at = ?, updated_by = ? WHERE id = ?",
            encryption,
            encryption,
            Timestamp::now(),
            user_id,
            page_id
        )
        .execute(&mut *connection)
        .await?;
        activity::note(connection, &user_id, page_id, kind, None).await?;
        space.record(connection, page_id).await?;
        Ok(lost)
    }

    /// Refuses what must not happen to a page as it is.
    async fn check(&self, connection: &mut MySqlConnection, page: &Page) -> Result<()> {
        if page.kind != PageKind::Page {
            return Err(AppError::MemoPageHasNoText);
        }
        if page.is_read_only {
            return Err(AppError::MemoPageReadOnly);
        }
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if !matches!(self.change, Change::Lock(_)) {
            return page.encryption.as_ref().map(|_| ()).ok_or(AppError::MemoPageNotLocked);
        }
        page.refuse_if_locked()?;
        let is_shown = sqlx::query_scalar!(
            r#"WITH RECURSIVE above (id, parent_id) AS (
                   SELECT id, parent_id FROM memo_page WHERE id = ?
                   UNION DISTINCT
                   SELECT parent.id, parent.parent_id FROM memo_page AS parent JOIN above ON parent.id = above.parent_id
               )
               SELECT EXISTS (
                   SELECT 1 FROM memo_publication JOIN above ON above.id = memo_publication.page_id
                   WHERE above.id = ? OR memo_publication.options->'$.includesChildren' = TRUE
               ) OR EXISTS (
                   SELECT 1 FROM memo_page JOIN above ON above.id = memo_page.id WHERE memo_page.system_name = ?
               ) OR EXISTS (
                   SELECT 1 FROM memo_grant JOIN above ON above.id = memo_grant.page_id WHERE memo_grant.role <> 'none'
               ) OR EXISTS (
                   SELECT 1 FROM memo_invite JOIN above ON above.id = memo_invite.page_id WHERE memo_invite.kind = 'invite' AND memo_invite.expires_at > ?
               ) OR EXISTS (SELECT 1 FROM memo_thread WHERE memo_thread.page_id = ?) AS "is_shown!: bool""#,
            page.id,
            page.id,
            SystemName::QuickNotes,
            Timestamp::now(),
            page.id
        );
        if is_shown.fetch_one(connection).await? || !page.tags.is_empty() || page.is_template {
            return Err(AppError::MemoCannotLock);
        }
        Ok(())
    }
}

/// Deletes what the hub knows of the text of a page. Returns the files that were in it or in its history.
async fn forget_text(connection: &mut MySqlConnection, space: &mut Space, page_id: &str) -> Result<HashSet<String>> {
    let files = sqlx::query_scalar!(
        r#"SELECT file_id AS "file_id!" FROM memo_file_page WHERE page_id = ?
           UNION SELECT used.file_id FROM memo_version, JSON_TABLE(file_ids, '$[*]' COLUMNS (file_id varchar(36) PATH '$')) AS used
           WHERE memo_version.page_id = ?"#,
        page_id,
        page_id
    );
    let files = files.fetch_all(&mut *connection).await?;
    for statement in [
        "DELETE FROM memo_document_update WHERE page_id = ?",
        "DELETE FROM memo_block WHERE page_id = ?",
        "DELETE FROM memo_link WHERE page_id = ?",
        "DELETE FROM memo_mention WHERE page_id = ?",
        "DELETE FROM memo_version WHERE page_id = ?",
    ] {
        sqlx::query(statement).bind(page_id).execute(&mut *connection).await?;
    }
    write_chunks(connection, page_id, &[]).await?;
    schedule::write(connection, space, page_id, Part::Body, &[]).await?;
    search::write_body(connection, page_id, "").await?;
    file::write_uses(connection, page_id, &HashSet::new()).await?;
    search::write_file_texts(connection, &HashSet::from([page_id.to_owned()])).await?;
    Ok(files.into_iter().collect())
}
