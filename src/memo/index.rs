//! Vectors for the parts of memos, which another computer makes with a model that is too large for this one. It asks for work, and the hub
//! only stores what it sends. See `docs/memory/memo/features.md`.

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use tokio::{
    select,
    sync::{Notify, oneshot},
    time::{Instant, sleep_until, timeout},
};
use uuid::Uuid;

use super::Memo;
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

/// How long a vector is. Models that make longer ones are cut off, so all of them must have been trained for that.
pub const DIMENSIONS: usize = 1024;
/// What the hub works with until an administrator chooses something else.
const FIRST_MODEL: &str = "nlpai-lab/KURE-v1";
const CHUNKS_AT_ONCE: u32 = 32;
/// How long a part is kept from others that ask for work.
const LEASE: Duration = Duration::from_mins(2);
const MAX_WAIT_SECONDS: u64 = 25;
/// How long somebody who asks a question waits for its vector. Without one, the hub looks for the words alone.
const PATIENCE: Duration = Duration::from_millis(1500);
/// An index server that has not asked for so long is off, so nobody waits for it.
const PRESENT: TimeDelta = TimeDelta::minutes(1);
const MAX_RESULTS: usize = 256;
const ROWS_AT_ONCE: u32 = 1000;

/// Keeps what is given to index servers, and the questions that wait for them.
#[derive(Default)]
pub struct Desk {
    /// Parts that somebody works on, with the text that they had.
    leases: Mutex<HashMap<(u64, Vec<u8>), Instant>>,
    questions: Mutex<HashMap<Uuid, Waiting>>,
    news: Notify,
}

struct Waiting {
    text: String,
    is_given: bool,
    answer: oneshot::Sender<Vec<u8>>,
}

/// Who makes the vectors of a user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Indexer {
    /// The index server of the hub, whose administrator could read the text on its way.
    Server,
    /// A computer of the user.
    Device,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSettings {
    /// Missing while the user has not agreed to anything.
    indexer: Option<Indexer>,
    agreed_at: Option<Timestamp>,
    model: String,
    dimensions: usize,
    /// How many pages have something to index.
    page_count: i64,
    indexed_page_count: i64,
    /// When an index server last asked for work.
    server_seen_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct IndexChoice {
    /// `null` stops it, and deletes all vectors.
    indexer: Option<Indexer>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct WorkRequest {
    #[garde(custom(is_model_name))]
    model: String,
    #[garde(range(max = MAX_WAIT_SECONDS))]
    #[serde(default)]
    wait_seconds: u64,
}

#[derive(Debug, Default, Serialize)]
pub struct Work {
    questions: Vec<Question>,
    chunks: Vec<ChunkText>,
}

#[derive(Debug, Serialize)]
struct Question {
    id: Uuid,
    text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChunkText {
    id: u64,
    content_hash: String,
    /// The title of the page, and then the part.
    text: String,
}

/// What a computer of the user has to do.
#[derive(Debug, Serialize)]
pub struct PendingChunks {
    model: String,
    chunks: Vec<ChunkText>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct PendingQuery {
    #[garde(inner(range(min = 1, max = CHUNKS_AT_ONCE)))]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct IndexResults {
    #[garde(custom(is_model_name))]
    model: String,
    #[garde(length(max = MAX_RESULTS))]
    #[serde(default)]
    questions: Vec<QuestionVector>,
    #[garde(length(max = MAX_RESULTS))]
    #[serde(default)]
    chunks: Vec<ChunkVector>,
    /// Parts with which the model cannot do anything. Nobody gets them again until their text changes.
    #[garde(length(max = MAX_RESULTS))]
    #[serde(default)]
    failed: Vec<FailedChunk>,
}

#[derive(Debug, Deserialize)]
struct QuestionVector {
    id: Uuid,
    vector: Vector,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChunkVector {
    id: u64,
    content_hash: Hash,
    vector: Vector,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FailedChunk {
    id: u64,
    content_hash: Hash,
}

/// A direction with one byte for each dimension, in base64.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct Vector(pub Vec<u8>);

#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
struct Hash(Vec<u8>);

#[derive(Debug, Default, Serialize)]
pub struct IndexReceipt {
    stored: usize,
    /// How many parts have changed or gone meanwhile.
    stale: usize,
}

/// The model of the hub, and the one that takes its place as soon as it has vectors for everything.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexModels {
    pub current: String,
    pub next: Option<String>,
    server_seen_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ModelChoice {
    #[garde(custom(is_model_name))]
    model: String,
}

impl TryFrom<String> for Vector {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match BASE64_STANDARD.decode(text) {
            Ok(bytes) if bytes.len() == DIMENSIONS => Ok(Self(bytes)),
            _ => Err("vectors have 1024 bytes in base64"),
        }
    }
}

impl TryFrom<String> for Hash {
    type Error = hex::FromHexError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        hex::decode(text).map(Self)
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "garde passes the context like this")]
fn is_model_name(name: &str, (): &()) -> garde::Result {
    const MAX_BYTES: usize = 100;
    if name.is_empty() || !name.chars().all(|letter| letter.is_ascii_graphic()) {
        return Err(Reason::InvalidFormat.into());
    }
    if name.len() > MAX_BYTES {
        return Err(Reason::TooLong.with_limit(MAX_BYTES));
    }
    Ok(())
}

impl Desk {
    fn leases(&self) -> MutexGuard<'_, HashMap<(u64, Vec<u8>), Instant>> {
        self.leases.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn questions(&self) -> MutexGuard<'_, HashMap<Uuid, Waiting>> {
        self.questions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets those that wait for work look again.
    pub fn announce(&self) {
        self.news.notify_waiters();
    }

    fn take_questions(&self) -> Vec<Question> {
        let mut questions = self.questions();
        let waiting = questions.iter_mut().filter(|(_, question)| !question.is_given);
        waiting
            .map(|(id, question)| {
                question.is_given = true;
                Question {
                    id: *id,
                    text: question.text.clone(),
                }
            })
            .collect()
    }

    /// Waits for the vector of a question for as long as somebody would.
    async fn ask(&self, text: String) -> Option<Vec<u8>> {
        let id = Uuid::new_v4();
        let (answer, vector) = oneshot::channel();
        let waiting = Waiting {
            text,
            is_given: false,
            answer,
        };
        self.questions().insert(id, waiting);
        self.announce();
        let vector = timeout(PATIENCE, vector).await;
        self.questions().remove(&id);
        vector.ok()?.ok()
    }
}

impl IndexModels {
    fn knows(&self, model: &str) -> bool {
        self.current == model || self.next.as_deref() == Some(model)
    }
}

impl Memo {
    pub async fn index_settings(&self, user_id: &str) -> Result<IndexSettings> {
        let space = self.space(user_id).await?;
        let models = self.index_models().await?;
        let choice = sqlx::query!(
            r#"SELECT indexer AS "indexer: Indexer", agreed_at AS "agreed_at: Timestamp" FROM memo_index WHERE space_id = ?"#,
            space.id
        );
        let choice = choice.fetch_optional(&self.database).await?;
        let counts = sqlx::query!(
            r#"SELECT COUNT(*) AS "pages!", CAST(COALESCE(SUM(page.missing = 0), 0) AS SIGNED) AS "indexed!: i64" FROM (
                   SELECT chunk.page_id, SUM(known.chunk_id IS NULL) AS missing FROM memo_page AS page
                   JOIN memo_chunk AS chunk ON chunk.page_id = page.id
                   LEFT JOIN memo_embedding AS known
                       ON known.chunk_id = chunk.id AND known.model = ? AND known.content_hash = chunk.content_hash
                   WHERE page.space_id = ? AND page.trashed_at IS NULL GROUP BY chunk.page_id
               ) AS page"#,
            models.current,
            space.id
        );
        let counts = counts.fetch_one(&self.database).await?;
        Ok(IndexSettings {
            indexer: choice.as_ref().map(|choice| choice.indexer),
            agreed_at: choice.map(|choice| choice.agreed_at),
            model: models.current,
            dimensions: DIMENSIONS,
            page_count: counts.pages,
            indexed_page_count: counts.indexed,
            server_seen_at: models.server_seen_at,
        })
    }

    /// Lets something else make the vectors, or stops it and forgets them.
    pub async fn choose_indexer(&self, user_id: &str, choice: &IndexChoice) -> Result<IndexSettings> {
        let space = self.space(user_id).await?;
        let mut transaction = self.database.begin().await?;
        if let Some(indexer) = choice.indexer {
            sqlx::query!(
                "INSERT INTO memo_index (space_id, indexer, agreed_at) VALUES (?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE agreed_at = IF(memo_index.indexer = new.indexer, memo_index.agreed_at, new.agreed_at),
                                         indexer = new.indexer",
                space.id,
                indexer,
                Timestamp::now()
            )
            .execute(&mut *transaction)
            .await?;
        } else {
            sqlx::query!("DELETE FROM memo_index WHERE space_id = ?", space.id)
                .execute(&mut *transaction)
                .await?;
            sqlx::query!(
                "DELETE known FROM memo_embedding AS known
                 JOIN memo_chunk AS chunk ON chunk.id = known.chunk_id JOIN memo_page AS page ON page.id = chunk.page_id
                 WHERE page.space_id = ?",
                space.id
            )
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        self.desk.announce();
        self.index_settings(user_id).await
    }

    pub async fn index_models(&self) -> Result<IndexModels> {
        let rows = sqlx::query!(r#"SELECT role, name, seen_at AS "seen_at: Timestamp" FROM memo_index_model"#)
            .fetch_all(&self.database)
            .await?;
        let mut models = IndexModels {
            current: FIRST_MODEL.to_owned(),
            next: None,
            server_seen_at: rows.iter().filter_map(|row| row.seen_at).max(),
        };
        for row in rows {
            if row.role == "current" {
                models.current = row.name;
            } else {
                models.next = Some(row.name);
            }
        }
        Ok(models)
    }

    /// Lets another model take over once it has vectors for everything. Until then the old one answers.
    pub async fn choose_index_model(&self, choice: &ModelChoice) -> Result<IndexModels> {
        let models = self.index_models().await?;
        if models.current == choice.model {
            sqlx::query!("DELETE FROM memo_index_model WHERE role = 'next'")
                .execute(&self.database)
                .await?;
        } else {
            sqlx::query!(
                "INSERT INTO memo_index_model (role, name, chosen_at) VALUES ('next', ?, ?) AS new
                 ON DUPLICATE KEY UPDATE name = new.name, chosen_at = new.chosen_at, seen_at = NULL",
                choice.model,
                Timestamp::now()
            )
            .execute(&self.database)
            .await?;
        }
        self.index_models().await
    }

    async fn take_over(&self, model: &str) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        let next = sqlx::query_scalar!("SELECT name FROM memo_index_model WHERE role = 'next' FOR UPDATE");
        if next.fetch_optional(&mut *transaction).await?.as_deref() == Some(model) {
            sqlx::query!("DELETE FROM memo_index_model WHERE role = 'current'")
                .execute(&mut *transaction)
                .await?;
            sqlx::query!("UPDATE memo_index_model SET role = 'current' WHERE role = 'next'")
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            tracing::info!(model, "another model indexes the memos");
            let (memo, model) = (self.clone(), model.to_owned());
            self.background.spawn("memo-old-vectors", async move {
                if let Err(error) = memo.delete_other_vectors(&model).await {
                    tracing::error!(%error, "the vectors of an old model are left");
                }
            });
        }
        Ok(())
    }

    /// Deletes what a model has made that nobody asks anymore, a part at a time.
    async fn delete_other_vectors(&self, model: &str) -> sqlx::Result<()> {
        loop {
            let deleted = sqlx::query!("DELETE FROM memo_embedding WHERE model <> ? LIMIT ?", model, ROWS_AT_ONCE)
                .execute(&self.database)
                .await?;
            if deleted.rows_affected() < u64::from(ROWS_AT_ONCE) {
                return Ok(());
            }
        }
    }

    async fn note_index_server(&self, model: &str) -> sqlx::Result<()> {
        let now = Timestamp::now();
        // Whoever waits for work comes back every few seconds.
        let noted = sqlx::query!(
            "UPDATE memo_index_model SET seen_at = IF(seen_at > ?, seen_at, ?) WHERE name = ?",
            now - PRESENT / 4,
            now,
            model
        );
        if noted.execute(&self.database).await?.rows_affected() == 0 {
            sqlx::query!(
                "INSERT IGNORE INTO memo_index_model (role, name, chosen_at, seen_at) VALUES ('current', ?, ?, ?)",
                model,
                now,
                now
            )
            .execute(&self.database)
            .await?;
        }
        Ok(())
    }

    /// Something to do for an index server. It waits for a while if there is nothing.
    pub async fn index_work(&self, request: &WorkRequest) -> Result<Work> {
        let deadline = Instant::now() + Duration::from_secs(request.wait_seconds);
        let model = &request.model;
        loop {
            let news = self.desk.news.notified();
            tokio::pin!(news);
            // What comes in while this looks for work counts as well.
            news.as_mut().enable();
            let models = self.index_models().await?;
            if !models.knows(model) {
                return Err(AppError::MemoOtherModel);
            }
            self.note_index_server(model).await?;
            if models.current == *model {
                let questions = self.desk.take_questions();
                if !questions.is_empty() {
                    return Ok(Work { questions, chunks: vec![] });
                }
            }
            let (chunks, is_done) = self.lease_chunks(model).await?;
            if !chunks.is_empty() {
                return Ok(Work { questions: vec![], chunks });
            }
            if is_done && models.next.as_deref() == Some(model) {
                self.take_over(model).await?;
            }
            select! {
                () = &mut news => {}
                () = sleep_until(deadline) => return Ok(Work::default()),
                _ = self.background.closed_at() => return Ok(Work::default()),
            }
        }
    }

    /// Parts that nobody else works on, and whether there is nothing left to do at all.
    async fn lease_chunks(&self, model: &str) -> Result<(Vec<ChunkText>, bool)> {
        let now = Instant::now();
        let leased = {
            let mut leases = self.desk.leases();
            leases.retain(|_, until| *until > now);
            u32::try_from(leases.len()).unwrap_or(u32::MAX)
        };
        let missing = self
            .missing_chunks(model, Indexer::Server, None, leased.saturating_add(CHUNKS_AT_ONCE))
            .await?;
        let is_done = missing.is_empty();
        let mut leases = self.desk.leases();
        let mut chunks = Vec::new();
        for chunk in missing {
            let key = (chunk.id, chunk.content_hash.clone().into_bytes());
            if chunks.len() < CHUNKS_AT_ONCE as usize && !leases.contains_key(&key) {
                leases.insert(key, now + LEASE);
                chunks.push(chunk);
            }
        }
        Ok((chunks, is_done))
    }

    /// Parts that have no vector for the text that they have now.
    async fn missing_chunks(&self, model: &str, indexer: Indexer, space_id: Option<&str>, limit: u32) -> sqlx::Result<Vec<ChunkText>> {
        let chunks = sqlx::query!(
            "SELECT chunk.id, chunk.content, chunk.content_hash, page.title FROM memo_index AS wanted
             JOIN memo_page AS page ON page.space_id = wanted.space_id AND page.trashed_at IS NULL
             JOIN memo_chunk AS chunk ON chunk.page_id = page.id
             LEFT JOIN memo_embedding AS known ON known.chunk_id = chunk.id AND known.model = ?
             WHERE wanted.indexer = ? AND wanted.space_id = COALESCE(?, wanted.space_id)
                 AND (known.chunk_id IS NULL OR known.content_hash <> chunk.content_hash)
             LIMIT ?",
            model,
            indexer,
            space_id,
            limit
        );
        let chunks = chunks.fetch_all(&self.database).await?.into_iter().map(|chunk| ChunkText {
            id: chunk.id,
            content_hash: hex::encode(chunk.content_hash),
            text: format!("{}\n{}", chunk.title, chunk.content),
        });
        Ok(chunks.collect())
    }

    /// Takes what an index server has made. It can only write for those who let it.
    pub async fn store_index(&self, results: IndexResults) -> Result<IndexReceipt> {
        let models = self.index_models().await?;
        if !models.knows(&results.model) {
            return Err(AppError::MemoOtherModel);
        }
        let mut receipt = IndexReceipt::default();
        if models.current == results.model {
            for QuestionVector { id, vector } in &results.questions {
                let waiting = self.desk.questions().remove(id);
                let is_heard = waiting.is_some_and(|waiting| waiting.answer.send(vector.0.clone()).is_ok());
                receipt.count(is_heard);
            }
        }
        self.store_vectors(results, Indexer::Server, None, receipt).await
    }

    async fn store_vectors(
        &self,
        results: IndexResults,
        indexer: Indexer,
        space_id: Option<&str>,
        mut receipt: IndexReceipt,
    ) -> Result<IndexReceipt> {
        let made = results
            .chunks
            .into_iter()
            .map(|chunk| (chunk.id, chunk.content_hash.0, chunk.vector.0));
        // An empty one says that there is none to be had.
        let failed = results.failed.into_iter().map(|chunk| (chunk.id, chunk.content_hash.0, Vec::new()));
        for (id, content_hash, vector) in made.chain(failed) {
            let stored = sqlx::query!(
                "INSERT INTO memo_embedding (chunk_id, model, content_hash, vector)
                 SELECT chunk.id, ?, chunk.content_hash, ? FROM memo_chunk AS chunk
                 JOIN memo_page AS page ON page.id = chunk.page_id
                 JOIN memo_index AS wanted ON wanted.space_id = page.space_id
                 WHERE chunk.id = ? AND chunk.content_hash = ? AND wanted.indexer = ? AND wanted.space_id = COALESCE(?, wanted.space_id)
                 ON DUPLICATE KEY UPDATE content_hash = VALUES(content_hash), vector = VALUES(vector)",
                results.model,
                vector,
                id,
                content_hash,
                indexer,
                space_id
            );
            receipt.count(stored.execute(&self.database).await?.rows_affected() > 0);
            self.desk.leases().remove(&(id, hex::encode(content_hash).into_bytes()));
        }
        Ok(receipt)
    }

    /// What a computer of the user has to do, if the user wants it to.
    pub async fn pending_chunks(&self, user_id: &str, query: &PendingQuery) -> Result<PendingChunks> {
        let space_id = self.space_of_device(user_id).await?;
        let model = self.index_models().await?.current;
        let limit = query.limit.unwrap_or(CHUNKS_AT_ONCE);
        let chunks = self.missing_chunks(&model, Indexer::Device, Some(&space_id), limit).await?;
        Ok(PendingChunks { model, chunks })
    }

    pub async fn store_own_index(&self, user_id: &str, results: IndexResults) -> Result<IndexReceipt> {
        let space_id = self.space_of_device(user_id).await?;
        if self.index_models().await?.current != results.model {
            return Err(AppError::MemoOtherModel);
        }
        self.store_vectors(results, Indexer::Device, Some(&space_id), IndexReceipt::default())
            .await
    }

    async fn indexer_of(&self, space_id: &str) -> sqlx::Result<Option<Indexer>> {
        let choice = sqlx::query!(
            r#"SELECT indexer AS "indexer: Indexer" FROM memo_index WHERE space_id = ?"#,
            space_id
        );
        Ok(choice.fetch_optional(&self.database).await?.map(|choice| choice.indexer))
    }

    async fn space_of_device(&self, user_id: &str) -> Result<String> {
        let space = self.space(user_id).await?;
        match self.indexer_of(&space.id).await? {
            Some(Indexer::Device) => Ok(space.id),
            _ => Err(AppError::MemoIndexedElsewhere),
        }
    }

    /// The vector of a question and the model that it is from, if the user lets a server make it and one is there.
    pub(super) async fn vector_of(&self, space_id: &str, question: &str) -> Result<Option<Vec<u8>>> {
        if self.indexer_of(space_id).await? != Some(Indexer::Server) {
            return Ok(None);
        }
        let seen_at = self.index_models().await?.server_seen_at;
        if seen_at.is_none_or(|seen_at| seen_at < Timestamp::now() - PRESENT) {
            return Ok(None);
        }
        Ok(self.desk.ask(question.to_owned()).await)
    }
}

impl IndexReceipt {
    fn count(&mut self, is_stored: bool) {
        if is_stored {
            self.stored += 1;
        } else {
            self.stale += 1;
        }
    }
}
