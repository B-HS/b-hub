//! Files in memos, such as pictures and recordings. The drive stores them, and this knows where they are used.

use std::collections::HashSet;

use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{Memo, access::Role, list::Cursor, search, space::Space};
use crate::{
    drive::{MemoUpload, NewUpload, PreparedUpload},
    error::{AppError, Result, retry_locked},
    extract::Reason,
    time::Timestamp,
};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
const MAX_NAME_CHARS: usize = 255;
/// What devices read in a picture, a document or a recording.
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_SEGMENTS: usize = 10_000;
const HASH_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum FileKind {
    Image,
    Video,
    Audio,
    Pdf,
    /// Papers that somebody has photographed.
    Scan,
    Drawing,
    File,
}

/// A file that a client is about to send.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewFile {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// The page that it is for. The file belongs to whoever has the page, and needs their storage.
    page_id: Option<Uuid>,
    /// Follows from the type, unless it is a scan or a drawing.
    kind: Option<FileKind>,
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    name: String,
    #[garde(length(chars, max = 100))]
    mime_type: String,
    #[garde(range(min = 1))]
    size_bytes: i64,
    /// The SHA-256 of the content. What the user has in another memo is not sent again.
    #[garde(custom(is_hash))]
    file_hash: String,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u32>,
}

/// What is left out stays as it is.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FileChanges {
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    /// What a device has read in it.
    #[garde(inner(length(bytes, max = MAX_TEXT_BYTES)))]
    text: Option<String>,
    /// What a device has heard in it.
    #[garde(dive)]
    transcript: Option<Transcript>,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u32>,
}

/// What is said in a recording, in order.
#[derive(Debug, Serialize, Deserialize, Validate)]
#[garde(transparent)]
pub struct Transcript(#[garde(length(max = MAX_SEGMENTS), dive)] Vec<Segment>);

/// A part of what is said in a recording.
#[derive(Debug, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Segment {
    start_ms: u32,
    end_ms: u32,
    #[garde(length(chars, max = 5000))]
    text: String,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FileQuery {
    kind: Option<FileKind>,
    page_id: Option<Uuid>,
    cursor: Option<Cursor>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    id: String,
    kind: FileKind,
    name: String,
    mime_type: Option<String>,
    size_bytes: Option<i64>,
    /// How far the upload has come. Missing when the content is gone.
    status: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u32>,
    /// A small picture, ready to be shown.
    thumbnail: Option<String>,
    /// Whether a device has read or heard something in it.
    has_text: bool,
    /// The pages whose text has the file.
    page_ids: Vec<String>,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileList {
    items: Vec<File>,
    next_cursor: Option<Cursor>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDetail {
    #[serde(flatten)]
    file: File,
    /// Works without a session, but only for a few minutes. Missing until the content is there.
    url: Option<String>,
    text: Option<String>,
    transcript: Option<Json<Transcript>>,
}

#[derive(Serialize)]
pub struct PreparedFile {
    file: File,
    /// Where the content goes. Missing when the hub has it already.
    upload: Option<PreparedUpload>,
}

struct Row {
    id: String,
    kind: FileKind,
    name: String,
    width: Option<u32>,
    height: Option<u32>,
    duration_ms: Option<u32>,
    has_text: bool,
    created_at: Timestamp,
    page_ids: Json<Vec<String>>,
    mime_type: Option<String>,
    size_bytes: Option<i64>,
    status: Option<String>,
    thumbnail: Option<Vec<u8>>,
}

/// Looks for files in one space, whose number is always the first argument.
macro_rules! select_files {
    ($condition:literal, $space_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            Row,
            r#"SELECT file.id AS "id!", file.kind AS "kind!: FileKind", file.name AS "name!", file.width, file.height, file.duration_ms,
                      file.text IS NOT NULL OR file.transcript IS NOT NULL AS "has_text!: bool", file.created_at AS "created_at!",
                      (SELECT COALESCE(JSON_ARRAYAGG(used.page_id), JSON_ARRAY()) FROM (
                           SELECT page_id FROM memo_file_page WHERE file_id = file.id UNION SELECT page_id FROM memo_value WHERE file_id = file.id
                       ) AS used
                       JOIN memo_page AS page ON page.id = used.page_id AND page.space_id = file.space_id)
                          AS "page_ids!: Json<Vec<String>>",
                      asset.mime_type AS "mime_type?", asset.size_bytes AS "size_bytes?", asset.upload_status AS "status?",
                      asset.thumbnail_blob AS "thumbnail?"
               FROM memo_file AS file
               LEFT JOIN cloud_assets AS asset ON asset.id = file.asset_id AND asset.upload_status != 'deleted'
               WHERE file.space_id = ? AND "# + $condition,
            $space_id
            $(, $argument)*
        )
    };
}

fn is_hash(hash: &str, (): &()) -> garde::Result {
    if hash.len() == HASH_CHARS && hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl FileKind {
    fn of(mime_type: &str) -> Self {
        match mime_type.split('/').next() {
            Some("image") => Self::Image,
            Some("video") => Self::Video,
            Some("audio") => Self::Audio,
            _ if mime_type.starts_with("application/pdf") => Self::Pdf,
            _ => Self::File,
        }
    }
}

impl From<Row> for File {
    fn from(row: Row) -> Self {
        let thumbnail = row.thumbnail.filter(|image| !image.is_empty());
        Self {
            id: row.id,
            kind: row.kind,
            name: row.name,
            mime_type: row.mime_type,
            size_bytes: row.size_bytes,
            status: row.status,
            width: row.width,
            height: row.height,
            duration_ms: row.duration_ms,
            thumbnail: thumbnail.map(|image| format!("data:image/webp;base64,{}", BASE64_STANDARD.encode(image))),
            has_text: row.has_text,
            page_ids: row.page_ids.0,
            created_at: row.created_at,
        }
    }
}

impl Memo {
    /// Reserves space for a file and permits to send it. The client puts it into a text when that is done, or before.
    pub async fn prepare_file(&self, user_id: &str, new: NewFile) -> Result<PreparedFile> {
        let space = match new.page_id {
            Some(page_id) => self.open(user_id, &page_id.to_string(), Role::Editor).await?.space,
            None => self.space(user_id).await?,
        };
        let id = new.id.to_string();
        let owner = sqlx::query_scalar!("SELECT space_id FROM memo_file WHERE id = ?", id);
        if owner.fetch_optional(&self.database).await?.is_some_and(|owner| owner != space.id) {
            return Err(AppError::MemoIdTaken);
        }
        let kind = new.kind.unwrap_or_else(|| FileKind::of(&new.mime_type));
        let upload = NewUpload::of_memo(new.name.clone(), new.mime_type, new.size_bytes, new.file_hash.clone());
        let (asset_id, upload) = match self.drive.prepare_memo_file(&space.user_id, upload).await? {
            MemoUpload::New(upload) => (upload.asset_id, Some(upload)),
            MemoUpload::Known(asset_id) => (asset_id, None),
        };
        // An upload of the same content that broke off has made way for this one.
        sqlx::query!(
            "UPDATE memo_file SET asset_id = ? WHERE space_id = ? AND file_hash = ?",
            asset_id,
            space.id,
            new.file_hash
        )
        .execute(&self.database)
        .await?;
        sqlx::query!(
            "INSERT INTO memo_file (id, space_id, asset_id, file_hash, kind, name, width, height, duration_ms, detached_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, IF(EXISTS (SELECT 1 FROM memo_file_page WHERE file_id = ?), NULL, NOW(3))) AS new
             ON DUPLICATE KEY UPDATE asset_id = new.asset_id, file_hash = new.file_hash",
            id,
            space.id,
            asset_id,
            new.file_hash,
            kind,
            new.name,
            new.width,
            new.height,
            new.duration_ms,
            id
        )
        .execute(&self.database)
        .await?;
        self.delete_lost_files(&space, HashSet::new());
        Ok(PreparedFile {
            file: self.find_file(&space, &id).await?,
            upload,
        })
    }

    /// Finds the space of a file, if the user may do something with one of the pages that have it.
    async fn space_of_file(&self, user_id: &str, id: &str, needed: Role) -> Result<Space> {
        let own = self.space(user_id).await?;
        let owner = sqlx::query_scalar!(
            "SELECT space.user_id FROM memo_file AS file JOIN memo_space AS space ON space.id = file.space_id WHERE file.id = ?",
            id
        );
        let owner = owner.fetch_optional(&self.database).await?.ok_or(AppError::MemoFileNotFound)?;
        if owner == user_id {
            return Ok(own);
        }
        let pages = sqlx::query_scalar!(
            r#"SELECT page_id AS "page_id!" FROM memo_file_page WHERE file_id = ? UNION SELECT page_id FROM memo_value WHERE file_id = ?"#,
            id,
            id
        );
        for page_id in pages.fetch_all(&self.database).await? {
            match self.open(user_id, &page_id, needed).await {
                Ok(opened) => return Ok(opened.space),
                Err(error) if error.is_lasting() => {}
                Err(error) => return Err(error),
            }
        }
        Err(AppError::MemoFileNotFound)
    }

    /// Leaves out the pages that somebody else may not see.
    async fn show_file_to(&self, user_id: &str, space: &Space, mut file: File) -> Result<File> {
        if space.user_id != user_id {
            let ids = file.page_ids.iter().filter_map(|id| Uuid::parse_str(id).ok()).collect();
            file.page_ids = self.visible_to(user_id, ids).await?.iter().map(Uuid::to_string).collect();
        }
        Ok(file)
    }

    async fn find_file(&self, space: &Space, id: &str) -> Result<File> {
        let row = select_files!("file.id = ?", space.id, id).fetch_optional(&self.database).await?;
        row.map(Into::into).ok_or(AppError::MemoFileNotFound)
    }

    /// Lists the files that are in a text or a property, the latest first. Pages in the trash take theirs along.
    pub async fn files(&self, user_id: &str, query: FileQuery) -> Result<FileList> {
        let space = match query.page_id {
            Some(page_id) => self.open(user_id, &page_id.to_string(), Role::Viewer).await?.space,
            None => self.space(user_id).await?,
        };
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let page_id = query.page_id.map(|id| id.to_string());
        let (time, id) = query.cursor.map_or((None, None), |cursor| (cursor.time(), Some(cursor.id())));
        let rows = select_files!(
            "EXISTS (
                 SELECT 1 FROM (
                     SELECT page_id FROM memo_file_page WHERE file_id = file.id UNION SELECT page_id FROM memo_value WHERE file_id = file.id
                 ) AS used JOIN memo_page AS page ON page.id = used.page_id
                 WHERE page.space_id = file.space_id AND page.trashed_at IS NULL AND page.encryption IS NULL AND (? IS NULL OR page.id = ?)
             ) AND (? IS NULL OR file.kind = ?) AND (? IS NULL OR (file.created_at, file.id) < (?, ?))
             ORDER BY file.created_at DESC, file.id DESC LIMIT ?",
            space.id,
            page_id,
            page_id,
            query.kind,
            query.kind,
            time,
            time,
            id,
            limit + 1
        );
        let mut items: Vec<File> = rows.fetch_all(&self.database).await?.into_iter().map(Into::into).collect();
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        let next_cursor = items
            .last()
            .filter(|_| has_more)
            .and_then(|last| Cursor::at(last.created_at, &last.id));
        let mut shown = Vec::with_capacity(items.len());
        for file in items {
            shown.push(self.show_file_to(user_id, &space, file).await?);
        }
        Ok(FileList { items: shown, next_cursor })
    }

    pub async fn file(&self, user_id: &str, id: Uuid) -> Result<FileDetail> {
        let id = id.to_string();
        let space = self.space_of_file(user_id, &id, Role::Viewer).await?;
        let file = self.show_file_to(user_id, &space, self.find_file(&space, &id).await?).await?;
        let content = sqlx::query!(
            r#"SELECT asset_id, text, transcript AS "transcript: Json<Transcript>" FROM memo_file WHERE id = ?"#,
            id
        )
        .fetch_one(&self.database)
        .await?;
        let url = if file.status.as_deref() == Some("ready") {
            Some(self.drive.asset(content.asset_id, &space.user_id, true).await?.url)
        } else {
            None
        };
        Ok(FileDetail {
            file,
            url,
            text: content.text,
            transcript: content.transcript,
        })
    }

    pub async fn change_file(&self, user_id: &str, id: Uuid, changes: FileChanges) -> Result<File> {
        let id = id.to_string();
        let space = self.space_of_file(user_id, &id, Role::Editor).await?;
        sqlx::query!(
            "UPDATE memo_file SET name = COALESCE(?, name), text = COALESCE(?, text), transcript = COALESCE(?, transcript),
                                  width = COALESCE(?, width), height = COALESCE(?, height), duration_ms = COALESCE(?, duration_ms)
             WHERE id = ? AND space_id = ?",
            changes.name,
            changes.text,
            changes.transcript.map(Json),
            changes.width,
            changes.height,
            changes.duration_ms,
            id,
            space.id
        )
        .execute(&self.database)
        .await?;
        let page_ids = sqlx::query_scalar!("SELECT page_id FROM memo_file_page WHERE file_id = ?", id);
        let page_ids = page_ids.fetch_all(&self.database).await?.into_iter().collect();
        search::write_file_texts(&mut *self.database.acquire().await?, &page_ids).await?;
        self.show_file_to(user_id, &space, self.find_file(&space, &id).await?).await
    }

    /// Deletes a file from every page. The texts still name it, and clients show that it is gone.
    pub async fn delete_file(&self, user_id: &str, id: Uuid) -> Result<()> {
        let space = self.space(user_id).await?;
        let id = id.to_string();
        let asset_id = retry_locked(|| self.forget_file(&space.id, &id)).await?;
        // Another file may have the same content.
        if let Some(asset_id) = asset_id.ok_or(AppError::MemoFileNotFound)? {
            self.delete_content(user_id, asset_id).await?;
        }
        Ok(())
    }

    pub(super) async fn delete_content(&self, user_id: &str, asset_id: i32) -> Result<()> {
        match self.drive.delete_asset(asset_id, user_id).await {
            Ok(()) | Err(AppError::DriveAssetNotFound) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Deletes what is known of a file. Returns its content if nothing else has it. `None` means that there is no such file.
    pub(super) async fn forget_file(&self, space_id: &str, id: &str) -> sqlx::Result<Option<Option<i32>>> {
        let mut transaction = self.database.begin().await?;
        let asset_id = sqlx::query_scalar!(
            "SELECT asset_id FROM memo_file WHERE id = ? AND space_id = ? FOR UPDATE",
            id,
            space_id
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(asset_id) = asset_id else { return Ok(None) };
        sqlx::query!("DELETE FROM memo_file WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        let is_shared = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM memo_file WHERE asset_id = ? FOR SHARE) AS "is_shared: bool""#,
            asset_id
        )
        .fetch_one(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Some((!is_shared).then_some(asset_id)))
    }
}

/// Notes which files a page has now. A text can also name files that were deleted, or that a device has not prepared yet.
///
/// Files that no page has anymore stay for some time, because somebody may undo it.
pub(super) async fn write_uses(connection: &mut MySqlConnection, page_id: &str, file_ids: &HashSet<Uuid>) -> sqlx::Result<()> {
    let wanted: HashSet<_> = file_ids.iter().map(Uuid::to_string).collect();
    let known: HashSet<_> = sqlx::query_scalar!("SELECT file_id FROM memo_file_page WHERE page_id = ?", page_id)
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect();
    let changed: Vec<_> = wanted.symmetric_difference(&known).collect();
    if changed.is_empty() {
        return Ok(());
    }
    let changed = Json(changed);
    let new = Json(wanted.difference(&known).collect::<Vec<_>>());
    sqlx::query!(
        "DELETE FROM memo_file_page WHERE page_id = ? AND file_id IN (
             SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS changed
         )",
        page_id,
        changed
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!(
        "INSERT INTO memo_file_page (file_id, page_id)
         SELECT id, ? FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS new",
        page_id,
        new
    )
    .execute(&mut *connection)
    .await?;
    note_uses(connection, &changed).await
}

/// Notes since when files are neither in a text nor in the properties of a row, after either of them has changed.
pub(super) async fn note_uses(connection: &mut MySqlConnection, file_ids: &Json<Vec<&String>>) -> sqlx::Result<()> {
    sqlx::query!(
        "UPDATE memo_file SET detached_at = IF(
             EXISTS (SELECT 1 FROM memo_file_page WHERE file_id = memo_file.id) OR EXISTS (SELECT 1 FROM memo_value WHERE file_id = memo_file.id),
             NULL, COALESCE(detached_at, NOW(3))
         ) WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS changed)",
        file_ids
    )
    .execute(connection)
    .await?;
    Ok(())
}
