//! How good players are, by their best results on the charts of the difficulty tables. Nothing of this is stored, so that a new score,
//! a new table and a new formula show at once.

mod formula;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use moka::{future::Cache, policy::EvictionPolicy};
use serde::Serialize;
use sqlx::{MySqlPool, QueryBuilder};

use super::{
    Rbms,
    error::{RbmsError, Result},
    number::serialize_plain,
    table::Table,
};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    time::Timestamp,
};
use formula::{Best, Candidate, Charts, Entry, Points, RATING_CHARTS, Rating, Step, candidates, index, pick, rate};

pub use formula::lamp_name;

/// How long the points of everybody are kept.
const LIFETIME: Duration = Duration::from_mins(1);
/// Has to grow with every change of the formula, so that the game reads its two folders again.
const FORMULA_VERSION: i64 = 1;

/// The points of a player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RankPoints {
    /// Also counts what was played with an automatic turntable.
    pub total: f64,
    pub normal: f64,
}

/// The points of everybody, which are kept for a minute and only calculated once at a time.
#[derive(Clone)]
pub struct Ratings {
    /// By the generation in which their calculation began, so that nobody gets points from before they were forgotten.
    everybody: Cache<u64, Arc<HashMap<String, RankPoints>>>,
    generation: Arc<AtomicU64>,
    /// What the charts of the current tables are worth.
    charts: Arc<Mutex<Option<IndexedTables>>>,
}

struct IndexedTables {
    tables: Vec<Arc<Table>>,
    charts: Arc<Charts>,
}

/// How a player is rated, down to the single charts.
#[derive(Debug, Serialize)]
pub struct PlayerRating {
    #[serde(serialize_with = "serialize_plain")]
    total: f64,
    /// Without what was played with an automatic turntable.
    #[serde(serialize_with = "serialize_plain")]
    normal_total: f64,
    #[serde(serialize_with = "serialize_plain")]
    average: f64,
    counted_charts: usize,
    rated_charts: usize,
    chart_limit: usize,
    entries: Vec<EntryView>,
    /// What would raise the total most.
    candidates: Vec<CandidateView>,
}

#[derive(Debug, Serialize)]
struct ChartView {
    md5: String,
    title: String,
    artist: String,
    level: String,
}

#[derive(Debug, Serialize)]
struct EntryView {
    #[serde(flatten)]
    chart: ChartView,
    best: BestView,
    points: Points,
}

#[derive(Debug, Serialize)]
struct CandidateView {
    #[serde(flatten)]
    chart: ChartView,
    best: Option<BestView>,
    step: Step,
    #[serde(serialize_with = "serialize_plain")]
    gain: f64,
}

#[derive(Debug, Serialize)]
struct BestView {
    clear: &'static str,
    assist_grade: i8,
    ex_score: i32,
    total_notes: i32,
    minbp: i32,
    scratch_auto: bool,
}

/// One of the two folders that only the game sees. Those of players have ids of another form.
#[derive(Debug, Serialize)]
pub struct RatingFolder {
    pub id: &'static str,
    pub name: String,
    pub description: &'static str,
    pub is_public: bool,
    pub position: usize,
    pub item_count: usize,
    /// In milliseconds. The game only reads the folder again when this has grown.
    pub updated_at: i64,
    pub items: Vec<RatingFolderItem>,
}

#[derive(Debug, Serialize)]
pub struct RatingFolderItem {
    pub md5: String,
    pub title: String,
    pub artist: String,
    pub note: String,
    pub sha256: &'static str,
}

/// Everything that is known about one player.
struct Rated {
    all: Rating,
    normal: Rating,
    candidates: Vec<Candidate>,
    updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct BestRow {
    account_id: String,
    md5: String,
    clear: i8,
    assist_grade: i8,
    /// Of the play with the best lamp.
    lamp_ex_score: i32,
    /// Of all plays that count.
    best_ex_score: Option<i32>,
    latest_at: Option<Timestamp>,
    notes: i32,
    minbp: i32,
    scratch_auto: bool,
    updated_at: Timestamp,
}

impl Default for Ratings {
    fn default() -> Self {
        Self {
            everybody: Cache::builder()
                .max_capacity(1)
                .eviction_policy(EvictionPolicy::lru())
                .time_to_live(LIFETIME)
                .build(),
            generation: Arc::default(),
            charts: Arc::default(),
        }
    }
}

impl Ratings {
    /// Returns the points that are kept, or those that this calculates for everybody who asks in the meantime.
    async fn everybody(&self, calculate: impl Future<Output = Result<HashMap<String, RankPoints>>>) -> Result<HashMap<String, RankPoints>> {
        let generation = self.generation.load(Ordering::SeqCst);
        let calculate = async { calculate.await.map(Arc::new) };
        let points = self.everybody.try_get_with(generation, calculate).await;
        points.map(|points| points.as_ref().clone()).map_err(shared)
    }

    fn forget(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.everybody.invalidate_all();
    }

    /// Finds out what the charts are worth, unless that is known of exactly these tables.
    fn charts(&self, tables: Vec<Arc<Table>>) -> Arc<Charts> {
        let mut known = self.charts.lock().unwrap_or_else(PoisonError::into_inner);
        let is_same = |known: &&IndexedTables| {
            let pairs = known.tables.iter().zip(&tables);
            known.tables.len() == tables.len() && pairs.into_iter().all(|(known, table)| Arc::ptr_eq(known, table))
        };
        if let Some(known) = known.as_ref().filter(is_same) {
            return known.charts.clone();
        }
        let charts = Arc::new(index(tables.iter().map(Arc::as_ref)));
        *known = Some(IndexedTables {
            tables,
            charts: charts.clone(),
        });
        charts
    }
}

impl Rbms {
    /// The points of accounts by their id. Those without a result are missing.
    pub async fn rank_points_of(&self, account_ids: &[&str]) -> Result<HashMap<String, RankPoints>> {
        if account_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (tables, bests) = tokio::try_join!(self.tables(), self.bests_of(Some(account_ids)))?;
        Ok(points_of_all(&self.ratings.charts(tables), bests))
    }

    /// The points of everybody who has a result, as they were in the last minute.
    #[allow(dead_code, reason = "bundle S10 uses this")]
    pub async fn rank_points(&self) -> Result<HashMap<String, RankPoints>> {
        let calculate = async {
            let (tables, bests) = tokio::try_join!(self.tables(), self.bests_of(None))?;
            let ratings = self.ratings.clone();
            let calculate = move || points_of_all(&ratings.charts(tables), bests);
            Ok(heavy::run(Domain::Rbms, Lane::Shared, calculate).await?)
        };
        self.ratings.everybody(calculate).await
    }

    /// Lets the next one who asks for the points of everybody get new ones, after a score has been stored for example.
    pub fn forget_rank_points(&self) {
        self.ratings.forget();
    }

    /// How an account is rated, for the page of the player.
    #[allow(dead_code, reason = "bundle S10 uses this")]
    pub async fn player_rating(&self, account_id: &str) -> Result<PlayerRating> {
        Ok(self.rate_account(account_id).await?.into())
    }

    /// The charts that count and those that would raise the points most, as folders for the game. A player without points has neither.
    /// These must not be kept: the game remembers what it reads together with the time that it saw in the list.
    #[allow(dead_code, reason = "bundle S8 uses this")]
    pub async fn rating_folders(&self, account_id: &str) -> Result<Vec<RatingFolder>> {
        Ok(self.rate_account(account_id).await?.into_folders())
    }

    async fn rate_account(&self, account_id: &str) -> Result<Rated> {
        let account_ids = [account_id];
        let (tables, bests) = tokio::try_join!(self.tables(), self.bests_of(Some(&account_ids)))?;
        let fetched_at = tables.iter().filter_map(|table| table.fetched_at()).max().unwrap_or_default();
        let bests: Vec<Best> = bests.into_iter().map(|(_, best)| best).collect();
        Ok(Rated::new(&self.ratings.charts(tables), &bests, fetched_at))
    }

    async fn bests_of(&self, account_ids: Option<&[&str]>) -> Result<Vec<(String, Best)>> {
        Ok(read_bests(&self.services.database, account_ids).await?)
    }
}

impl Rated {
    fn new(charts: &Charts, bests: &[Best], fetched_at: i64) -> Self {
        let picked = pick(charts, bests);
        let all = rate(charts, picked.iter().copied());
        let latest = bests.iter().map(|best| best.updated_at).max().unwrap_or_default();
        Self {
            normal: rate(charts, bests.iter().filter(|best| !best.scratch_auto)),
            candidates: candidates(charts, &picked, &all),
            all,
            updated_at: fetched_at.max(latest).max(0) + FORMULA_VERSION,
        }
    }

    fn into_folders(self) -> Vec<RatingFolder> {
        if self.all.entries.is_empty() {
            return Vec::new();
        }
        let item = |chart: ChartView, note: String| RatingFolderItem {
            md5: chart.md5,
            title: chart.title,
            artist: chart.artist,
            note,
            sha256: "",
        };
        let counted = self.all.entries.iter();
        let counted: Vec<_> = counted
            .map(|entry| item(ChartView::from(entry), format!("{:.2}", entry.points.total)))
            .collect();
        let raising = self.candidates.iter();
        let raising: Vec<_> = raising
            .map(|candidate| item(ChartView::from(candidate), format!("+{:.2}", candidate.gain)))
            .collect();
        let folders = [
            ("rating_counted", format!("RATING {:.2}", self.all.total), counted),
            ("rating_candidates", "RATING UP".to_owned(), raising),
        ];
        let folders = folders.into_iter().enumerate();
        let folders = folders.map(|(position, (id, name, items))| RatingFolder {
            id,
            name,
            description: "",
            is_public: false,
            position,
            item_count: items.len(),
            updated_at: self.updated_at,
            items,
        });
        folders.collect()
    }
}

impl From<Rated> for PlayerRating {
    fn from(rated: Rated) -> Self {
        let entries = rated.all.entries.iter().map(|entry| EntryView {
            chart: entry.into(),
            best: (&entry.best).into(),
            points: entry.points,
        });
        let candidates = rated.candidates.iter().map(|candidate| CandidateView {
            chart: candidate.into(),
            best: candidate.best.as_ref().map(BestView::from),
            step: candidate.step,
            gain: candidate.gain,
        });
        Self {
            total: rated.all.total,
            normal_total: rated.normal.total,
            average: rated.all.average,
            counted_charts: rated.all.entries.len(),
            rated_charts: rated.all.rated_charts,
            chart_limit: RATING_CHARTS,
            entries: entries.collect(),
            candidates: candidates.collect(),
        }
    }
}

impl From<&Entry> for ChartView {
    fn from(entry: &Entry) -> Self {
        Self::new(&entry.md5, &entry.chart)
    }
}

impl From<&Candidate> for ChartView {
    fn from(candidate: &Candidate) -> Self {
        Self::new(&candidate.md5, &candidate.chart)
    }
}

impl ChartView {
    fn new(md5: &str, chart: &formula::Chart) -> Self {
        Self {
            md5: md5.to_owned(),
            title: chart.title.clone(),
            artist: chart.artist.clone(),
            level: chart.label.clone(),
        }
    }
}

impl From<&Best> for BestView {
    fn from(best: &Best) -> Self {
        Self {
            clear: lamp_name(best.clear),
            assist_grade: best.assist_grade,
            ex_score: best.ex_score,
            total_notes: best.total_notes,
            minbp: best.minbp,
            scratch_auto: best.scratch_auto,
        }
    }
}

fn points_of_all(charts: &Charts, bests: Vec<(String, Best)>) -> HashMap<String, RankPoints> {
    let mut by_account: HashMap<String, Vec<Best>> = HashMap::new();
    for (account_id, best) in bests {
        by_account.entry(account_id).or_default().push(best);
    }
    let points = by_account.into_iter().map(|(account_id, bests)| {
        let points = RankPoints {
            total: rate(charts, pick(charts, &bests)).total,
            normal: rate(charts, bests.iter().filter(|best| !best.scratch_auto)).total,
        };
        (account_id, points)
    });
    points.collect()
}

/// Reads the best results of accounts, or of everybody. The best lamp and the most points of a chart need not be from the same play,
/// because a better lamp often comes with fewer points.
async fn read_bests(database: &MySqlPool, account_ids: Option<&[&str]>) -> sqlx::Result<Vec<(String, Best)>> {
    let mut select = QueryBuilder::new(
        "SELECT best.account_id, chart.md5, best.clear, best.assist_grade, best.ex_score AS lamp_ex_score,
                plays.best_ex_score, plays.latest_at, score.notes, best.minbp, best.scratch_auto, best.updated_at
         FROM rbms_chart_best best
         JOIN rbms_chart chart ON chart.sha256 = best.chart_sha256
         JOIN rbms_score score ON score.id = best.score_id
         LEFT JOIN (
             SELECT account_id, chart_sha256, scratch_auto, MAX(ex_score) AS best_ex_score, MAX(created_at) AS latest_at
             FROM rbms_score
             WHERE ranked = TRUE AND account_id ",
    );
    let push_accounts = |select: &mut QueryBuilder<_>| {
        if let Some(account_ids) = account_ids {
            select.push("IN (");
            let mut ids = select.separated(", ");
            for id in account_ids {
                ids.push_bind((*id).to_owned());
            }
            ids.push_unseparated(")");
        } else {
            select.push("IS NOT NULL");
        }
    };
    push_accounts(&mut select);
    select.push(
        " GROUP BY account_id, chart_sha256, scratch_auto
         ) plays ON plays.account_id = best.account_id AND plays.chart_sha256 = best.chart_sha256 AND plays.scratch_auto = best.scratch_auto
         WHERE chart.md5 IS NOT NULL AND best.account_id ",
    );
    push_accounts(&mut select);
    let rows: Vec<BestRow> = select.build_query_as().fetch_all(database).await?;
    let bests = rows.into_iter().map(|row| {
        let latest = row.latest_at.map_or(0, Timestamp::millis);
        let best = Best {
            md5: row.md5,
            clear: row.clear,
            assist_grade: row.assist_grade,
            ex_score: row.lamp_ex_score.max(row.best_ex_score.unwrap_or_default()),
            total_notes: row.notes,
            minbp: row.minbp,
            scratch_auto: row.scratch_auto,
            updated_at: row.updated_at.millis().max(latest),
        };
        (row.account_id, best)
    });
    Ok(bests.collect())
}

/// Everybody who waited for the same points gets the same failure.
fn shared(error: Arc<RbmsError>) -> RbmsError {
    Arc::try_unwrap(error).unwrap_or_else(|error| RbmsError::from(error.code()).with_cause("the points of everybody are missing"))
}

#[cfg(test)]
mod tests;
