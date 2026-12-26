//! Difficulty tables: the one that comes with the server, the copies of those of other sites, those that an administrator stores,
//! and the one of the charts that are excluded.

mod blocked;
mod copy;
mod published;
mod refresh;
mod registered;
mod view;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use axum::body::Bytes;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::try_join;
use unicode_normalization::UnicodeNormalization;

use super::{Rbms, error::Result};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    javascript::{json, text},
};
use blocked::BlockedVersion;
use copy::CopyVersion;
use published::{REMOTE_TABLES, RemoteTable};

pub use copy::decompress;
#[allow(unused_imports, reason = "the scheduled job that starts this is not connected yet")]
pub use refresh::{CoursePlan, CourseSync, Outcome, Reason, RefreshOptions, TableCourses, TableRefreshReport};
pub use registered::TableInput;
#[allow(unused_imports, reason = "the routes of other bundles name these")]
pub use view::{TableDetail, TableRecord, TableRecords, TableSummary};

/// The table that comes with the server, as its maker publishes it. The answer to `data.json` has the same entries in the same order.
const INSANE1_HEADER: &str = include_str!("../../../assets/rbms/tables/insane1/header.json");
const INSANE1_DATA: &str = include_str!("../../../assets/rbms/tables/insane1/data.json");
const INSANE1_ID: &str = "insane1";
/// How many charts a search finds at most.
const MAX_FOUND: usize = 200;

static INSANE1: LazyLock<Arc<Table>> = LazyLock::new(|| Arc::new(read_bundled(INSANE1_ID, INSANE1_HEADER, INSANE1_DATA)));
static INSANE1_CHARTS: LazyLock<HashMap<&str, ChartText>> = LazyLock::new(|| {
    let entries = INSANE1.entries.iter().rev();
    let texts = entries.map(|entry| {
        let text = ChartText {
            title: &entry.title,
            artist: &entry.artist,
        };
        (entry.md5.as_str(), text)
    });
    texts.collect()
});

/// A difficulty table. Everything about it is shared, because tables have thousands of entries.
#[derive(Debug)]
pub struct Table {
    pub id: String,
    pub name: String,
    pub symbol: String,
    /// The levels in the order of the table, followed by those that only entries have.
    pub levels: Vec<String>,
    pub entries: Vec<TableEntry>,
    /// Only the levels that the table itself puts in an order.
    level_order: Vec<String>,
    /// A date, in whatever form the table has it.
    last_update: String,
    /// The courses, in the form in which their maker lists them.
    course: Option<Value>,
    /// What `data.json` answers with.
    data: Bytes,
    /// Of the file that the entries came from, which can differ from the answer.
    data_sha256: String,
    /// Missing for the tables of this server.
    origin: Option<TableOrigin>,
}

/// Where a copy came from.
#[derive(Clone, Copy, Debug)]
pub struct TableOrigin {
    source: &'static RemoteTable,
    /// In milliseconds, like the next one.
    pub fetched_at: i64,
    checked_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TableEntry {
    pub md5: String,
    pub level: String,
    pub title: String,
    pub artist: String,
    /// Where the song and the chart can be downloaded.
    pub url: String,
    pub url_diff: String,
    pub name_diff: String,
}

/// What a table knows about a chart that nobody has described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartText<'a> {
    pub title: &'a str,
    pub artist: &'a str,
}

/// The copies of the tables, which are only read again after they have changed.
#[derive(Clone, Default)]
pub struct Tables(Arc<Memory>);

#[derive(Default)]
struct Memory {
    /// By the id of the table. A copy that cannot be read is remembered too, so that this is only noticed once.
    copies: Mutex<HashMap<&'static str, Remembered<CopyVersion>>>,
    blocked: Mutex<Option<Remembered<BlockedVersion>>>,
    /// Requests that find an old table wait for the first of them, which reads the new one.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Remembered<V> {
    version: V,
    table: Option<Arc<Table>>,
}

impl Table {
    /// A table of which only the charts matter.
    #[cfg(test)]
    pub fn for_tests(id: &str, symbol: &str, entries: Vec<TableEntry>) -> Self {
        Self {
            id: id.to_owned(),
            name: String::new(),
            symbol: symbol.to_owned(),
            levels: Vec::new(),
            entries,
            level_order: Vec::new(),
            last_update: String::new(),
            course: None,
            data: Bytes::new(),
            data_sha256: String::new(),
            origin: None,
        }
    }

    /// When a copy was downloaded. The tables of this server only change together with it.
    pub fn fetched_at(&self) -> Option<i64> {
        self.origin.map(|origin| origin.fetched_at)
    }
}

impl Rbms {
    /// All tables that the server shows, in their order.
    pub async fn tables(&self) -> Result<Vec<Arc<Table>>> {
        let (versions, blocked) = try_join!(copy::versions(&self.services.database), blocked::version(&self.services.database))?;
        let mut tables = vec![INSANE1.clone()];
        for source in &REMOTE_TABLES {
            if let Some(version) = versions.iter().find(|version| version.table_id == source.id) {
                tables.extend(self.copy_of(source, version).await?);
            }
        }
        tables.extend(self.blocked_table(blocked).await?);
        Ok(tables)
    }

    /// Finds one of the tables that the server shows.
    pub async fn table(&self, id: &str) -> Result<Option<Arc<Table>>> {
        Ok(self.tables().await?.into_iter().find(|table| table.id == id))
    }

    /// The table that comes with the server. It needs no database, and the AI only looks at this one.
    #[allow(dead_code, reason = "bundle S11 uses this")]
    #[allow(clippy::unnecessary_wraps, clippy::unused_self, reason = "other bundles call it like this")]
    pub fn bundled_table(&self) -> Result<Arc<Table>> {
        Ok(INSANE1.clone())
    }

    /// The title and the artist of a chart by its MD5, from the tables that come with the server.
    #[allow(dead_code, reason = "bundle S2 uses this")]
    #[allow(clippy::unused_self, reason = "other bundles call it like this")]
    pub fn table_text(&self, md5: &str) -> Option<ChartText<'_>> {
        INSANE1_CHARTS.get(md5).copied()
    }

    /// Finds charts by their title or artist in the tables that come with the server, and returns their MD5.
    #[allow(dead_code, reason = "bundle S10 uses this")]
    #[allow(clippy::unused_self, reason = "other bundles call it like this")]
    pub fn search_tables(&self, query: &str) -> Vec<&'static str> {
        let query = comparable(text::trim(query));
        if query.is_empty() {
            return Vec::new();
        }
        let is_found = |entry: &&TableEntry| comparable(&entry.title).contains(&query) || comparable(&entry.artist).contains(&query);
        let found = INSANE1.entries.iter().filter(is_found);
        found.map(|entry| entry.md5.as_str()).take(MAX_FOUND).collect()
    }

    async fn copy_of(&self, source: &'static RemoteTable, version: &CopyVersion) -> Result<Option<Arc<Table>>> {
        let recall = || {
            let copies = self.tables.0.copies.lock().unwrap_or_else(PoisonError::into_inner);
            let known = copies.get(source.id).filter(|known| known.version == *version);
            known.map(|known| known.table.clone())
        };
        if let Some(table) = recall() {
            return Ok(table);
        }
        let _turn = self.tables.0.reading.lock().await;
        if let Some(table) = recall() {
            return Ok(table);
        }
        let Some(stored) = copy::load(&self.services.database, source.id).await? else {
            return Ok(None);
        };
        let version = stored.version.clone();
        let table = heavy::run(Domain::Rbms, Lane::Shared, move || copy::read(source, &stored)).await?;
        if table.is_none() {
            tracing::error!(table = source.id, "the copy of a difficulty table cannot be read");
        }
        let table = table.map(Arc::new);
        let remembered = Remembered {
            version,
            table: table.clone(),
        };
        let mut copies = self.tables.0.copies.lock().unwrap_or_else(PoisonError::into_inner);
        copies.insert(source.id, remembered);
        Ok(table)
    }

    async fn blocked_table(&self, version: BlockedVersion) -> Result<Option<Arc<Table>>> {
        let recall = || {
            let blocked = self.tables.0.blocked.lock().unwrap_or_else(PoisonError::into_inner);
            let known = blocked.as_ref().filter(|known| known.version == version);
            known.map(|known| known.table.clone())
        };
        if let Some(table) = recall() {
            return Ok(table);
        }
        let _turn = self.tables.0.reading.lock().await;
        if let Some(table) = recall() {
            return Ok(table);
        }
        let charts = blocked::list(&self.services.database).await?;
        let table = heavy::run(Domain::Rbms, Lane::Shared, move || blocked::table_of(charts, version)).await?;
        let table = table.map(Arc::new);
        let remembered = Remembered {
            version,
            table: table.clone(),
        };
        *self.tables.0.blocked.lock().unwrap_or_else(PoisonError::into_inner) = Some(remembered);
        Ok(table)
    }
}

fn read_bundled(id: &str, header: &str, data: &str) -> Table {
    #[derive(Deserialize)]
    struct Header {
        name: String,
        symbol: String,
        level_order: Vec<String>,
        last_update: String,
    }

    let header: Header = serde_json::from_str(header).expect("the header is valid");
    let content: Value = serde_json::from_str(data).expect("the entries are valid");
    let entries: Vec<TableEntry> = serde_json::from_str(data).expect("the entries are valid");
    Table {
        id: id.to_owned(),
        name: header.name,
        symbol: header.symbol,
        levels: all_levels(&header.level_order, &entries),
        entries,
        level_order: header.level_order,
        last_update: header.last_update,
        course: None,
        data: json::to_string(&content).into(),
        data_sha256: sha256(data.as_bytes()),
        origin: None,
    }
}

/// Adds the levels that only entries have, in the order in which they appear.
fn all_levels(level_order: &[String], entries: &[TableEntry]) -> Vec<String> {
    let mut known: HashSet<&str> = level_order.iter().map(String::as_str).collect();
    let others = entries.iter().map(|entry| entry.level.as_str()).filter(|level| known.insert(level));
    let others: Vec<_> = others.map(str::to_owned).collect();
    level_order.iter().cloned().chain(others).collect()
}

fn sha256(content: &[u8]) -> String {
    hex::encode(Sha256::digest(content))
}

/// Makes different ways to write the same text equal.
fn comparable(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
