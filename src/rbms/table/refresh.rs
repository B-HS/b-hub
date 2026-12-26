//! Copies the tables of other sites once a day.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{body::Bytes, http::header::ACCEPT, http::header::USER_AGENT};
use reqwest::StatusCode;
use serde::Serialize;
use strum::IntoStaticStr;
use url::Url;

use super::{
    TableEntry,
    copy::{self, CopyVersion, NewCopy, StoredCopy},
    published::{Header, REMOTE_TABLES, RemoteTable, read_entries, refuse_duplicates},
    sha256,
};
use crate::{
    domain::Domain,
    heavy::{self, Busy, Lane},
    rbms::{
        Rbms,
        course::{
            catalog::{self, GroupPlan},
            table::{TableSource, read_table},
        },
        dan::award_for_courses,
        error::{RbmsError, Result},
    },
    time::Timestamp,
};

const MAX_HEADER_BYTES: usize = 1024 * 1024;
const MAX_DATA_BYTES: usize = 8 * MAX_HEADER_BYTES;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
/// How often work asks for its turn, which takes three seconds each time. A whole refresh has to end before its caller gives up.
const TURN_ATTEMPTS: usize = 8;
const AGENT: &str = "R-BMS table sync (+https://bms.hyuns.uk)";
/// A first copy with fewer charts than this is not the real table.
const MIN_FIRST_ENTRIES: usize = 500;
/// How much of a table has to remain, and how much of it may change in a day.
const MIN_KEPT_PERCENT: usize = 90;
const MAX_CHANGED_PERCENT: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoStaticStr, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Outcome {
    Saved,
    Unchanged,
    /// The table could be downloaded, but it does not look like it should.
    Rejected,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoStaticStr, Serialize)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Reason {
    FetchFailed,
    HttpStatus,
    TooLarge,
    NotJson,
    HeaderInvalid,
    NameMismatch,
    SymbolMismatch,
    DataUrlOffSite,
    EntriesInvalid,
    DuplicateMd5,
    TooFewEntries,
    Shrank,
    ChangedTooMuch,
    CourseSyncFailed,
    UnexpectedError,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RefreshOptions {
    /// Accepts a table that lost many charts or changed a lot, after somebody has looked at it.
    pub allows_large_changes: bool,
    /// Tells what would happen without changing anything.
    pub is_preview: bool,
}

/// What happened to a table, in numbers and fixed words only.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableRefreshReport {
    pub table_id: &'static str,
    pub outcome: Outcome,
    pub reason: Option<Reason>,
    pub entries: Option<usize>,
    pub added: Option<usize>,
    pub removed: Option<usize>,
    pub releveled: Option<usize>,
    pub courses: Option<GroupPlan>,
    /// How many dans players got for results that they had already. Missing if no course began to earn one.
    pub awarded: Option<usize>,
}

/// How the charts of a table differ from those that are stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub added: usize,
    pub removed: usize,
    pub releveled: usize,
}

/// A table that was downloaded and looks like one.
struct Downloaded {
    header: Header,
    header_content: Bytes,
    header_sha256: String,
    data_url: Url,
    data_content: Bytes,
    data_sha256: String,
    entries: Vec<TableEntry>,
}

/// Why a table was not stored: something about the table, or something that nobody expected.
enum Failure {
    Refused(Reason),
    Broken(RbmsError),
}

impl Reason {
    const fn outcome(self) -> Outcome {
        match self {
            Self::FetchFailed | Self::HttpStatus | Self::TooLarge | Self::UnexpectedError => Outcome::Failed,
            _ => Outcome::Rejected,
        }
    }
}

impl From<Reason> for Failure {
    fn from(reason: Reason) -> Self {
        Self::Refused(reason)
    }
}

impl From<Busy> for Failure {
    fn from(_: Busy) -> Self {
        Self::Refused(Reason::UnexpectedError)
    }
}

impl From<RbmsError> for Failure {
    fn from(error: RbmsError) -> Self {
        Self::Broken(error)
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self::Broken(error.into())
    }
}

impl TableRefreshReport {
    fn new(source: &RemoteTable, outcome: Outcome, reason: Option<Reason>) -> Self {
        Self {
            table_id: source.id,
            outcome,
            reason,
            entries: None,
            added: None,
            removed: None,
            releveled: None,
            courses: None,
            awarded: None,
        }
    }

    fn with_difference(self, entries: usize, difference: Difference) -> Self {
        Self {
            entries: Some(entries),
            added: Some(difference.added),
            removed: Some(difference.removed),
            releveled: Some(difference.releveled),
            ..self
        }
    }

    /// What the table remembers about the last time that somebody looked at it.
    fn mark(&self) -> String {
        let outcome: &str = self.outcome.into();
        match self.reason {
            Some(reason) => format!("{outcome}:{}", <&str>::from(reason)),
            None => outcome.to_owned(),
        }
    }

    fn log(&self) {
        let (outcome, reason) = (<&str>::from(self.outcome), self.reason.map(<&str>::from));
        let Self {
            table_id: table,
            entries,
            added,
            removed,
            releveled,
            ..
        } = self;
        if reason.is_none() {
            tracing::info!(
                table,
                outcome,
                entries,
                added,
                removed,
                releveled,
                "a difficulty table was looked at"
            );
        } else {
            tracing::error!(
                table,
                outcome,
                reason,
                entries,
                added,
                removed,
                releveled,
                "a difficulty table was not copied"
            );
        }
    }
}

impl Rbms {
    /// Copies the tables one after the other, so that their site gets one request at a time. One that fails keeps its last copy and
    /// does not stop the next one.
    pub async fn refresh_tables(&self, options: RefreshOptions) -> Result<Vec<TableRefreshReport>> {
        let versions = copy::versions(&self.services.database).await?;
        let mut reports = Vec::new();
        for source in &REMOTE_TABLES {
            let previous = versions.iter().find(|version| version.table_id == source.id);
            let refreshed = match self.refresh_table(source, previous, options).await {
                Err(Failure::Refused(reason)) => {
                    let report = TableRefreshReport::new(source, reason.outcome(), Some(reason));
                    self.mark_checked(&report, previous, options).await.map(|()| report)
                }
                Err(Failure::Broken(error)) => Err(error),
                Ok(report) => Ok(report),
            };
            let report = refreshed.unwrap_or_else(|error| {
                tracing::error!(table = source.id, ?error, "copying a difficulty table failed");
                TableRefreshReport::new(source, Outcome::Failed, Some(Reason::UnexpectedError))
            });
            report.log();
            reports.push(report);
        }
        if !options.is_preview {
            self.forget_rank_points();
        }
        Ok(reports)
    }

    async fn refresh_table(
        &self,
        source: &'static RemoteTable,
        previous: Option<&CopyVersion>,
        options: RefreshOptions,
    ) -> Result<TableRefreshReport, Failure> {
        let table = self.download_table(source).await?;
        let count = table.entries.len();

        let is_same = |previous: &&CopyVersion| previous.header_sha256 == table.header_sha256 && previous.data_sha256 == table.data_sha256;
        if let Some(previous) = previous.filter(is_same) {
            let report = TableRefreshReport::new(source, Outcome::Unchanged, None).with_difference(count, Difference::default());
            self.mark_checked(&report, Some(previous), options).await?;
            return Ok(self.sync_courses(source, &table, previous.fetched_at, report, options).await);
        }

        let stored = match previous {
            Some(_) => copy::load(&self.services.database, source.id).await?,
            None => None,
        };
        let known = match stored {
            Some(stored) => {
                let stored = Arc::new(stored);
                in_turn(move || entries_of(&stored)).await?
            }
            None => None,
        };
        let difference = compare(known.as_deref().unwrap_or_default(), &table.entries);
        let known_count = known.map(|known| known.len());
        if let Err(reason) = judge(known_count, count, difference, options.allows_large_changes) {
            let report = TableRefreshReport::new(source, reason.outcome(), Some(reason)).with_difference(count, difference);
            self.mark_checked(&report, previous, options).await?;
            return Ok(report);
        }

        let saved_at = Timestamp::now();
        if !options.is_preview && !self.save_copy(source, &table, saved_at, previous).await? {
            // Somebody else was faster.
            return Ok(TableRefreshReport::new(source, Outcome::Unchanged, None).with_difference(count, difference));
        }
        let report = TableRefreshReport::new(source, Outcome::Saved, None).with_difference(count, difference);
        Ok(self.sync_courses(source, &table, saved_at.millis(), report, options).await)
    }

    async fn download_table(&self, source: &'static RemoteTable) -> Result<Downloaded, Failure> {
        let header_url = Url::parse(source.header_url).map_err(|_| Reason::FetchFailed)?;
        let header_content = self.download(&header_url, MAX_HEADER_BYTES).await?;
        let header = Header::read(&header_content)?;
        let data_url = header.check(source)?;
        let data_content = self.download(&data_url, MAX_DATA_BYTES).await?;
        let read = move || {
            let entries = read_entries(&data_content)?;
            refuse_duplicates(&entries)?;
            Ok::<_, Reason>(Downloaded {
                header,
                header_sha256: sha256(&header_content),
                header_content,
                data_url,
                data_sha256: sha256(&data_content),
                data_content,
                entries,
            })
        };
        Ok(in_turn(read).await??)
    }

    /// Asks for a file. Whoever answers has to be the host that was asked.
    async fn download(&self, url: &Url, max_bytes: usize) -> Result<Bytes, Reason> {
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Reason::FetchFailed);
        }
        let request = self.services.outbound.get_guarded(url).timeout(FETCH_TIMEOUT);
        let request = request.header(USER_AGENT, AGENT).header(ACCEPT, "application/json");
        let mut response = request.send().await.map_err(|_| Reason::FetchFailed)?;
        let status = response.status();
        if status.is_redirection() {
            return Err(Reason::FetchFailed);
        }
        if response.content_length().is_some_and(|length| length > max_bytes as u64) {
            return Err(Reason::TooLarge);
        }
        let mut content = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Reason::FetchFailed)? {
            content.extend_from_slice(&chunk);
            if content.len() > max_bytes {
                return Err(Reason::TooLarge);
            }
        }
        if status == StatusCode::OK {
            Ok(content.into())
        } else {
            Err(Reason::HttpStatus)
        }
    }

    async fn mark_checked(&self, report: &TableRefreshReport, previous: Option<&CopyVersion>, options: RefreshOptions) -> Result<()> {
        if !options.is_preview && previous.is_some() {
            copy::mark_checked(&self.services.database, report.table_id, Timestamp::now(), &report.mark()).await?;
        }
        Ok(())
    }

    /// Stores a copy, unless another one has been stored in the meantime.
    async fn save_copy(
        &self,
        source: &'static RemoteTable,
        table: &Downloaded,
        saved_at: Timestamp,
        previous: Option<&CopyVersion>,
    ) -> Result<bool, Failure> {
        let (header, data) = (table.header_content.clone(), table.data_content.clone());
        let compress = move || Ok::<_, std::io::Error>((copy::compress(&header)?, copy::compress(&data)?));
        let compressed = in_turn(compress).await?;
        let (header_gz, data_gz) = compressed.map_err(|error| RbmsError::internal(error.to_string()))?;
        let copy = NewCopy {
            source,
            data_url: table.data_url.as_str(),
            header_sha256: &table.header_sha256,
            data_sha256: &table.data_sha256,
            header_gz: &header_gz,
            data_gz: &data_gz,
            entry_count: table.entries.len(),
            level_count: super::all_levels(&[], &table.entries).len(),
            outcome: Outcome::Saved.into(),
            saved_at,
        };
        let previous = previous.map(|previous| previous.data_sha256.as_str());
        Ok(copy::save(&self.services.database, &copy, previous).await?)
    }

    /// Registers the courses of a table. The table stays as it is when that fails.
    async fn sync_courses(
        &self,
        source: &'static RemoteTable,
        table: &Downloaded,
        fetched_at: i64,
        report: TableRefreshReport,
        options: RefreshOptions,
    ) -> TableRefreshReport {
        match self.sync_table_courses(source, table, fetched_at, options.is_preview).await {
            Ok((plan, awarded)) => TableRefreshReport {
                courses: Some(plan),
                awarded,
                ..report
            },
            Err(error) => {
                tracing::error!(table = source.id, ?error, "registering the courses of a difficulty table failed");
                TableRefreshReport {
                    reason: Some(Reason::CourseSyncFailed),
                    ..report
                }
            }
        }
    }

    /// Registers the courses that a table lists, and gives players the dans that they have earned with those that are new. Returns what
    /// has changed, and how many dans were given if there could be any.
    async fn sync_table_courses(
        &self,
        source: &'static RemoteTable,
        table: &Downloaded,
        fetched_at: i64,
        is_preview: bool,
    ) -> Result<(GroupPlan, Option<usize>)> {
        let database = &self.services.database;
        let list = TableSource {
            id: source.id,
            name: source.name,
            source_name: source.source_name,
            maker: source.maker,
            page_url: source.page_url,
            header_url: source.header_url,
            data_url: table.data_url.as_str(),
            header_sha256: &table.header_sha256,
            data_sha256: &table.data_sha256,
            fetched_at,
            keys: source.keys,
            position: source.group_position,
        };
        let titles = table.entries.iter().map(|entry| (entry.md5.as_str(), entry.title.as_str()));
        let courses = read_table(&list, table.header.course.as_ref(), titles);
        let plan = only(catalog::plan(database, &courses).await?)?;
        if is_preview || !plan.has_changes() {
            return Ok((plan, None));
        }
        let plan = only(catalog::store(database, &courses).await?)?;
        if plan.new_dan_hashes.is_empty() {
            return Ok((plan, None));
        }
        let totals = award_for_courses(database, &plan.new_dan_hashes, false).await?;
        Ok((plan, Some(totals.awarded + totals.awarded_assisted)))
    }
}

/// The courses of a table are one group.
fn only(mut plans: Vec<GroupPlan>) -> Result<GroupPlan> {
    plans
        .pop()
        .ok_or_else(|| RbmsError::internal("the courses of the table are in no group"))
}

/// Does something as soon as it is its turn. Nobody waits for a refresh and the next one is a day away, so this is more patient than what
/// answers a request.
async fn in_turn<T: Send + 'static>(work: impl FnOnce() -> T + Clone + Send + 'static) -> Result<T, Busy> {
    insist(|| heavy::run(Domain::Rbms, Lane::Shared, work.clone())).await
}

async fn insist<T, F: Future<Output = Result<T, Busy>>>(mut attempt: impl FnMut() -> F) -> Result<T, Busy> {
    for _ in 1..TURN_ATTEMPTS {
        if let Ok(result) = attempt().await {
            return Ok(result);
        }
    }
    attempt().await
}

/// The charts of a stored copy, or none if it cannot be read. The table is then judged like one that is new.
fn entries_of(stored: &StoredCopy) -> Option<Vec<TableEntry>> {
    let entries = read_entries(&copy::decompress(&stored.data_gz).ok()?).ok()?;
    refuse_duplicates(&entries).ok()?;
    Some(entries)
}

fn compare(known: &[TableEntry], new: &[TableEntry]) -> Difference {
    let levels = |entries: &[TableEntry]| -> HashMap<String, String> {
        let entries = entries.iter();
        entries.map(|entry| (entry.md5.clone(), entry.level.clone())).collect()
    };
    let (known_levels, new_levels) = (levels(known), levels(new));
    let is_releveled = |entry: &&TableEntry| known_levels.get(&entry.md5).is_some_and(|level| *level != entry.level);
    Difference {
        added: new.iter().filter(|entry| !known_levels.contains_key(&entry.md5)).count(),
        removed: known.iter().filter(|entry| !new_levels.contains_key(&entry.md5)).count(),
        releveled: new.iter().filter(is_releveled).count(),
    }
}

/// Keeps a table that lost its charts, by mistake or on purpose, from replacing the copy. An empty one never does.
fn judge(known: Option<usize>, count: usize, difference: Difference, allows_large_changes: bool) -> Result<(), Reason> {
    let Some(known) = known.filter(|_| count > 0) else {
        return if count >= MIN_FIRST_ENTRIES {
            Ok(())
        } else {
            Err(Reason::TooFewEntries)
        };
    };
    if allows_large_changes {
        return Ok(());
    }
    if count * 100 < known * MIN_KEPT_PERCENT {
        return Err(Reason::Shrank);
    }
    let changed = difference.added + difference.removed + difference.releveled;
    if changed * 100 > known * MAX_CHANGED_PERCENT {
        return Err(Reason::ChangedTooMuch);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
