//! Writes what is in the documents into tables, so that the database can find it. The documents themselves stay the only truth, and all of
//! this can be made again from them.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use sqlx::{MySqlConnection, QueryBuilder, types::Json};
use tokio::{
    select,
    time::{Instant, sleep_until},
};
use uuid::Uuid;

use super::{
    block::{Block, Link, Outline, TextDigest, Titles},
    chunk::{self, Chunk},
    content::Document,
    lock::LOCKED,
    store::Stored,
};
use crate::{
    background::Background,
    error::{Result, retry_locked},
    memo::{
        Memo,
        chunk::write_chunks,
        comment::{self, Naming},
        file,
        schedule::{self, Part},
        search,
        space::Space,
        tag,
    },
    text::truncated,
};

/// Goes up when the tables get something else from the same documents. What was written by an older version is written again.
pub const VERSION: u16 = 5;
/// How long nobody writes before the tables follow.
const QUIET: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
/// How long they may stay behind while somebody keeps writing.
const PATIENCE: Duration = Duration::from_secs(10);
/// From so many updates on, they are put together, however small they are.
const MANY_UPDATES: usize = 200;
const SNIPPET_CHARS: usize = 200;
const MAX_KIND_CHARS: usize = 40;
/// How many rows are written with one statement.
const ROWS_AT_ONCE: usize = 200;
const PAGES_AT_ONCE: u32 = 200;

/// Waits for a pause in the writing of each page.
#[derive(Clone)]
pub struct Projector {
    background: Background,
    /// When somebody last wrote on a page whose tables are behind.
    edited: Arc<Mutex<HashMap<Uuid, Instant>>>,
}

/// What the tables get from a document.
struct Projection {
    page_id: String,
    /// The last update that is in it.
    update_id: u64,
    outline: Outline,
    chunks: Vec<Chunk>,
    snippet: String,
    /// The document as one piece, if it is time to put it together.
    state: Option<Vec<u8>>,
}

/// A block as it is in the table.
#[derive(Debug, PartialEq)]
struct Row {
    id: String,
    parent_id: Option<String>,
    position: u32,
    kind: String,
    text: String,
    is_checked: Option<bool>,
    props: Option<Json<serde_json::Value>>,
}

impl Projector {
    pub fn new(background: Background) -> Self {
        Self {
            background,
            edited: Arc::default(),
        }
    }

    fn edited(&self) -> MutexGuard<'_, HashMap<Uuid, Instant>> {
        self.edited.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Brings the tables up to date when the writing pauses.
    pub fn schedule(&self, memo: Memo, page_id: Uuid) {
        match self.edited().entry(page_id) {
            // Somebody is waiting already.
            Entry::Occupied(mut entry) => drop(entry.insert(Instant::now())),
            Entry::Vacant(entry) => {
                entry.insert(Instant::now());
                let projector = self.clone();
                self.background.spawn("memo-projection", async move {
                    projector.wait_for_pause(page_id).await;
                    if let Err(error) = memo.project(page_id).await {
                        tracing::error!(%error, %page_id, "the tables of a memo stay behind");
                    }
                });
            }
        }
    }

    async fn wait_for_pause(&self, page_id: Uuid) {
        let latest = Instant::now() + PATIENCE;
        loop {
            let due = self.edited().get(&page_id).map_or(latest, |edited| latest.min(*edited + QUIET));
            if Instant::now() >= due || self.background.is_closing() {
                break;
            }
            select! {
                () = sleep_until(due) => {}
                // Nobody would do it later.
                _ = self.background.closed_at() => {}
            }
        }
        // What comes in from now on waits again.
        self.edited().remove(&page_id);
    }
}

impl Row {
    fn new(position: usize, block: Block) -> Self {
        Self {
            id: block.id,
            parent_id: block.parent_id,
            position: u32::try_from(position).unwrap_or(u32::MAX),
            kind: truncated(&block.kind, MAX_KIND_CHARS),
            text: block.text,
            is_checked: block.is_checked,
            props: (!block.props.is_empty()).then(|| Json(block.props.into())),
        }
    }
}

impl Memo {
    /// Goes on with what the last server has left behind when it ended.
    pub async fn resume(&self) -> Result<()> {
        self.courier.resume().await?;
        self.catch_up().await
    }

    /// Writes the tables again that get something else since this server is there, one page after the other.
    async fn catch_up(&self) -> Result<()> {
        let mut last = String::new();
        loop {
            let ids = sqlx::query_scalar!(
                "SELECT document.page_id FROM memo_document AS document WHERE document.page_id > ? AND (document.projection_version < ? OR EXISTS (
                     SELECT 1 FROM memo_document_update AS content
                     WHERE content.page_id = document.page_id AND content.id > document.projected_update_id
                 )) ORDER BY document.page_id LIMIT ?",
                last,
                VERSION,
                PAGES_AT_ONCE
            )
            .fetch_all(&self.database)
            .await?;
            let Some(id) = ids.last() else { return Ok(()) };
            last.clone_from(id);
            for id in ids.iter().filter_map(|id| Uuid::parse_str(id).ok()) {
                if self.background.is_closing() {
                    return Ok(());
                }
                // One that cannot be read must not keep the others waiting.
                if let Err(error) = self.project(id).await {
                    tracing::error!(%error, page_id = %id, "the tables of a memo stay behind");
                }
            }
        }
    }

    /// Writes what is on a page into the tables, as it is now.
    pub(in crate::memo) async fn project(&self, id: Uuid) -> Result<()> {
        let page_id = id.to_string();
        let mut transaction = self.database.begin().await?;
        let stored = Stored::read(&mut transaction, &page_id).await?;
        transaction.commit().await?;
        let Some(stored) = stored.filter(|stored| !stored.is_locked()) else {
            return Ok(());
        };
        let update_id = stored.updates.last().map_or(stored.projected_update_id, |update| update.id);
        if update_id == stored.projected_update_id && stored.projection_version == VERSION {
            return Ok(());
        }
        let pending: usize = stored.updates.iter().map(|update| update.content.len()).sum();
        // Writing all of it takes longer the more there is, so a long document waits for more updates.
        let is_due = pending * 2 >= stored.state.len() || stored.updates.len() >= MANY_UPDATES;
        let projection = stored.with(move |state, updates| {
            let document = Document::load(state, updates)?;
            let outline = Outline::read(&document.nodes(), &Titles::new());
            Ok(Projection {
                page_id,
                update_id,
                snippet: outline.snippet(SNIPPET_CHARS),
                chunks: chunk::cut(&outline.blocks),
                outline,
                state: is_due.then(|| document.encode()),
            })
        });
        let projection = projection.await?;
        retry_locked(|| self.try_store(&projection)).await?;
        self.keep_version_now_and_then(id).await
    }

    async fn try_store(&self, projection: &Projection) -> sqlx::Result<()> {
        let mut transaction = self.database.begin().await?;
        let Some(mut space) = Space::lock_of_page(&mut transaction, &projection.page_id).await? else {
            return Ok(());
        };
        let current = sqlx::query!(
            r#"SELECT projected_update_id, projection_version, schema_version, snippet, digest AS "digest: Json<TextDigest>"
               FROM memo_document WHERE page_id = ? FOR UPDATE"#,
            projection.page_id
        )
        .fetch_one(&mut *transaction)
        .await?;
        // Somebody has locked the page in the meantime, and nothing of it may come back.
        if current.schema_version == LOCKED {
            return Ok(());
        }
        // Another one was faster, and knows as much or more.
        if current.projection_version == VERSION && current.projected_update_id >= projection.update_id {
            return Ok(());
        }
        projection.write_blocks(&mut transaction).await?;
        projection.write_links(&mut transaction).await?;
        let mut files = comment::commented_files(&mut transaction, &projection.page_id).await?;
        files.extend(&projection.outline.files);
        file::write_uses(&mut transaction, &projection.page_id, &files).await?;
        search::write_body(&mut transaction, &projection.page_id, &projection.outline.text()).await?;
        search::write_file_texts(&mut transaction, &HashSet::from([projection.page_id.clone()])).await?;
        let has_new_chunks = write_chunks(&mut transaction, &projection.page_id, &projection.chunks).await?;
        let user_id = space.user_id.clone();
        let has_other_tags = tag::write_tags(&mut transaction, &user_id, &projection.page_id, &projection.outline.tags).await?;
        self.write_named(&mut transaction, &mut space, projection).await?;
        let digest = projection.outline.digest();
        let is_shown_differently =
            has_other_tags || current.snippet != projection.snippet || current.digest.map(|Json(digest)| digest) != digest;
        let reminders = &projection.outline.reminders;
        let has_other_reminders = schedule::write(&mut transaction, &mut space, &projection.page_id, Part::Body, reminders).await?;
        sqlx::query!(
            "UPDATE memo_document SET projected_update_id = ?, projection_version = ?, snippet = ?, digest = ? WHERE page_id = ?",
            projection.update_id,
            VERSION,
            projection.snippet,
            digest.map(Json),
            projection.page_id
        )
        .execute(&mut *transaction)
        .await?;
        if let Some(state) = &projection.state {
            projection.put_together(&mut transaction, state).await?;
        }
        if is_shown_differently {
            space.record(&mut transaction, &projection.page_id).await?;
        }
        let is_noted = is_shown_differently || has_other_reminders;
        if is_noted {
            space.save(&mut transaction).await?;
        }
        transaction.commit().await?;
        if has_new_chunks {
            self.desk.announce();
        }
        if has_other_reminders {
            self.bell.notify_one();
        }
        if is_noted {
            self.tell(&space);
        } else {
            self.tell_of(&space.notifications);
        }
        Ok(())
    }

    /// Tells those whom the text calls now. Whoever has written last is taken for the one who calls them.
    async fn write_named(&self, connection: &mut MySqlConnection, space: &mut Space, projection: &Projection) -> sqlx::Result<()> {
        let page_id = &projection.page_id;
        let writer = sqlx::query_scalar!(
            r#"SELECT COALESCE((SELECT created_by FROM memo_document_update WHERE page_id = ? AND id <= ? ORDER BY id DESC LIMIT 1), updated_by)
                   AS "writer: String" FROM memo_page WHERE id = ?"#,
            page_id,
            projection.update_id,
            page_id
        );
        let writer = writer.fetch_one(&mut *connection).await?;
        let naming = Naming {
            page_id,
            owner_id: &space.user_id,
            user_id: writer.as_deref().unwrap_or(&space.user_id),
        };
        let blocks = &projection.outline.blocks;
        let text_of = |id: &str| {
            blocks
                .iter()
                .find(|block| block.id == id)
                .map_or_default(|block| block.text.clone())
        };
        let notifications = comment::write_mentions(connection, &naming, &projection.outline.mentions, text_of).await?;
        space.notifications.extend(notifications);
        Ok(())
    }
}

impl Projection {
    /// Replaces the state and the updates that are in it now.
    async fn put_together(&self, connection: &mut MySqlConnection, state: &[u8]) -> sqlx::Result<()> {
        sqlx::query!(
            "DELETE FROM memo_document_update WHERE page_id = ? AND id <= ?",
            self.page_id,
            self.update_id
        )
        .execute(&mut *connection)
        .await?;
        sqlx::query!(
            "UPDATE memo_document SET state = ?, size = LENGTH(state) + (
                 SELECT COALESCE(SUM(LENGTH(content)), 0) FROM memo_document_update WHERE memo_document_update.page_id = memo_document.page_id
             ) WHERE page_id = ?",
            state,
            self.page_id
        )
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Writes the blocks that are not in the table as they are now. Mostly that is the one that somebody writes in.
    async fn write_blocks(&self, connection: &mut MySqlConnection) -> sqlx::Result<()> {
        let known = sqlx::query_as!(
            Row,
            r#"SELECT id, parent_id, position, type AS kind, text, is_checked AS "is_checked: bool", props AS "props: Json<serde_json::Value>"
               FROM memo_block WHERE page_id = ?"#,
            self.page_id
        );
        let mut known: HashMap<_, _> = known
            .fetch_all(&mut *connection)
            .await?
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect();
        let rows = self
            .outline
            .blocks
            .iter()
            .cloned()
            .enumerate()
            .map(|(position, block)| Row::new(position, block));
        let changed: Vec<_> = rows.filter(|row| known.remove(&row.id).as_ref() != Some(row)).collect();
        for rows in changed.chunks(ROWS_AT_ONCE) {
            let mut query = QueryBuilder::new("INSERT INTO memo_block (page_id, id, parent_id, position, type, text, is_checked, props) ");
            query.push_values(rows, |mut values, row| {
                values
                    .push_bind(&self.page_id)
                    .push_bind(&row.id)
                    .push_bind(&row.parent_id)
                    .push_bind(row.position)
                    .push_bind(&row.kind)
                    .push_bind(&row.text)
                    .push_bind(row.is_checked)
                    .push_bind(&row.props);
            });
            query.push(
                " AS new ON DUPLICATE KEY UPDATE parent_id = new.parent_id, position = new.position, type = new.type, text = new.text,
                  is_checked = new.is_checked, props = new.props",
            );
            query.build().execute(&mut *connection).await?;
        }
        // What is left is not in the document anymore.
        let gone: Vec<_> = known.into_keys().collect();
        if !gone.is_empty() {
            sqlx::query!(
                "DELETE FROM memo_block WHERE page_id = ? AND id IN (
                     SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS gone
                 )",
                self.page_id,
                Json(gone)
            )
            .execute(connection)
            .await?;
        }
        Ok(())
    }

    async fn write_links(&self, connection: &mut MySqlConnection) -> sqlx::Result<()> {
        let known = sqlx::query!(
            r#"SELECT block_id, target_page_id, target_block_id, kind = 'synced' AS "is_synced: bool" FROM memo_link WHERE page_id = ? ORDER BY id"#,
            self.page_id
        );
        let known = known.fetch_all(&mut *connection).await?;
        let known = known.into_iter().filter_map(|link| {
            Some(Link {
                block_id: link.block_id,
                page_id: link.target_page_id.parse().ok()?,
                target_block_id: link.target_block_id.and_then(|id| id.parse().ok()),
                is_synced: link.is_synced,
            })
        });
        if known.eq(self.outline.links.iter().cloned()) {
            return Ok(());
        }
        sqlx::query!("DELETE FROM memo_link WHERE page_id = ?", self.page_id)
            .execute(&mut *connection)
            .await?;
        for links in self.outline.links.chunks(ROWS_AT_ONCE) {
            let mut query = QueryBuilder::new("INSERT INTO memo_link (page_id, block_id, kind, target_page_id, target_block_id) ");
            query.push_values(links, |mut values, link| {
                values
                    .push_bind(&self.page_id)
                    .push_bind(&link.block_id)
                    .push_bind(if link.is_synced { "synced" } else { "page" })
                    .push_bind(link.page_id.to_string())
                    .push_bind(link.target_block_id.map(|id| id.to_string()));
            });
            query.build().execute(&mut *connection).await?;
        }
        Ok(())
    }
}
