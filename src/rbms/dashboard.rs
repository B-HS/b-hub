//! What players see about themselves on the pages.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use strum::{EnumCount, EnumIter, IntoEnumIterator};

use super::{
    Rbms,
    browse::{
        FIRST_CLEAR,
        activity::Activity,
        is_better_result,
        leaderboard::Place,
        play_days::{MONTH, PlayDay, Window, active_days, best_streak, current_streak, total_millis, total_plays},
        player::LampCount,
    },
    course::catalog::Catalog,
    error::{Code, Result},
    rival::Overtake,
    score::{play::Lamp, value::deserialize_text_integer},
    table::{Table, TableEntry, TableRecords},
};
use crate::time::Timestamp;

/// How far back days in a row are looked for, which is also the longest calendar.
const YEAR: usize = 371;
const DEFAULT_CALENDAR_DAYS: usize = 182;
const DEFAULT_RIVAL_RUNS: u32 = 10;
const DEFAULT_REPLAYS: u32 = 5;
const RECENT_COURSES: u32 = 5;
/// The steps that the points of a chart are divided into, of which the last one is only reached with all of them.
const GRADE_STEPS: i64 = 27;
const EX_PER_NOTE: i64 = 2;

#[derive(Debug, Deserialize, Validate)]
pub struct CalendarQuery {
    #[serde(default = "default_days", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = YEAR))]
    pub days: usize,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RivalsQuery {
    #[serde(default = "default_rival_runs", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 20))]
    pub limit: u32,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ReplaysQuery {
    #[serde(default = "default_replays", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 20))]
    pub limit: u32,
}

const fn default_days() -> usize {
    DEFAULT_CALENDAR_DAYS
}

const fn default_rival_runs() -> u32 {
    DEFAULT_RIVAL_RUNS
}

const fn default_replays() -> u32 {
    DEFAULT_REPLAYS
}

/// What the points of a result are called, from the lowest to the highest. Each has several of the steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumCount, EnumIter)]
#[serde(rename_all = "UPPERCASE")]
enum Grade {
    F,
    E,
    D,
    C,
    B,
    A,
    Aa,
    Aaa,
    Max,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    tiles: Tiles,
    grades: Vec<GradeCount>,
    rank: Place,
}

#[derive(Debug, Serialize)]
struct Tiles {
    total_plays: i64,
    played_charts: i64,
    cleared_charts: i64,
    hard_or_better: i64,
    full_combo_or_better: i64,
    play_ms_30d: i64,
    active_days_30d: usize,
    streak_days: usize,
    best_streak_days: usize,
    this_week_plays: i64,
    /// In milliseconds.
    last_played_at: Option<i64>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct GradeCount {
    grade: Grade,
    count: i64,
}

#[derive(Debug, Serialize)]
pub struct Calendar {
    days: Vec<PlayDay>,
    total_plays: i64,
    active_days: usize,
    streak_days: usize,
    best_streak_days: usize,
}

/// How far a player has come in a difficulty table.
#[derive(Debug, Serialize)]
pub struct TableProgress {
    table_id: String,
    name: String,
    symbol: String,
    total: usize,
    played: usize,
    lamps: Vec<LampCount>,
    levels: Vec<LevelProgress>,
}

#[derive(Debug, Serialize)]
struct LevelProgress {
    level: String,
    #[serde(flatten)]
    progress: Progress,
}

#[derive(Debug, Serialize)]
struct Progress {
    total: usize,
    played: usize,
    cleared: usize,
    hard_or_better: usize,
    /// The best ones come first. Those that nobody has are left out.
    lamps: Vec<LampCount>,
}

#[derive(Debug, Serialize)]
pub struct CourseProgress {
    groups: Vec<GroupProgress>,
    recent: Vec<RecentCourse>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct GroupProgress {
    id: String,
    group: String,
    total: usize,
    played: usize,
    cleared: usize,
}

#[derive(Debug, Serialize)]
struct RecentCourse {
    course_hash: String,
    name: String,
    clear: Lamp,
    ex_score: i32,
    played_at: i64,
}

#[derive(Debug, Serialize)]
pub struct RivalBoard {
    rivals: Vec<RivalName>,
    recent: Vec<Activity>,
    versus: Vec<Versus>,
    overtakes: Vec<Overtake>,
}

#[derive(Debug, Serialize)]
struct RivalName {
    login_id: String,
    name: String,
}

/// On how many charts that both have played a player has more points than a rival.
#[derive(Debug, Serialize)]
struct Versus {
    login_id: String,
    common: i64,
    wins: i64,
    losses: i64,
    draws: i64,
}

#[derive(Debug, Serialize)]
pub struct RecentReplays {
    replays: Vec<RecentReplay>,
}

#[derive(Debug, Serialize)]
struct RecentReplay {
    id: String,
    created_at: i64,
    chart: ReplayedChart,
    /// Missing, like the next one, when the replay belongs to no run.
    clear: Option<Lamp>,
    ex_score: Option<i32>,
}

#[derive(Debug, Serialize)]
struct ReplayedChart {
    md5: String,
    sha256: String,
    title: String,
    level: Option<i32>,
}

#[derive(FromRow)]
struct ResultCounts {
    played: i64,
    cleared: i64,
    hard_or_better: i64,
    full_combo_or_better: i64,
}

/// How many results have the same points on charts with as many notes.
#[derive(FromRow)]
struct SameResults {
    ex_score: i32,
    notes: i32,
    results: i64,
}

#[derive(FromRow)]
struct VersusRow {
    account_id: String,
    common: i64,
    wins: i64,
    losses: i64,
}

const COUNT_RESULTS: &str = concat!(
    "SELECT COUNT(*) AS played, COUNT(IF(best.clear >= ?, 1, NULL)) AS cleared, COUNT(IF(best.clear >= ?, 1, NULL)) AS hard_or_better,
            COUNT(IF(best.clear >= ?, 1, NULL)) AS full_combo_or_better
     FROM rbms_chart_best best WHERE best.account_id = ? AND ",
    is_better_result!("rbms_chart_best", "best", "chart_sha256")
);

const SELECT_POINTS: &str = concat!(
    "SELECT score.ex_score, score.notes, COUNT(*) AS results
     FROM rbms_chart_best best JOIN rbms_score score ON score.id = best.score_id
     WHERE best.account_id = ? AND score.notes > 0 AND ",
    is_better_result!("rbms_chart_best", "best", "chart_sha256"),
    " GROUP BY score.ex_score, score.notes"
);

const SELECT_COURSES: &str = concat!(
    "SELECT best.course_hash, best.clear FROM rbms_course_best best WHERE best.account_id = ? AND ",
    is_better_result!("rbms_course_best", "best", "course_hash")
);

const SELECT_VERSUS: &str = concat!(
    "SELECT best.account_id, COUNT(*) AS common, COUNT(IF(own.ex_score > best.ex_score, 1, NULL)) AS wins,
            COUNT(IF(own.ex_score < best.ex_score, 1, NULL)) AS losses
     FROM rbms_rival rival JOIN rbms_chart_best best ON best.account_id = rival.rival_account_id
     JOIN rbms_chart_best own ON own.account_id = rival.account_id AND own.chart_sha256 = best.chart_sha256
     WHERE rival.account_id = ? AND ",
    is_better_result!("rbms_chart_best", "best", "chart_sha256"),
    " AND ",
    is_better_result!("rbms_chart_best", "own", "chart_sha256"),
    " GROUP BY best.account_id"
);

impl Grade {
    fn of(ex_score: i32, notes: i32) -> Self {
        let step = i64::from(ex_score.max(0)) * GRADE_STEPS / (EX_PER_NOTE * i64::from(notes));
        match step {
            ..6 => Self::F,
            6..9 => Self::E,
            9..12 => Self::D,
            12..15 => Self::C,
            15..18 => Self::B,
            18..21 => Self::A,
            21..24 => Self::Aa,
            24..26 => Self::Aaa,
            26.. => Self::Max,
        }
    }
}

/// Counts the results of each grade, and lists all of them.
fn count_grades(results: &[SameResults]) -> Vec<GradeCount> {
    let mut counts = [0; Grade::COUNT];
    for same in results {
        counts[Grade::of(same.ex_score, same.notes) as usize] += same.results;
    }
    let grades = Grade::iter().zip(counts);
    grades.map(|(grade, count)| GradeCount { grade, count }).collect()
}

impl Progress {
    fn of(entries: &[&TableEntry], records: &TableRecords) -> Self {
        let mut lamps: BTreeMap<Reverse<(Lamp, i8)>, i64> = BTreeMap::new();
        let mut played = Vec::new();
        for entry in entries {
            let record = records.records.get(&entry.md5);
            let clear = record.and_then(|record| record.clear.parse().ok()).unwrap_or(Lamp::NoPlay);
            // No other lamp has a grade, whatever is stored.
            let grade = record
                .filter(|_| clear == Lamp::LightAssistEasy)
                .map_or(0, |record| record.assist_grade);
            *lamps.entry(Reverse((clear, grade))).or_default() += 1;
            if record.is_some() {
                played.push(clear);
            }
        }
        let count = |lamp| played.iter().filter(|clear| **clear >= lamp).count();
        Self {
            total: entries.len(),
            played: played.len(),
            cleared: count(FIRST_CLEAR),
            hard_or_better: count(Lamp::Hard),
            lamps: lamps
                .into_iter()
                .map(|(Reverse((clear, assist_grade)), count)| LampCount {
                    clear,
                    assist_grade,
                    count,
                })
                .collect(),
        }
    }
}

impl TableProgress {
    fn of(table: &Table, records: &TableRecords) -> Self {
        let mut by_level: HashMap<&str, Vec<&TableEntry>> = HashMap::new();
        for entry in &table.entries {
            by_level.entry(&entry.level).or_default().push(entry);
        }
        let levels = table.levels.iter().filter_map(|level| {
            Some(LevelProgress {
                level: level.clone(),
                progress: Progress::of(by_level.get(level.as_str())?, records),
            })
        });
        let whole = Progress::of(&table.entries.iter().collect::<Vec<_>>(), records);
        Self {
            table_id: table.id.clone(),
            name: table.name.clone(),
            symbol: table.symbol.clone(),
            total: whole.total,
            played: whole.played,
            lamps: whole.lamps,
            levels: levels.collect(),
        }
    }
}

/// Counts the courses that sources still list. Groups without any are left out.
fn count_courses(catalog: Catalog, lamps: &HashMap<String, i8>) -> Vec<GroupProgress> {
    let groups = catalog.groups.into_iter().map(|group| {
        let active: Vec<_> = group.courses.iter().filter(|course| course.active).collect();
        let played: Vec<_> = active.iter().filter_map(|course| lamps.get(&course.course_hash)).collect();
        GroupProgress {
            id: group.id,
            group: group.name,
            total: active.len(),
            played: played.len(),
            cleared: played.iter().filter(|clear| ***clear >= FIRST_CLEAR.id()).count(),
        }
    });
    groups.filter(|group| group.total > 0).collect()
}

impl Rbms {
    pub async fn overview(&self, account_id: &str, now: Timestamp) -> Result<Overview> {
        let database = &self.services.database;
        let window = Window::until(now, YEAR);
        let counts = async {
            let counts = sqlx::query_as::<_, ResultCounts>(COUNT_RESULTS)
                .bind(FIRST_CLEAR.id())
                .bind(Lamp::Hard.id())
                .bind(Lamp::FullCombo.id())
                .bind(account_id);
            Ok(counts.fetch_one(database).await?)
        };
        let points = async { Ok(sqlx::query_as(SELECT_POINTS).bind(account_id).fetch_all(database).await?) };
        let summary = async {
            let summary = sqlx::query!(
                "SELECT COUNT(*) AS plays, MAX(played_at) AS last_played_at FROM rbms_score WHERE account_id = ?",
                account_id
            );
            Ok(summary.fetch_one(database).await?)
        };
        let (counts, points, summary, runs, rank) =
            tokio::try_join!(counts, points, summary, self.runs_in(account_id, window), self.place_of(account_id))?;
        let days = window.summarize(&runs);
        let month = &days[days.len() - MONTH..];
        Ok(Overview {
            tiles: Tiles {
                total_plays: summary.plays,
                played_charts: counts.played,
                cleared_charts: counts.cleared,
                hard_or_better: counts.hard_or_better,
                full_combo_or_better: counts.full_combo_or_better,
                play_ms_30d: total_millis(month),
                active_days_30d: active_days(month),
                streak_days: current_streak(&days),
                best_streak_days: best_streak(&days),
                this_week_plays: total_plays(window.this_week(&days)),
                last_played_at: summary.last_played_at,
            },
            grades: count_grades(&points),
            rank,
        })
    }

    pub async fn calendar(&self, account_id: &str, now: Timestamp, days: usize) -> Result<Calendar> {
        let window = Window::until(now, days);
        let days = window.summarize(&self.runs_in(account_id, window).await?);
        Ok(Calendar {
            total_plays: total_plays(&days),
            active_days: active_days(&days),
            streak_days: current_streak(&days),
            best_streak_days: best_streak(&days),
            days,
        })
    }

    pub async fn table_progress(&self, account_id: &str, table_id: &str) -> Result<TableProgress> {
        let table = self.table(table_id).await?.ok_or(Code::IrTableNotFound)?;
        let records = self.table_records(&table, account_id).await?;
        Ok(TableProgress::of(&table, &records))
    }

    pub async fn course_progress(&self, account_id: &str) -> Result<CourseProgress> {
        let database = &self.services.database;
        let lamps = async {
            let lamps: Vec<(String, i8)> = sqlx::query_as(SELECT_COURSES).bind(account_id).fetch_all(database).await?;
            Ok(lamps.into_iter().collect())
        };
        let recent = async {
            let recent = sqlx::query!(
                r#"SELECT run.course_hash, course.name AS "name?", run.clear, run.ex_score, run.played_at
                   FROM rbms_course_score run LEFT JOIN rbms_course course ON course.course_hash = run.course_hash
                   WHERE run.account_id = ? ORDER BY run.played_at DESC, run.id DESC LIMIT ?"#,
                account_id,
                RECENT_COURSES
            );
            Ok(recent.fetch_all(database).await?)
        };
        let (catalog, lamps, recent) = tokio::try_join!(self.course_catalog(), lamps, recent)?;
        let recent = recent.into_iter().map(|run| RecentCourse {
            course_hash: run.course_hash,
            name: run.name.unwrap_or_default(),
            clear: Lamp::from_id(run.clear),
            ex_score: run.ex_score,
            played_at: run.played_at,
        });
        Ok(CourseProgress {
            groups: count_courses(catalog, &lamps),
            recent: recent.collect(),
        })
    }

    pub async fn rival_board(&self, account_id: &str, limit: u32, now: Timestamp) -> Result<RivalBoard> {
        let database = &self.services.database;
        let rivals = async {
            let rivals = sqlx::query!(
                "SELECT account.id, account.login_id, account.name FROM rbms_rival rival
                 JOIN rbms_account account ON account.id = rival.rival_account_id WHERE rival.account_id = ? ORDER BY account.login_id",
                account_id
            );
            Ok(rivals.fetch_all(database).await?)
        };
        let (rivals, overtakes) = tokio::try_join!(rivals, self.overtakes(account_id, now))?;
        if rivals.is_empty() {
            return Ok(RivalBoard {
                rivals: Vec::new(),
                recent: Vec::new(),
                versus: Vec::new(),
                overtakes,
            });
        }
        let versus = async {
            let versus: Vec<VersusRow> = sqlx::query_as(SELECT_VERSUS).bind(account_id).fetch_all(database).await?;
            Ok(versus)
        };
        let (recent, versus) = tokio::try_join!(self.rival_activity(account_id, limit), versus)?;
        let compared = rivals.iter().map(|rival| {
            let row = versus.iter().find(|row| row.account_id == rival.id);
            let (common, wins, losses) = row.map_or((0, 0, 0), |row| (row.common, row.wins, row.losses));
            Versus {
                login_id: rival.login_id.clone(),
                common,
                wins,
                losses,
                draws: common - wins - losses,
            }
        });
        Ok(RivalBoard {
            versus: compared.collect(),
            recent,
            overtakes,
            rivals: rivals
                .into_iter()
                .map(|rival| RivalName {
                    login_id: rival.login_id,
                    name: rival.name,
                })
                .collect(),
        })
    }

    pub async fn recent_replays(&self, account_id: &str, limit: u32) -> Result<RecentReplays> {
        let replays = sqlx::query!(
            r#"SELECT replay.id, replay.created_at AS "created_at: Timestamp", replay.chart_sha256, chart.md5 AS "md5?",
                      chart.title AS "title?", chart.level AS "level?", score.clear AS "clear?", score.ex_score AS "ex_score?"
               FROM rbms_replay replay LEFT JOIN rbms_chart chart ON chart.sha256 = replay.chart_sha256
               LEFT JOIN rbms_score score ON score.id = replay.score_id
               WHERE replay.account_id = ? ORDER BY replay.created_at DESC, replay.id DESC LIMIT ?"#,
            account_id,
            limit
        );
        let replays = replays.fetch_all(&self.services.database).await?.into_iter().map(|replay| {
            let md5 = replay.md5.unwrap_or_default();
            let (title, _) = self.fill_chart_text(&md5, replay.title.unwrap_or_default(), String::new());
            RecentReplay {
                id: replay.id,
                created_at: replay.created_at.millis(),
                chart: ReplayedChart {
                    md5,
                    sha256: replay.chart_sha256,
                    title,
                    level: replay.level,
                },
                clear: replay.clear.map(Lamp::from_id),
                ex_score: replay.ex_score,
            }
        });
        Ok(RecentReplays {
            replays: replays.collect(),
        })
    }
}

#[cfg(test)]
mod tests;
