//! What a player did in a week, which begins on Monday in UTC, compared with everything before and with the week before.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use chrono::{Datelike, NaiveDate, TimeDelta, Weekday};
use garde::Validate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;

use super::{
    ANALYSIS_VERSION, DAY_MS, MAX_OUTPUT_TOKENS, MAX_SUMMARY_LENGTH, Notice, PERCENT, PERCENT_DECIMALS, compare_numbers, compare_texts,
    float, present, require, round_to,
};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    javascript::text::trim,
    rbms::{
        Rbms,
        ai::{
            ASSIST_GRADE_RULE, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject,
            cut_text, digest_keys, fits_line, not_enough_data,
        },
        analysis::{
            constants::RATIO_DECIMALS,
            record::Record,
            weakness_key::{WeaknessKey, WeaknessKind},
            weakness_profile::{Measurement, ProfileItem, ProfilePlay, ProfileWindow, Unit, measure_profile_keys},
        },
        browse::FIRST_CLEAR,
        error::{RbmsError, Result},
        rating::lamp_name,
        score::play::assist_grade,
        table::Table,
        trace::AnalyzedPlays,
    },
    time::Timestamp,
};

const WEEK_DAYS: i64 = 7;
const WEEK_MS: i64 = WEEK_DAYS * DAY_MS;
const MAX_HIGHLIGHTS: usize = 6;
const MAX_TITLE_LENGTH: usize = 80;
const MAX_BODY_LENGTH: usize = 400;
/// The lists of charts and levels end here.
const MAX_LISTED: usize = 10;
/// How many weaknesses are measured in the week.
const MAX_FOCUS: usize = 3;
/// Only the latest plays are measured.
const MAX_PLAYS: u32 = 300;
/// The rules of the game since which the timing means what it does now.
const REFERENCE_RULES: f64 = 4.0;
const MICROS_PER_MILLI: f64 = 1000.0;
const MILLIS_DECIMALS: i32 = 1;

static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{4}-[0-9]{2}-[0-9]{2}$").expect("the expression is valid"));

#[derive(Debug, Deserialize, Validate)]
pub struct WeekQuery {
    /// The Monday that the week begins on. Without it, this is the current week.
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(custom(check_date)))]
    pub week: Option<String>,
}

/// The result of a player on a chart.
#[derive(Clone, Debug, FromRow)]
#[cfg_attr(test, derive(Deserialize), serde(rename_all = "camelCase"))]
pub(super) struct PlayRow {
    chart_sha256: String,
    /// Whether the chart is one of the training charts of the player.
    is_training: bool,
    chart_md5: Option<String>,
    title: String,
    clear: i8,
    gauge: i8,
    ex_score: i32,
    max_ex_score: i64,
    played_at: i64,
    fast: i32,
    slow: i32,
    judged_notes: i64,
    scratch_auto: bool,
    auto_offset: bool,
    mean_offset_us: Option<f64>,
    rule_version: Option<f64>,
}

/// The most points that a player had with a lamp and a gauge before.
#[derive(Clone, Debug, FromRow)]
#[cfg_attr(test, derive(Deserialize), serde(rename_all = "camelCase"))]
pub(super) struct PriorRow {
    chart_sha256: String,
    scratch_auto: bool,
    clear: i8,
    gauge: i8,
    ex_score: i32,
}

/// The best of some results. Those with and without an automatic turntable are never mixed.
#[derive(Clone, Copy)]
struct Best<'a> {
    chart_sha256: &'a str,
    is_scratch_auto: bool,
    /// The lamp and its grade.
    lamp: (i8, i8),
    ex_score: i32,
}

#[derive(Clone, Debug, Serialize)]
struct ChartChange {
    key: String,
    title: String,
    level: Option<String>,
    from_lamp: &'static str,
    from_assist_grade: i8,
    to_lamp: &'static str,
    to_assist_grade: i8,
    from_ex_rate: Option<f64>,
    to_ex_rate: Option<f64>,
    scratch_auto: bool,
}

/// A chart of the week compared with everything before.
struct Compared {
    change: ChartChange,
    is_first: bool,
    is_lamp_up: bool,
    is_new_clear: bool,
    is_ex_up: bool,
    /// The lamp and its grade at the end of the week.
    lamp: (i8, i8),
}

#[derive(Clone, Debug, Serialize)]
struct Totals {
    plays: usize,
    charts: usize,
    active_days: usize,
    first_plays: usize,
    lamp_ups: usize,
    new_clears: usize,
    ex_ups: usize,
    fast: i64,
    slow: i64,
    fast_share: Option<f64>,
    mean_offset_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
struct LevelPlays {
    key: String,
    level: String,
    plays: u32,
    lamp_ups: u32,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Summary {
    totals: Totals,
    lamp_changes: Vec<ChartChange>,
    ex_changes: Vec<ChartChange>,
    levels: Vec<LevelPlays>,
}

/// How much a player has played the training charts, and how many were made.
#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Training {
    created: i64,
    plays: usize,
    charts: usize,
}

/// A weakness of the profile, measured in the plays of this week and of the one before.
#[derive(Clone, Debug, Serialize)]
pub(super) struct Focus {
    key: WeaknessKey,
    kind: WeaknessKind,
    unit: Unit,
    profile_value: Option<f64>,
    value: Option<f64>,
    previous: Option<f64>,
    plays: usize,
    previous_plays: usize,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Week {
    start: String,
    end: String,
    in_progress: bool,
}

/// Everything about a week that nobody has to be asked for.
pub(super) struct Built {
    pub week: Week,
    pub current: Summary,
    pub previous: Summary,
    pub training: Training,
    pub focus: Vec<Focus>,
}

#[derive(Debug, Serialize)]
pub struct WeekView {
    week: Week,
    totals: Totals,
    previous: Totals,
    lamp_changes: Vec<ChartChange>,
    ex_changes: Vec<ChartChange>,
    levels: Vec<LevelPlays>,
    training: Training,
    focus: Vec<Focus>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Review>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Review {
    headline: String,
    highlights: Vec<Highlight>,
    next_week: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Highlight {
    key: String,
    title: String,
    body: String,
    tone: String,
}

impl Output for Review {
    const SHAPE: Shape = Shape::Object(&[
        ("headline", Shape::Text),
        (
            "highlights",
            Shape::List(&Shape::Object(&[
                ("key", Shape::Text),
                ("title", Shape::Text),
                ("body", Shape::Text),
                ("tone", Shape::Choice(&["strength", "weakness", "neutral"])),
            ])),
        ),
        ("next_week", Shape::Text),
    ]);
}

fn check_date(date: &str, (): &()) -> garde::Result {
    require(DATE.is_match(date))
}

pub(super) fn feature(language: Language) -> Feature {
    let language = language.name();
    let system = [
        "You write a short weekly progress summary for a rhythm game (BMS) player from the numbers of one UTC week (Monday to Sunday).",
        DIGEST_IS_DATA_RULE,
        "`metrics` holds this week (`week.*`) and the week before (`prev.*`); `lamp_changes` and `ex_changes` list charts whose best went up this week; `levels` groups this week by difficulty table level.",
        "If `week.in_progress` is true the week has not ended; say so instead of judging the whole week.",
        "In `lamp_changes` and `ex_changes`, `from_assist_grade` and `to_assist_grade` are the `assist_grade` of `from_lamp` and `to_lamp`.",
        "`training` counts the training charts made this week and the plays of training charts this week (those plays are in `metrics` too). `focus` measures the top weaknesses of the player's profile (`profile_value`, last 90 days) on this week's traced plays only (`value`) and on last week's (`previous`); a value is null when that week's plays are too few to measure it.",
        ASSIST_GRADE_RULE,
        &format!(
            "Write at most {MAX_HIGHLIGHTS} `highlights`, each with the `key` of the digest item it rests on, a short {language} `title`, one or two {language} sentences `body` and a `tone`."
        ),
        DIGEST_KEY_RULE,
        &format!("`headline` is one {language} sentence; `next_week` one or two {language} sentences of what to try next week."),
    ];
    Feature {
        name: "weekly_summary",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: system.join("\n"),
        schema_name: "weekly_summary",
        max_output_tokens: MAX_OUTPUT_TOKENS,
        effort: Some(Effort::Low),
    }
}

/// The Monday that a week begins on, unless the date is none or has not come yet.
pub(super) fn find_week(date: Option<&str>, now: Timestamp) -> Option<NaiveDate> {
    let today = now.utc().date_naive();
    let current = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
    let Some(date) = date else {
        return Some(current);
    };
    let monday = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    (monday.weekday() == Weekday::Mon && monday <= current).then_some(monday)
}

pub(super) fn start_of(date: NaiveDate) -> i64 {
    date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis()
}

fn ex_rate_of(ex_score: i32, max_ex_score: i64) -> Option<f64> {
    (max_ex_score > 0).then(|| round_to(f64::from(ex_score) / float(max_ex_score) * PERCENT, PERCENT_DECIMALS))
}

/// Finds the best of every chart, in the order in which they come, with the place of each.
fn bests<'a>(results: impl Iterator<Item = Best<'a>>) -> (Vec<Best<'a>>, HashMap<(&'a str, bool), usize>) {
    let mut bests: Vec<Best<'a>> = Vec::new();
    let mut places = HashMap::new();
    for result in results {
        let place = *places.entry((result.chart_sha256, result.is_scratch_auto)).or_insert(bests.len());
        match bests.get_mut(place) {
            Some(best) => {
                best.lamp = best.lamp.max(result.lamp);
                best.ex_score = best.ex_score.max(result.ex_score);
            }
            // Nobody has less than nothing.
            None => bests.push(Best {
                ex_score: result.ex_score.max(0),
                ..result
            }),
        }
    }
    (bests, places)
}

/// Compares every chart of a week with what the player had reached on it before.
fn compare(rows: &[PlayRow], priors: &[PriorRow], levels: &HashMap<String, String>) -> Vec<Compared> {
    let (before, places) = bests(priors.iter().map(|prior| Best {
        chart_sha256: &prior.chart_sha256,
        is_scratch_auto: prior.scratch_auto,
        lamp: (prior.clear, assist_grade(prior.clear, prior.gauge)),
        ex_score: prior.ex_score,
    }));
    let (reached, reached_places) = bests(rows.iter().map(|row| Best {
        chart_sha256: &row.chart_sha256,
        is_scratch_auto: row.scratch_auto,
        lamp: (row.clear, assist_grade(row.clear, row.gauge)),
        ex_score: row.ex_score,
    }));
    // The first play of a chart tells what it is called.
    let mut first_rows: Vec<Option<&PlayRow>> = vec![None; reached.len()];
    for row in rows {
        let place = reached_places[&(row.chart_sha256.as_str(), row.scratch_auto)];
        first_rows[place].get_or_insert(row);
    }
    let compared = first_rows.into_iter().flatten().zip(reached).map(|(row, best)| {
        let before = places
            .get(&(best.chart_sha256, best.is_scratch_auto))
            .and_then(|place| before.get(*place));
        let from = before.map_or((0, 0), |before| before.lamp);
        let md5 = row.chart_md5.as_deref();
        let is_lamp_up = best.lamp.0 >= FIRST_CLEAR.id() && best.lamp > from;
        Compared {
            change: ChartChange {
                key: format!("chart.{}", md5.unwrap_or(&row.chart_sha256)),
                title: row.title.clone(),
                level: md5.and_then(|md5| levels.get(md5)).cloned(),
                from_lamp: lamp_name(from.0),
                from_assist_grade: from.1,
                to_lamp: lamp_name(best.lamp.0),
                to_assist_grade: best.lamp.1,
                from_ex_rate: before.and_then(|before| ex_rate_of(before.ex_score, row.max_ex_score)),
                to_ex_rate: ex_rate_of(best.ex_score, row.max_ex_score),
                scratch_auto: row.scratch_auto,
            },
            is_first: before.is_none(),
            is_lamp_up,
            is_new_clear: is_lamp_up && from.0 < FIRST_CLEAR.id(),
            is_ex_up: before.is_some_and(|before| best.ex_score > before.ex_score),
            lamp: best.lamp,
        }
    });
    compared.collect()
}

/// How early or late a player hits on average, from the plays whose timing can be compared.
fn mean_offset_ms(rows: &[PlayRow]) -> Option<f64> {
    let timed = rows.iter().filter_map(|row| {
        let is_comparable = !row.auto_offset && row.rule_version.unwrap_or_default() >= REFERENCE_RULES;
        row.mean_offset_us
            .filter(|_| is_comparable)
            .map(|offset| (offset, row.judged_notes))
    });
    let (sum, notes) = timed.fold((0.0, 0), |(sum, notes), (offset, judged)| {
        (sum + offset * float(judged), notes + judged)
    });
    (notes > 0).then(|| round_to(sum / float(notes) / MICROS_PER_MILLI, MILLIS_DECIMALS))
}

/// Counts the plays of each level and the lamps that went up there.
fn plays_by_level(rows: &[PlayRow], compared: &[Compared], levels: &HashMap<String, String>) -> Vec<LevelPlays> {
    let mut plays: Vec<LevelPlays> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for level in rows.iter().filter_map(|row| levels.get(row.chart_md5.as_deref()?)) {
        let place = *places.entry(level).or_insert(plays.len());
        if place == plays.len() {
            plays.push(LevelPlays {
                key: format!("level.{level}"),
                level: level.clone(),
                plays: 0,
                lamp_ups: 0,
            });
        }
        plays[place].plays += 1;
    }
    for level in compared
        .iter()
        .filter(|chart| chart.is_lamp_up)
        .filter_map(|chart| chart.change.level.as_ref())
    {
        if let Some(place) = places.get(level.as_str()) {
            plays[*place].lamp_ups += 1;
        }
    }
    plays.sort_by(|left, right| right.plays.cmp(&left.plays).then_with(|| compare_texts(&left.level, &right.level)));
    plays.truncate(MAX_LISTED);
    plays
}

/// Sums up a week, with the names of the levels of charts by their MD5.
pub(super) fn summarize(rows: &[PlayRow], priors: &[PriorRow], levels: &HashMap<String, String>) -> Summary {
    let compared = compare(rows, priors, levels);
    let count = |is_counted: fn(&Compared) -> bool| compared.iter().filter(|chart| is_counted(chart)).count();
    let (fast, slow) = rows
        .iter()
        .fold((0, 0), |(fast, slow), row| (fast + i64::from(row.fast), slow + i64::from(row.slow)));
    let totals = Totals {
        plays: rows.len(),
        charts: rows.iter().map(|row| &row.chart_sha256).collect::<HashSet<_>>().len(),
        active_days: rows
            .iter()
            .map(|row| row.played_at.div_euclid(DAY_MS))
            .collect::<HashSet<_>>()
            .len(),
        first_plays: count(|chart| chart.is_first),
        lamp_ups: count(|chart| chart.is_lamp_up),
        new_clears: count(|chart| chart.is_new_clear),
        ex_ups: count(|chart| chart.is_ex_up),
        fast,
        slow,
        fast_share: (fast + slow > 0).then(|| round_to(float(fast) / float(fast + slow), RATIO_DECIMALS)),
        mean_offset_ms: mean_offset_ms(rows),
    };
    let levels = plays_by_level(rows, &compared, levels);

    let gain = |chart: &Compared| chart.change.to_ex_rate.unwrap_or_default() - chart.change.from_ex_rate.unwrap_or_default();
    Summary {
        totals,
        lamp_changes: list_charts(&compared, |chart| chart.is_lamp_up, |left, right| right.lamp.cmp(&left.lamp)),
        ex_changes: list_charts(
            &compared,
            |chart| chart.is_ex_up,
            |left, right| compare_numbers(gain(right), gain(left)),
        ),
        levels,
    }
}

/// Lists some of the charts in an order, and those that are equal in it by their titles.
fn list_charts(
    compared: &[Compared],
    is_listed: impl Fn(&Compared) -> bool,
    compare: impl Fn(&Compared, &Compared) -> Ordering,
) -> Vec<ChartChange> {
    let mut charts: Vec<_> = compared.iter().filter(|chart| is_listed(chart)).collect();
    charts.sort_by(|left, right| compare(left, right).then_with(|| compare_texts(&left.change.title, &right.change.title)));
    charts.into_iter().take(MAX_LISTED).map(|chart| chart.change.clone()).collect()
}

impl Training {
    pub fn of(rows: &[PlayRow], created: i64) -> Self {
        let training = || rows.iter().filter(|row| row.is_training);
        Self {
            created,
            plays: training().count(),
            charts: training().map(|row| &row.chart_sha256).collect::<HashSet<_>>().len(),
        }
    }
}

impl Week {
    pub fn of(monday: NaiveDate, now: Timestamp) -> Self {
        Self {
            start: monday.to_string(),
            end: (monday + TimeDelta::days(WEEK_DAYS - 1)).to_string(),
            in_progress: now.millis() < start_of(monday) + WEEK_MS,
        }
    }
}

/// The measurements of some keys in the plays of a week, and how many plays there are.
type Measured = (usize, Record<String, Option<Measurement>>);

/// Measures some keys in the week that begins then and in the one before.
fn measure_weeks(plays: Vec<ProfilePlay>, start: i64, stale: i64, keys: &[&str]) -> [Measured; 2] {
    let mut weeks = [Vec::new(), Vec::new()];
    for play in plays {
        let week = match play.played_at - start {
            0..WEEK_MS => 0,
            time if (-WEEK_MS..0).contains(&time) => 1,
            _ => continue,
        };
        weeks[week].push(play);
    }
    let mut from = start + WEEK_MS;
    weeks.map(|plays| {
        from -= WEEK_MS;
        let window = ProfileWindow {
            from_ms: from,
            to_ms: from + WEEK_MS,
            recent_from_ms: from,
            days: WEEK_DAYS,
            stale,
        };
        (plays.len(), measure_profile_keys(&plays, &window, keys))
    })
}

pub(super) fn measure_focus(weaknesses: &[ProfileItem], plays: Vec<ProfilePlay>, start: i64, stale: i64) -> Vec<Focus> {
    let keys: Vec<String> = weaknesses.iter().map(|item| item.key.to_string()).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let [(plays, week), (previous_plays, before)] = measure_weeks(plays, start, stale, &keys);
    let focus = weaknesses.iter().zip(keys).map(|(item, key)| {
        let value_in = |measured: &Record<String, Option<Measurement>>| Some(measured.get(key)?.as_ref()?.value);
        Focus {
            key: item.key,
            kind: item.kind,
            unit: item.unit,
            profile_value: item.value,
            value: value_in(&week),
            previous: value_in(&before),
            plays,
            previous_plays,
        }
    });
    focus.collect()
}

impl Built {
    pub fn digest(&self) -> Value {
        let metrics_of = |prefix: &str, summary: &Summary| -> Vec<Value> {
            let Value::Object(totals) = json!(summary.totals) else {
                return Vec::new();
            };
            let metrics = totals.into_iter();
            metrics
                .map(|(name, value)| json!({ "key": format!("{prefix}.{name}"), "value": value }))
                .collect()
        };
        let metrics = [metrics_of("week", &self.current), metrics_of("prev", &self.previous)].concat();
        let Week { start, end, in_progress } = &self.week;
        let Training { created, plays, charts } = self.training;
        json!({
            "week": { "key": "week", "start": start, "end": end, "in_progress": in_progress },
            "metrics": metrics,
            "lamp_changes": self.current.lamp_changes,
            "ex_changes": self.current.ex_changes,
            "levels": self.current.levels,
            "training": { "key": "training", "created": created, "plays": plays, "charts": charts },
            "focus": self.focus,
        })
    }

    pub fn notice(&self) -> Option<Notice> {
        (self.current.totals.plays == 0).then(|| Notice::of("week_plays"))
    }

    pub fn into_view(self, ai: Option<Interpretation<Review>>) -> WeekView {
        WeekView {
            notice: self.notice(),
            week: self.week,
            totals: self.current.totals,
            previous: self.previous.totals,
            lamp_changes: self.current.lamp_changes,
            ex_changes: self.current.ex_changes,
            levels: self.current.levels,
            training: self.training,
            focus: self.focus,
            ai,
        }
    }
}

/// Keeps the highlights that rest on something in the digest.
pub(super) fn refine(output: Review, digest: &Value) -> Option<Review> {
    let keys = digest_keys(digest);
    let highlights = output.highlights.into_iter().filter(|highlight| {
        keys.contains(&highlight.key) && fits_line(&highlight.title, MAX_TITLE_LENGTH) && fits_line(&highlight.body, MAX_BODY_LENGTH)
    });
    let highlights = highlights.take(MAX_HIGHLIGHTS).map(|highlight| Highlight {
        title: trim(&highlight.title).to_owned(),
        body: trim(&highlight.body).to_owned(),
        ..highlight
    });
    let highlights: Vec<_> = highlights.collect();
    (!highlights.is_empty()).then(|| Review {
        headline: cut_text(&output.headline, MAX_SUMMARY_LENGTH),
        highlights,
        next_week: cut_text(&output.next_week, MAX_SUMMARY_LENGTH),
    })
}

pub(super) fn subject_key(monday: NaiveDate) -> String {
    format!("week:{monday}")
}

/// The symbol and the level of every chart, from where it is listed first.
fn level_names(table: &Table) -> HashMap<String, String> {
    let entries = table.entries.iter().rev();
    entries
        .map(|entry| (entry.md5.clone(), format!("{}{}", table.symbol, entry.level)))
        .collect()
}

impl Rbms {
    /// The plays of a player in a week, without those that the game played. The timing is only there if whatever is stored of it is a number.
    async fn plays_of_week(&self, account_id: &str, from: i64) -> Result<Vec<PlayRow>> {
        let rows = sqlx::query_as!(
            PlayRow,
            r#"SELECT chart_sha256, is_training AS "is_training!: bool", chart_md5 AS "chart_md5?", title AS "title!", clear, gauge, ex_score,
                      max_ex_score AS "max_ex_score!: i64", played_at, fast, slow, judged_notes AS "judged_notes!: i64",
                      scratch_auto AS "scratch_auto: bool", auto_offset AS "auto_offset: bool",
                      CASE WHEN has_timing THEN CAST(mean_offset_us AS DOUBLE) END AS "mean_offset_us: f64",
                      CASE WHEN has_timing THEN CAST(rule_version AS DOUBLE) END AS "rule_version: f64"
               FROM (
                   SELECT timed.*,
                          COALESCE(JSON_TYPE(mean_offset_us), 'INTEGER') IN ('INTEGER', 'UNSIGNED INTEGER', 'DOUBLE', 'DECIMAL')
                              AND COALESCE(JSON_TYPE(rule_version), 'INTEGER') IN ('INTEGER', 'UNSIGNED INTEGER', 'DOUBLE', 'DECIMAL') AS has_timing
                   FROM (
                       SELECT score.id, score.chart_sha256, COALESCE(score.chart_md5, chart.md5) AS chart_md5, COALESCE(chart.title, '') AS title,
                              score.clear, score.gauge, score.ex_score, score.played_at, score.fast, score.slow, score.scratch_auto,
                              score.auto_offset,
                              CAST(IF(score.max_ex_score > 0, score.max_ex_score, score.notes * 2) AS SIGNED) AS max_ex_score,
                              CAST(score.pgreat + score.great + score.good + score.bad AS SIGNED) AS judged_notes,
                              EXISTS (SELECT 1 FROM rbms_training_chart training
                                      WHERE training.account_id = score.account_id AND training.sha256 = score.chart_sha256) AS is_training,
                              JSON_EXTRACT(score.extra, '$.mean_offset_us') AS mean_offset_us,
                              JSON_EXTRACT(score.extra, '$.rule_version') AS rule_version
                       FROM rbms_score score LEFT JOIN rbms_chart chart ON chart.sha256 = score.chart_sha256
                       WHERE score.account_id = ? AND score.played_at >= ? AND score.played_at < ? AND score.autoplay = FALSE
                   ) timed
               ) play
               ORDER BY played_at, id"#,
            account_id,
            from,
            from + WEEK_MS
        );
        Ok(rows.fetch_all(&self.services.database).await?)
    }

    /// What the player had reached before a week on the charts that they played in it.
    async fn results_before_week(&self, account_id: &str, from: i64) -> Result<Vec<PriorRow>> {
        let rows = sqlx::query_as!(
            PriorRow,
            r#"SELECT chart_sha256, scratch_auto AS "scratch_auto: bool", clear, gauge, MAX(ex_score) AS "ex_score!"
               FROM rbms_score
               WHERE account_id = ? AND played_at < ? AND autoplay = FALSE AND chart_sha256 IN (
                   SELECT chart_sha256 FROM rbms_score WHERE account_id = ? AND played_at >= ? AND played_at < ? AND autoplay = FALSE
               )
               GROUP BY chart_sha256, scratch_auto, clear, gauge"#,
            account_id,
            from,
            account_id,
            from,
            from + WEEK_MS
        );
        Ok(rows.fetch_all(&self.services.database).await?)
    }

    /// Sums up the week that begins then and the one before.
    async fn summarize_weeks(&self, account_id: &str, start: i64, created: i64) -> Result<(Summary, Summary, Training)> {
        // Whoever plays all day has thousands of rows, so only a few of these lists are read at once.
        let place = self.room.plays(account_id).await?;
        let table = self.bundled_table()?;
        let plays = self.plays_of_week(account_id, start).await?;
        let priors = self.results_before_week(account_id, start).await?;
        let earlier_plays = self.plays_of_week(account_id, start - WEEK_MS).await?;
        let earlier_priors = self.results_before_week(account_id, start - WEEK_MS).await?;
        let work = move || {
            let _place = place;
            let levels = level_names(&table);
            let current = summarize(&plays, &priors, &levels);
            let previous = summarize(&earlier_plays, &earlier_priors, &levels);
            (current, previous, Training::of(&plays, created))
        };
        Ok(heavy::run(Domain::Rbms, Lane::Shared, work).await?)
    }

    async fn training_charts_made(&self, account_id: &str, from: i64) -> Result<i64> {
        let made = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rbms_training_chart WHERE account_id = ? AND created_at >= ? AND created_at < ?",
            account_id,
            from,
            from + WEEK_MS
        );
        Ok(made.fetch_one(&self.services.database).await?)
    }

    /// Measures the greatest weaknesses of the profile in the plays of this week and of the one before. The plays are only read when there
    /// is a weakness.
    async fn focus_of_week(&self, account_id: &str, start: i64) -> Result<Vec<Focus>> {
        let mut weaknesses = self.weakness_profile(account_id).await?.profile.weaknesses;
        weaknesses.truncate(MAX_FOCUS);
        if weaknesses.is_empty() {
            return Ok(Vec::new());
        }
        let found = self.plays_since(account_id, start - WEEK_MS, MAX_PLAYS).await?;
        let work = move || {
            let AnalyzedPlays {
                plays,
                stale,
                oversized,
                place: _place,
                ..
            } = found;
            let plays = plays.into_iter().map(Into::into).collect();
            measure_focus(&weaknesses, plays, start, i64::try_from(stale + oversized).unwrap_or(i64::MAX))
        };
        Ok(heavy::run(Domain::Rbms, Lane::Shared, work).await?)
    }

    async fn build_week(&self, account_id: &str, date: Option<&str>, now: Timestamp) -> Result<(NaiveDate, Built)> {
        let monday = find_week(date, now).ok_or_else(|| RbmsError::invalid("week", "not_a_past_monday"))?;
        let start = start_of(monday);
        let created = self.training_charts_made(account_id, start).await?;
        let (current, previous, training) = self.summarize_weeks(account_id, start, created).await?;
        let built = Built {
            week: Week::of(monday, now),
            current,
            previous,
            training,
            focus: self.focus_of_week(account_id, start).await?,
        };
        Ok((monday, built))
    }

    /// What a player did in a week, with what the AI wrote about it last.
    pub async fn week(&self, account_id: &str, date: Option<&str>, language: Language) -> Result<WeekView> {
        self.week_at(account_id, date, language, Timestamp::now()).await
    }

    pub(super) async fn week_at(&self, account_id: &str, date: Option<&str>, language: Language, now: Timestamp) -> Result<WeekView> {
        let (monday, built) = self.build_week(account_id, date, now).await?;
        let key = subject_key(monday);
        let subject = Subject { account_id, key: &key };
        let ai = self.ai.last_interpretation(&feature(language), subject, &built.digest()).await?;
        Ok(built.into_view(ai))
    }

    pub async fn review_week(&self, account_id: &str, date: Option<&str>, language: Language) -> Result<Interpretation<Review>> {
        let (monday, built) = self.build_week(account_id, date, Timestamp::now()).await?;
        if let Some(Notice { need }) = built.notice() {
            return Err(not_enough_data(need));
        }
        let digest = built.digest();
        let key = subject_key(monday);
        let subject = Subject { account_id, key: &key };
        let known = digest.clone();
        let refine = move |output| refine(output, &known);
        self.ai.interpret(&feature(language), subject, &digest, refine).await
    }
}
