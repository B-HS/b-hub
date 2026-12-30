use std::collections::HashSet;

use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;
use yrs::StateVector;

use super::{
    BASIC_VERSION, MAX_DOCUMENT_BYTES, MAX_UPDATE_BYTES, SCHEMA_VERSION,
    block::{Block, Outline, Titles, mentioned_pages},
    content::{Document, check_update, decode_state_vector},
    lock::{Encryption, LOCKED},
    markdown,
    node::Node,
    projection::VERSION as PROJECTION_VERSION,
};
use crate::{
    domain::Domain,
    error::{AppError, Result, retry_locked},
    heavy::{self, Lane},
    memo::{
        Memo,
        access::Role,
        activity::{self, ActivityKind},
        mutation::split,
        page::{Page, PageKind},
        space::Space,
    },
    time::Timestamp,
};

/// A document without anything in it, as Yjs writes it.
pub const EMPTY: [u8; 2] = [0, 0];
/// Updates up to this size are still taken when a document is full, because deleting something makes it longer at first.
const SMALL_UPDATE_BYTES: usize = 4 * 1024;
/// Working with documents from this size on takes so much memory that only one is read at a time.
const LARGE_BYTES: usize = 1024 * 1024;

/// What the database has of a document.
#[derive(Clone, Debug)]
pub struct Stored {
    pub state: Vec<u8>,
    pub schema_version: u16,
    pub revision: u32,
    /// How many bytes everything takes that is stored.
    pub size: u32,
    pub projected_update_id: u64,
    pub projection_version: u16,
    /// What has come in since the state was written, beginning with the oldest.
    pub updates: Vec<StoredUpdate>,
}

#[derive(Clone, Debug)]
pub struct StoredUpdate {
    pub id: u64,
    pub content: Vec<u8>,
}

/// What a device gets of the text of a page.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum StoredDocument {
    Open(OpenDocument),
    Locked(LockedDocument),
}

/// The text of a locked page, which the device has to decrypt.
#[derive(Debug, Serialize)]
pub struct LockedDocument {
    revision: u32,
    encryption: Encryption,
    /// In base64: the vector, the text and the tag.
    content: String,
}

/// What an editor needs to open a page, or to catch up with it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenDocument {
    revision: u32,
    /// Editors that only know an older version show the page, but must not write to it.
    schema_version: u16,
    /// Everything that the client does not have yet.
    update: String,
    /// What the hub has. The client sends what is missing from this.
    state_vector: String,
}

/// Something that somebody has written.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewUpdate {
    /// Names the update, so that it only counts once however often it is sent.
    #[garde(skip)]
    id: Uuid,
    #[garde(range(min = 1, max = SCHEMA_VERSION))]
    schema_version: u16,
    /// In base64.
    #[garde(skip)]
    update: String,
}

/// What became of an update.
#[derive(Debug, Serialize)]
pub struct Receipt {
    /// How often the document has changed.
    pub revision: u32,
    /// The number of the last change in the space.
    pub seq: u64,
    /// What an editor has to know to go on with it.
    #[serde(skip)]
    pub schema_version: u16,
}

impl Stored {
    /// Reads a document as it is at one moment. `None` means that nobody has written anything yet.
    pub async fn read(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Option<Self>> {
        let document = sqlx::query!(
            "SELECT state, schema_version, revision, size, projected_update_id, projection_version FROM memo_document WHERE page_id = ?",
            page_id
        );
        let Some(document) = document.fetch_optional(&mut *connection).await? else {
            return Ok(None);
        };
        let updates = sqlx::query_as!(
            StoredUpdate,
            "SELECT id, content FROM memo_document_update WHERE page_id = ? ORDER BY id",
            page_id
        );
        Ok(Some(Self {
            state: document.state,
            schema_version: document.schema_version,
            revision: document.revision,
            size: document.size,
            projected_update_id: document.projected_update_id,
            projection_version: document.projection_version,
            updates: updates.fetch_all(connection).await?,
        }))
    }

    fn empty() -> Self {
        Self {
            state: EMPTY.into(),
            schema_version: BASIC_VERSION,
            revision: 0,
            size: 0,
            projected_update_id: 0,
            projection_version: 0,
            updates: Vec::new(),
        }
    }

    /// Whether nobody but the devices of the user can read it.
    pub fn is_locked(&self) -> bool {
        self.schema_version == LOCKED
    }

    /// Whether the tables have less than the document, because a server ended before they followed.
    fn is_behind(&self) -> bool {
        let last = self.updates.last().map_or(0, |update| update.id);
        last > self.projected_update_id || (self.revision > 0 && self.projection_version < PROJECTION_VERSION)
    }

    /// The document of a version, which is always in one piece.
    pub fn from_state(state: Vec<u8>) -> Self {
        Self {
            size: u32::try_from(state.len()).unwrap_or(u32::MAX),
            state,
            ..Self::empty()
        }
    }

    /// The document in one piece, and the files that it shows.
    pub async fn whole(self) -> Result<(Vec<u8>, HashSet<Uuid>)> {
        let whole = self.with(|state, updates| {
            let document = Document::load(state, updates)?;
            let files = Outline::read(&document.nodes(), &Titles::new()).files;
            Ok((document.encode(), files))
        });
        whole.await
    }

    /// Does something with the document where it does not keep others waiting.
    pub async fn with<T: Send + 'static>(self, work: impl FnOnce(&[u8], &[Vec<u8>]) -> Result<T> + Send + 'static) -> Result<T> {
        let lane = if self.size as usize >= LARGE_BYTES {
            Lane::Large
        } else {
            Lane::Shared
        };
        let updates: Vec<_> = self.updates.into_iter().map(|update| update.content).collect();
        heavy::run(Domain::Memo, lane, move || work(&self.state, &updates)).await?
    }
}

/// An update that fits to what is stored.
pub struct CheckedUpdate {
    pub id: String,
    pub schema_version: u16,
    /// Whether an editor has written it, which would lose what it does not know. The hub leaves that as it is.
    pub is_from_editor: bool,
    pub content: Vec<u8>,
}

impl CheckedUpdate {
    /// Adds this to the document of a page, unless it is there already.
    pub async fn write(&self, connection: &mut MySqlConnection, space: &mut Space, user_id: &str, page_id: &str) -> Result<Receipt> {
        let page = Page::find(connection, &space.id, page_id).await?;
        page.refuse_if_locked()?;
        if page.is_read_only {
            return Err(AppError::MemoPageReadOnly);
        }
        let known = sqlx::query!(
            "SELECT schema_version, revision FROM memo_document WHERE page_id = ? FOR UPDATE",
            page_id
        )
        .fetch_optional(&mut *connection)
        .await?;
        let known_version = known.as_ref().map_or(0, |known| known.schema_version);
        let schema_version = self.schema_version.max(known_version);
        if let Some(known) = &known {
            if self.is_from_editor && known_version > self.schema_version {
                return Err(AppError::MemoClientOutdated);
            }
            let is_stored = sqlx::query_scalar!(
                "SELECT id FROM memo_document_update WHERE page_id = ? AND mutation_id = ?",
                page_id,
                self.id
            );
            if is_stored.fetch_optional(&mut *connection).await?.is_some() {
                return Ok(Receipt {
                    revision: known.revision,
                    seq: space.seq,
                    schema_version,
                });
            }
        }
        sqlx::query!(
            "INSERT INTO memo_document (page_id, state, schema_version, size) VALUES (?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE schema_version = new.schema_version, size = memo_document.size + new.size,
                                     revision = memo_document.revision + 1",
            page_id,
            &EMPTY[..],
            schema_version,
            u32::try_from(self.content.len()).unwrap_or(u32::MAX)
        )
        .execute(&mut *connection)
        .await?;
        sqlx::query!(
            "INSERT INTO memo_document_update (page_id, mutation_id, content, created_by) VALUES (?, ?, ?, ?)",
            page_id,
            self.id,
            self.content,
            user_id
        )
        .execute(&mut *connection)
        .await?;
        sqlx::query!(
            "UPDATE memo_page SET updated_at = ?, updated_by = ? WHERE id = ?",
            Timestamp::now(),
            user_id,
            page_id
        )
        .execute(&mut *connection)
        .await?;
        activity::note(connection, user_id, page_id, ActivityKind::Edited, None).await?;
        space.record(connection, page_id).await?;
        Ok(Receipt {
            revision: known.map_or(1, |known| known.revision + 1),
            seq: space.seq,
            schema_version,
        })
    }
}

impl Memo {
    /// Reads the text of a page for an editor, which may tell what it has already.
    pub async fn document(&self, user_id: &str, page_id: Uuid, state_vector: Option<&str>) -> Result<StoredDocument> {
        let known = state_vector.map(|text| {
            BASE64_URL_SAFE_NO_PAD
                .decode(text)
                .ok()
                .and_then(|bytes| decode_state_vector(&bytes))
        });
        let known = match known {
            Some(None) => return Err(AppError::MemoInvalidUpdate),
            Some(Some(known)) => known,
            None => StateVector::default(),
        };
        let stored = match self.stored(user_id, page_id).await {
            Err(AppError::MemoPageLocked) => return self.locked_document(user_id, page_id).await.map(StoredDocument::Locked),
            stored => stored?,
        };
        let (revision, schema_version) = (stored.revision, stored.schema_version);
        let encoded = stored.with(move |state, updates| {
            let document = Document::load(state, updates)?;
            Ok((document.encode_since(&known), document.state_vector()))
        });
        let (update, state_vector) = encoded.await?;
        Ok(StoredDocument::Open(OpenDocument {
            revision,
            schema_version,
            update: BASE64_STANDARD.encode(update),
            state_vector: BASE64_STANDARD.encode(state_vector),
        }))
    }

    async fn locked_document(&self, user_id: &str, page_id: Uuid) -> Result<LockedDocument> {
        let space = self.open(user_id, &page_id.to_string(), Role::Viewer).await?.space;
        let document = sqlx::query!(
            r#"SELECT document.revision, document.state, page.encryption AS "encryption: Json<Encryption>"
               FROM memo_document AS document JOIN memo_page AS page ON page.id = document.page_id WHERE page.id = ? AND page.space_id = ?"#,
            page_id.to_string(),
            space.id
        );
        let document = document.fetch_one(&self.database).await?;
        // Another device has unlocked it just now.
        let Some(Json(encryption)) = document.encryption else {
            return Err(AppError::MemoConflict);
        };
        Ok(LockedDocument {
            revision: document.revision,
            encryption,
            content: BASE64_STANDARD.encode(document.state),
        })
    }

    /// Stores what an editor has written, once it is sure that it fits to the rest. The tables follow a little later.
    pub async fn add_update(&self, user_id: &str, page_id: Uuid, new: NewUpdate) -> Result<Receipt> {
        let update = BASE64_STANDARD.decode(&new.update).map_err(|_| AppError::MemoInvalidUpdate)?;
        let space = self.open(user_id, &page_id.to_string(), Role::Editor).await?.space;
        let stored = self.stored(user_id, page_id).await?;
        let limit = MAX_DOCUMENT_BYTES * if update.len() <= SMALL_UPDATE_BYTES { 2 } else { 1 };
        if update.len() > MAX_UPDATE_BYTES || stored.size as usize + update.len() > limit {
            return Err(AppError::MemoDocumentTooLarge);
        }
        if stored.schema_version > new.schema_version {
            return Err(AppError::MemoClientOutdated);
        }
        let (revision, schema_version) = (stored.revision, stored.schema_version);
        let content = stored
            .with(move |state, updates| Ok(check_update(state, updates, &update)?.then_some(update)))
            .await?;
        let Some(content) = content else {
            return Ok(Receipt {
                revision,
                seq: space.seq,
                schema_version,
            });
        };
        let checked = CheckedUpdate {
            id: new.id.to_string(),
            schema_version: new.schema_version,
            is_from_editor: true,
            content,
        };
        let receipt = retry_locked(|| self.try_add_update(user_id, &space.user_id, page_id, &checked)).await??;
        self.projector.schedule(self.clone(), page_id);
        Ok(receipt)
    }

    async fn try_add_update(&self, user_id: &str, owner_id: &str, page_id: Uuid, checked: &CheckedUpdate) -> sqlx::Result<Result<Receipt>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        match split(checked.write(&mut transaction, &mut space, user_id, &page_id.to_string()).await)? {
            Ok(receipt) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.live
                    .written(page_id, (receipt.revision, receipt.schema_version), &checked.content);
                self.tell(&space);
                Ok(Ok(receipt))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// Lists what is written on a page, for programs.
    pub async fn blocks(&self, user_id: &str, page_id: Uuid) -> Result<Vec<Block>> {
        let (nodes, titles) = self.nodes(user_id, page_id).await?;
        Ok(Outline::read(&nodes, &titles).blocks)
    }

    /// Writes what is on a page as Markdown. The title is not a part of it.
    pub async fn markdown(&self, user_id: &str, page_id: Uuid) -> Result<String> {
        let (nodes, titles) = self.nodes(user_id, page_id).await?;
        Ok(markdown::write(&nodes, &titles))
    }

    /// Writes a version as Markdown.
    pub(in crate::memo) async fn markdown_of(&self, user_id: &str, state: Vec<u8>) -> Result<String> {
        let nodes = Stored::from_state(state)
            .with(|state, updates| Ok(Document::load(state, updates)?.nodes()))
            .await?;
        let titles = self.titles(user_id, &mentioned_pages(&nodes)).await?;
        Ok(markdown::write(&nodes, &titles))
    }

    /// Reads what is on a page, with the titles of the pages that it names.
    async fn nodes(&self, user_id: &str, page_id: Uuid) -> Result<(Vec<Node>, Titles)> {
        let stored = self.stored(user_id, page_id).await?;
        let nodes = stored.with(|state, updates| Ok(Document::load(state, updates)?.nodes())).await?;
        let titles = self.titles(user_id, &mentioned_pages(&nodes)).await?;
        Ok((nodes, titles))
    }

    /// Finds the document of a page. Those that nobody has written to are empty.
    pub(in crate::memo) async fn stored(&self, user_id: &str, id: Uuid) -> Result<Stored> {
        let space = self.open(user_id, &id.to_string(), Role::Viewer).await?.space;
        // Both parts of a document have to be from the same moment, because the one is written into the other from time to time.
        let mut transaction = self.database.begin().await?;
        let page_id = id.to_string();
        let page = Page::find(&mut transaction, &space.id, &page_id).await?;
        if page.kind != PageKind::Page {
            return Err(AppError::MemoPageHasNoText);
        }
        page.refuse_if_locked()?;
        let stored = Stored::read(&mut transaction, &page_id).await?;
        transaction.commit().await?;
        let stored = stored.unwrap_or_else(Stored::empty);
        if stored.is_behind() {
            self.projector.schedule(self.clone(), id);
        }
        Ok(stored)
    }

    /// Reads the titles of pages. Those that the user may not see are missing.
    pub(in crate::memo) async fn titles(&self, user_id: &str, page_ids: &HashSet<Uuid>) -> Result<Titles> {
        if page_ids.is_empty() {
            return Ok(Titles::new());
        }
        let ids = self.visible_to(user_id, page_ids.clone()).await?;
        let titles = sqlx::query!(
            r#"SELECT page.id, page.title FROM memo_page AS page
               JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named ON named.id = page.id"#,
            Json(&ids)
        );
        let titles = titles.fetch_all(&self.database).await?;
        Ok(titles.into_iter().map(|page| (page.id, page.title)).collect())
    }
}
