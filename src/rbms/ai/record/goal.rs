//! What players want to reach in the difficulty table or with their weaknesses, how far they are, and the weeks that the AI plans.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::MySqlConnection;
use strum::{EnumString, IntoStaticStr};

use super::{
    ANALYSIS_VERSION, DAY_MS, MAX_OUTPUT_TOKENS, MAX_REASON_LENGTH, MAX_SUMMARY_LENGTH, Notice, check_md5, check_table_id, compare_numbers,
    compare_texts, count_characters, float, hash,
    progress::{Candidate, ChartProgress, FeaturesOfCharts, TableProgress, charts_for_weakness},
    round_to,
};
use crate::{
    error::retry_locked,
    extract::Reason,
    javascript::{
        json,
        number::{deserialize_integer, to_string},
        text::{deserialize_trimmed, trim},
    },
    rbms::{
        Rbms,
        ai::{
            ASSIST_GRADE_RULE, CurrentProfile, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output,
            Shape, Subject, cut_text, digest_keys, fits_line, not_enough_data,
        },
        analysis::{
            constants::RATIO_DECIMALS,
            weakness_key::{DensityPart, WeaknessKey, WeaknessKind},
            weakness_profile::WeaknessProfile,
        },
        browse::FIRST_CLEAR,
        error::{Code, RbmsError, Result},
        extract::parse,
        new_id,
        rating::lamp_name,
        score::{play::Lamp, value::deserialize_name},
        table::Table,
    },
    time::Timestamp,
};

const ID_PREFIX: &str = "aig_";
/// The number of digits that follow the prefix.
const ID_LENGTH: usize = 30;
/// How many goals a player has at once.
const MAX_GOALS: usize = 10;
const MAX_LEVEL_LENGTH: usize = 32;
const MAX_WEEKS: i64 = 8;
/// How many charts the AI is told that a goal still needs.
const MAX_REMAINING: usize = 20;
/// New results of so many days tell how fast a player is.
const PACE_DAYS: i64 = 28;
const PACE_WEEKS: i64 = 4;
/// A goal for the density is reached with charts that are this close to it.
const DENSITY_MARGIN: f64 = 1.5;
const DENSITY_LIMIT: WeaknessKey = WeaknessKey::Density(DensityPart::Limit);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString, IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum GoalKind {
    LampCountAtLevel,
    ClearAllLevel,
    ExRateOnChart,
    WeaknessResidual,
    DensityLimit,
}

/// The kind alone, which tells what the other fields are.
#[derive(Deserialize, Validate)]
struct KindOfGoal {
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    kind: GoalKind,
}

/// So many charts of a level with a lamp or a better one.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct LampCount {
    #[garde(custom(check_table_id))]
    table: String,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(custom(check_level))]
    level: String,
    #[garde(skip)]
    lamp: Lamp,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = 2000))]
    count: u32,
}

/// All charts of a level cleared.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct ClearAll {
    #[garde(custom(check_table_id))]
    table: String,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(custom(check_level))]
    level: String,
}

/// A share of the points on a chart, in percent.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct ExRate {
    #[garde(custom(check_table_id))]
    table: String,
    #[serde(deserialize_with = "hash")]
    #[garde(custom(check_md5))]
    md5: String,
    #[garde(custom(check_ex_rate))]
    ex_rate: f64,
}

/// A weakness that loses less than this.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct Residual {
    #[garde(custom(check_table_id))]
    table: String,
    #[garde(skip)]
    key: WeaknessKey,
    #[garde(range(min = -0.2, max = 0.05))]
    target_residual: f64,
}

/// A density to keep up with, in notes per second.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct DensityGoal {
    #[garde(custom(check_table_id))]
    table: String,
    #[garde(range(min = 4.0, max = 40.0))]
    target_nps: f64,
}

/// A goal that starts from a value of the profile. That is missing when there was none.
#[derive(Clone, Debug, Serialize)]
pub struct Started<T> {
    #[serde(flatten)]
    goal: T,
    baseline: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GoalParams {
    LampCountAtLevel(LampCount),
    ClearAllLevel(ClearAll),
    ExRateOnChart(ExRate),
    WeaknessResidual(Started<Residual>),
    DensityLimit(Started<DensityGoal>),
}

#[derive(Clone, Debug)]
pub(super) struct Goal {
    pub id: String,
    pub params: GoalParams,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct GoalProgress {
    label: String,
    target: f64,
    achieved: f64,
    done: bool,
    remaining: u32,
    /// The charts of the goal with a new best result in the last weeks.
    recent_updates: usize,
    #[serde(flatten)]
    measured: Option<Measured>,
}

/// Where a goal that comes from the profile stands.
#[derive(Clone, Copy, Debug, Serialize)]
struct Measured {
    current: Option<f64>,
    /// The share of the way from the start.
    ratio: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct GoalView {
    pub id: String,
    params: GoalParams,
    created_at: i64,
    /// Missing when the table of the goal is.
    progress: Option<GoalProgress>,
}

#[derive(Debug, Serialize)]
pub struct PlanView {
    goal: GoalView,
    remaining: Vec<Candidate>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Plan>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    summary: String,
    steps: Vec<Step>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Step {
    week_index: i64,
    focus: String,
    chart_md5s: Vec<String>,
    check_key: String,
}

impl Output for Plan {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        (
            "steps",
            Shape::List(&Shape::Object(&[
                ("week_index", Shape::Integer),
                ("focus", Shape::Text),
                ("chart_md5s", Shape::List(&Shape::Text)),
                ("check_key", Shape::Text),
            ])),
        ),
    ]);
}

/// The charts that a folder for a goal can have.
pub(super) struct GoalCharts {
    pub table_id: String,
    pub label: String,
    pub candidates: Vec<Candidate>,
}

/// What goals are compared with.
pub(super) struct GoalContext<'a> {
    pub progress: TableProgress<'a>,
    pub now: i64,
    /// Only read when a goal needs it, like the next one.
    pub profile: Option<WeaknessProfile>,
    pub features: FeaturesOfCharts,
}

/// Where a goal stands, with the charts that it still needs.
pub(super) struct GoalState<'a> {
    pub progress: GoalProgress,
    pub remaining: Vec<ChartProgress<'a>>,
}

/// What the AI is told of a goal.
pub(super) struct BuiltPlan {
    pub remaining: Vec<Candidate>,
    pub digest: Value,
    pub notice: Option<Notice>,
}

fn check_level(level: &str, (): &()) -> garde::Result {
    match count_characters(level) {
        0 => Err(Reason::TooShort.with_limit(1)),
        1..=MAX_LEVEL_LENGTH => Ok(()),
        _ => Err(Reason::TooLong.with_limit(MAX_LEVEL_LENGTH)),
    }
}

fn check_ex_rate(ex_rate: &f64, (): &()) -> garde::Result {
    if *ex_rate > 0.0 && *ex_rate <= 100.0 {
        Ok(())
    } else {
        Err(Reason::OutOfRange.into())
    }
}

/// Whether a goal can have this id.
pub fn is_goal_id(id: &str) -> bool {
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    id.strip_prefix(ID_PREFIX)
        .is_some_and(|digits| digits.len() == ID_LENGTH && digits.bytes().all(is_digit))
}

fn not_found() -> RbmsError {
    RbmsError::from(Code::NotFound).with_reason("goal_not_found")
}

fn invalid_goal(field: &str) -> RbmsError {
    RbmsError::invalid(field, "invalid_goal")
}

pub(super) fn feature(language: Language) -> Feature {
    let language = language.name();
    let system = [
        "You plan the weeks a rhythm game (BMS) player needs to reach one goal they set on a difficulty table.",
        DIGEST_IS_DATA_RULE,
        "`goal` is the goal and where the player stands, `pace` how many charts of the goal had a new best in the last weeks, `remaining` the charts still short of the goal.",
        "For a `weakness_residual` or `density_limit` goal, `goal.current` is the value of the player's profile now, `goal.baseline` the value when the goal was made and `goal.target` the value to reach, and `remaining` are the charts that train that weakness or density most.",
        &format!("Write at most {MAX_WEEKS} steps, one per week, with `week_index` from 1 to `max_weeks` in order."),
        &format!(
            "Each step has one {language} sentence `focus`, the `md5` values of the charts to play that week taken from `remaining` only (`chart_md5s`), and a `check_key` naming the digest item that tells whether the step worked."
        ),
        ASSIST_GRADE_RULE,
        DIGEST_KEY_RULE,
        &format!("`summary` is two {language} sentences at most."),
    ];
    Feature {
        name: "goal_plan",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: system.join("\n"),
        schema_name: "goal_plan",
        max_output_tokens: MAX_OUTPUT_TOKENS,
        effort: Some(Effort::Low),
    }
}

fn subject_key(goal_id: &str) -> String {
    format!("goal:{goal_id}")
}

/// The value of the profile that a goal is about. Someone who has never had to slow down keeps up with the densest that they have played.
fn value_of(key: WeaknessKey, profile: &WeaknessProfile) -> Option<f64> {
    if key != DENSITY_LIMIT {
        return profile.cells.iter().find(|cell| cell.key == key)?.value;
    }
    let density = &profile.density;
    let most_seen = density.max_seen_nps.filter(|_| !density.ceiling_reached_ex).map(float);
    density.limit_nps_ex.or(most_seen)
}

/// The kinds whose value is a share of the points that is lost. Others are milliseconds or how often something happens.
fn is_residual(key: WeaknessKey) -> bool {
    let is_other = matches!(
        key.kind(),
        WeaknessKind::Timing | WeaknessKind::BpContext | WeaknessKind::GaugeContext
    );
    key != DENSITY_LIMIT && !is_other
}

impl GoalParams {
    /// Reads what somebody asks for. The kind decides what else has to be there, and nobody can send the start.
    pub fn read(body: &[u8]) -> Result<Self> {
        let KindOfGoal { kind } = parse(body)?;
        Ok(match kind {
            GoalKind::LampCountAtLevel => Self::LampCountAtLevel(parse(body)?),
            GoalKind::ClearAllLevel => Self::ClearAllLevel(parse(body)?),
            GoalKind::ExRateOnChart => Self::ExRateOnChart(parse(body)?),
            GoalKind::WeaknessResidual => Self::WeaknessResidual(Started::new(parse(body)?)),
            GoalKind::DensityLimit => Self::DensityLimit(Started::new(parse(body)?)),
        })
    }

    /// Reads a stored goal. Whatever is not as it should be is as good as no goal.
    pub(super) fn from_stored(kind: &str, params: &Value) -> Option<Self> {
        fn read<T: DeserializeOwned + Validate<Context = ()>>(params: &Value) -> Option<T> {
            let goal: T = serde_json::from_value(params.clone()).ok()?;
            goal.validate().ok()?;
            Some(goal)
        }
        fn start<T: DeserializeOwned + Validate<Context = ()>>(params: &Value) -> Option<Started<T>> {
            let baseline = params.get("baseline")?;
            if !baseline.is_null() && !baseline.is_number() {
                return None;
            }
            Some(Started {
                goal: read(params)?,
                baseline: baseline.as_f64(),
            })
        }
        Some(match kind.parse().ok()? {
            GoalKind::LampCountAtLevel => Self::LampCountAtLevel(read(params)?),
            GoalKind::ClearAllLevel => Self::ClearAllLevel(read(params)?),
            GoalKind::ExRateOnChart => Self::ExRateOnChart(read(params)?),
            GoalKind::WeaknessResidual => Self::WeaknessResidual(start(params)?),
            GoalKind::DensityLimit => Self::DensityLimit(start(params)?),
        })
    }

    pub(super) fn kind(&self) -> GoalKind {
        match self {
            Self::LampCountAtLevel(_) => GoalKind::LampCountAtLevel,
            Self::ClearAllLevel(_) => GoalKind::ClearAllLevel,
            Self::ExRateOnChart(_) => GoalKind::ExRateOnChart,
            Self::WeaknessResidual(_) => GoalKind::WeaknessResidual,
            Self::DensityLimit(_) => GoalKind::DensityLimit,
        }
    }

    pub(super) fn table(&self) -> &str {
        match self {
            Self::LampCountAtLevel(goal) => &goal.table,
            Self::ClearAllLevel(goal) => &goal.table,
            Self::ExRateOnChart(goal) => &goal.table,
            Self::WeaknessResidual(goal) => &goal.goal.table,
            Self::DensityLimit(goal) => &goal.goal.table,
        }
    }

    /// What a goal that comes from the profile is about.
    pub(super) fn weakness(&self) -> Option<WeaknessKey> {
        match self {
            Self::WeaknessResidual(goal) => Some(goal.goal.key),
            Self::DensityLimit(_) => Some(DENSITY_LIMIT),
            _ => None,
        }
    }

    fn baseline(&self) -> Option<f64> {
        match self {
            Self::WeaknessResidual(goal) => goal.baseline,
            Self::DensityLimit(goal) => goal.baseline,
            _ => None,
        }
    }

    /// Checks whether the goal can be reached in the table.
    pub(super) fn check_table(&self, table: &Table) -> Result<()> {
        let charts_at = |level: &str| {
            let charts = table.entries.iter().filter(|entry| entry.level == level);
            charts.map(|entry| entry.md5.as_str()).collect::<HashSet<_>>().len()
        };
        match self {
            Self::ExRateOnChart(goal) if !table.entries.iter().any(|entry| entry.md5 == goal.md5) => Err(invalid_goal("md5")),
            Self::LampCountAtLevel(LampCount { level, .. }) | Self::ClearAllLevel(ClearAll { level, .. }) if charts_at(level) == 0 => {
                Err(invalid_goal("level"))
            }
            Self::LampCountAtLevel(goal) if goal.lamp < FIRST_CLEAR => Err(invalid_goal("lamp")),
            Self::LampCountAtLevel(goal) if goal.count as usize > charts_at(&goal.level) => Err(invalid_goal("count")),
            _ => Ok(()),
        }
    }

    /// Checks whether the profile has what the goal is about, and remembers where that starts.
    pub(super) fn start(self, profile: &WeaknessProfile) -> Result<Self> {
        match self {
            Self::WeaknessResidual(Started { goal, .. }) => {
                if !profile.weaknesses.iter().any(|item| item.key == goal.key) {
                    return Err(not_enough_data("weakness_profile"));
                }
                if !is_residual(goal.key) {
                    return Err(invalid_goal("key"));
                }
                let baseline = value_of(goal.key, profile);
                Ok(Self::WeaknessResidual(Started { goal, baseline }))
            }
            Self::DensityLimit(Started { goal, .. }) => {
                let baseline = value_of(DENSITY_LIMIT, profile).ok_or_else(|| not_enough_data("weakness_profile"))?;
                Ok(Self::DensityLimit(Started {
                    goal,
                    baseline: Some(baseline),
                }))
            }
            others => Ok(others),
        }
    }
}

impl<T> Started<T> {
    fn new(goal: T) -> Self {
        Self { goal, baseline: None }
    }
}

/// The closest ones to the goal come first.
fn sort_remaining(charts: &mut [ChartProgress<'_>]) {
    let ex_rate = |chart: &ChartProgress<'_>| chart.ex_rate.unwrap_or(-1.0);
    charts.sort_by(|left, right| {
        (right.lamp, right.assist_grade)
            .cmp(&(left.lamp, left.assist_grade))
            .then_with(|| compare_numbers(ex_rate(right), ex_rate(left)))
            .then_with(|| left.level_index.cmp(&right.level_index))
            .then_with(|| compare_texts(&left.entry.title, &right.entry.title))
            .then_with(|| compare_texts(&left.entry.md5, &right.entry.md5))
    });
}

impl<'a> GoalContext<'a> {
    fn charts_at(&self, level: &str) -> Vec<ChartProgress<'a>> {
        let charts = self.progress.charts.iter().filter(|chart| chart.entry.level == level);
        charts.copied().collect()
    }

    fn recent_updates(&self, charts: &[ChartProgress<'_>]) -> usize {
        let since = self.now - PACE_DAYS * DAY_MS;
        let updated = charts
            .iter()
            .filter(|chart| chart.played_at.is_some_and(|played_at| played_at >= since));
        updated.count()
    }

    /// The state of a goal, unless it is about another table.
    pub fn state_of(&self, params: &GoalParams) -> Option<GoalState<'a>> {
        let table = self.progress.table;
        if params.table() != table.id {
            return None;
        }
        Some(match params {
            GoalParams::LampCountAtLevel(goal) => {
                let lamp = lamp_name(goal.lamp.id());
                let label = format!("{}{} 에서 {lamp} 이상 {}곡", table.symbol, goal.level, goal.count);
                self.level_state(label, &goal.level, Some(goal.count), goal.lamp)
            }
            GoalParams::ClearAllLevel(goal) => {
                let label = format!("{}{} 전부 클리어", table.symbol, goal.level);
                self.level_state(label, &goal.level, None, FIRST_CLEAR)
            }
            GoalParams::ExRateOnChart(goal) => self.chart_state(goal),
            GoalParams::WeaknessResidual(Started { goal, baseline }) => {
                let label = format!("{} 잔차 {} 이상", goal.key, to_string(goal.target_residual));
                let limit_nps = self.profile.as_ref().and_then(|profile| profile.density.limit_nps_ex);
                let charts = charts_for_weakness(&self.progress.practice_pool(), goal.key, &self.features, limit_nps);
                self.profile_state(label, goal.key, goal.target_residual, *baseline, charts)
            }
            GoalParams::DensityLimit(Started { goal, baseline }) => {
                let label = format!("밀도 한계 {} NPS 이상", to_string(goal.target_nps));
                self.profile_state(label, DENSITY_LIMIT, goal.target_nps, *baseline, self.charts_near(goal.target_nps))
            }
        })
    }

    /// The state of a goal for so many charts of a level, or for all of them.
    fn level_state(&self, label: String, level: &str, count: Option<u32>, lamp: Lamp) -> GoalState<'a> {
        let mut charts = self.charts_at(level);
        let recent_updates = self.recent_updates(&charts);
        let size = |charts: &[ChartProgress<'_>]| u32::try_from(charts.len()).unwrap_or(u32::MAX);
        let target = count.unwrap_or(size(&charts));
        let all = size(&charts);
        charts.retain(|chart| chart.lamp < lamp);
        let achieved = all - size(&charts);
        let done = achieved >= target;
        if done {
            charts.clear();
        }
        sort_remaining(&mut charts);
        GoalState {
            progress: GoalProgress {
                label,
                target: target.into(),
                achieved: achieved.into(),
                done,
                remaining: target.saturating_sub(achieved),
                recent_updates,
                measured: None,
            },
            remaining: charts,
        }
    }

    fn chart_state(&self, goal: &ExRate) -> GoalState<'a> {
        let chart = self.progress.charts.iter().find(|chart| chart.entry.md5 == goal.md5);
        let mut charts: Vec<_> = chart.into_iter().copied().collect();
        let title = chart.map(|chart| &chart.entry.title).filter(|title| !title.is_empty());
        let ex_rate = chart.and_then(|chart| chart.ex_rate);
        let done = ex_rate.is_some_and(|ex_rate| ex_rate >= goal.ex_rate);
        let progress = GoalProgress {
            label: format!("{} EX {}%", title.unwrap_or(&goal.md5), to_string(goal.ex_rate)),
            target: goal.ex_rate,
            achieved: ex_rate.unwrap_or_default(),
            done,
            remaining: u32::from(!done),
            recent_updates: self.recent_updates(&charts),
            measured: None,
        };
        if done {
            charts.clear();
        }
        GoalState {
            progress,
            remaining: charts,
        }
    }

    fn profile_state(
        &self,
        label: String,
        key: WeaknessKey,
        target: f64,
        baseline: Option<f64>,
        mut charts: Vec<ChartProgress<'a>>,
    ) -> GoalState<'a> {
        let current = self.profile.as_ref().and_then(|profile| value_of(key, profile));
        let done = current.is_some_and(|current| current >= target);
        let ratio = || {
            let (current, baseline) = current.zip(baseline)?;
            let way = target - baseline;
            (way > 0.0).then(|| round_to(((current - baseline) / way).clamp(0.0, 1.0), RATIO_DECIMALS))
        };
        let progress = GoalProgress {
            label,
            target,
            achieved: current.or(baseline).unwrap_or_default(),
            done,
            remaining: u32::from(!done),
            recent_updates: self.recent_updates(&charts),
            measured: Some(Measured {
                current,
                ratio: if done { Some(1.0) } else { ratio() },
            }),
        };
        if done {
            charts.clear();
        }
        GoalState {
            progress,
            remaining: charts,
        }
    }

    /// The charts for practice whose density is about this one, the closest ones first.
    fn charts_near(&self, target_nps: f64) -> Vec<ChartProgress<'a>> {
        let charts = self.progress.practice_pool().into_iter().filter_map(|chart| {
            let extras = self.features.get(&chart.entry.md5)?.extras.as_ref()?;
            let distance = (extras.chart.nps.p90_2s - target_nps).abs();
            (distance <= DENSITY_MARGIN).then_some((chart, distance))
        });
        let mut charts: Vec<_> = charts.collect();
        charts.sort_by(|(left, left_distance), (right, right_distance)| {
            compare_numbers(*left_distance, *right_distance)
                .then_with(|| left.level_index.cmp(&right.level_index))
                .then_with(|| compare_texts(&left.entry.md5, &right.entry.md5))
        });
        charts.into_iter().map(|(chart, _)| chart).collect()
    }
}

impl BuiltPlan {
    pub fn of(params: &GoalParams, progress: Option<&GoalProgress>, remaining: Vec<Candidate>) -> Self {
        let goal = progress.map(|progress| {
            let mut goal = json!({ "key": "goal", "kind": params.kind() });
            if let (Value::Object(goal), Value::Object(progress)) = (&mut goal, json!(progress)) {
                goal.extend(progress);
            }
            if let Some(key) = params.weakness() {
                goal["focus_key"] = json!(key);
                goal["baseline"] = json!(params.baseline());
            }
            goal
        });
        let notice = match progress {
            None => Some(Notice::of("table")),
            Some(progress) if progress.done => Some(Notice::of("goal_reached")),
            Some(_) if remaining.is_empty() => Some(Notice::of("remaining_charts")),
            Some(_) => None,
        };
        let digest = json!({
            "goal": goal,
            "pace": {
                "key": "pace",
                "recent_updates": progress.map_or(0, |progress| progress.recent_updates),
                "days": PACE_DAYS,
                "weeks": PACE_WEEKS,
            },
            "remaining": remaining,
            "max_weeks": MAX_WEEKS,
        });
        Self { remaining, digest, notice }
    }
}

/// Keeps the steps that rest on something in the digest, one for each week and in their order, with charts that the goal still needs.
pub(super) fn refine(output: Plan, digest: &Value) -> Option<Plan> {
    let keys = digest_keys(digest);
    let charts = digest["remaining"].as_array().into_iter().flatten();
    let charts: HashSet<&str> = charts.filter_map(|chart| chart["md5"].as_str()).collect();
    let mut weeks = HashSet::new();
    let steps = output
        .steps
        .into_iter()
        .filter(|step| {
            (1..=MAX_WEEKS).contains(&step.week_index) && keys.contains(&step.check_key) && fits_line(&step.focus, MAX_REASON_LENGTH)
        })
        .filter(|step| weeks.insert(step.week_index))
        .map(|step| {
            let mut chosen = HashSet::new();
            let md5s = step.chart_md5s.into_iter();
            let md5s = md5s.filter(|md5| charts.contains(md5.as_str()) && chosen.insert(md5.clone()));
            Step {
                focus: trim(&step.focus).to_owned(),
                chart_md5s: md5s.collect(),
                ..step
            }
        });
    let mut steps: Vec<_> = steps.collect();
    steps.sort_by_key(|step| step.week_index);
    (!steps.is_empty()).then(|| Plan {
        summary: cut_text(&output.summary, MAX_SUMMARY_LENGTH),
        steps,
    })
}

impl GoalView {
    pub(super) fn of(goal: Goal, progress: Option<GoalProgress>) -> Self {
        Self {
            id: goal.id,
            params: goal.params,
            created_at: goal.created_at,
            progress,
        }
    }
}

/// The goals that are not put away, the oldest one first. Those that cannot be read are left out.
async fn list_goals(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<Vec<Goal>> {
    let goals = sqlx::query!(
        r#"SELECT id, kind, params AS "params: Value", created_at FROM rbms_ai_goal
           WHERE account_id = ? AND archived_at IS NULL ORDER BY created_at, id"#,
        account_id
    );
    let goals = goals.fetch_all(connection).await?.into_iter().filter_map(|goal| {
        Some(Goal {
            params: GoalParams::from_stored(&goal.kind, &goal.params)?,
            id: goal.id,
            created_at: goal.created_at,
        })
    });
    Ok(goals.collect())
}

impl Rbms {
    async fn stored_goals(&self, account_id: &str) -> Result<Vec<Goal>> {
        let mut connection = self.services.database.acquire().await?;
        Ok(list_goals(&mut connection, account_id).await?)
    }

    async fn stored_goal(&self, account_id: &str, goal_id: &str) -> Result<Goal> {
        let goals = self.stored_goals(account_id).await?;
        goals.into_iter().find(|goal| goal.id == goal_id).ok_or_else(not_found)
    }

    /// Reads what some goals are compared with. The profile and the layouts are only read when one of them comes from the profile.
    async fn goal_context<'a>(
        &self,
        account_id: &str,
        table: &'a Table,
        goals: &[&GoalParams],
        profile: Option<WeaknessProfile>,
        now: Timestamp,
    ) -> Result<GoalContext<'a>> {
        let progress = self.chart_progress(table, account_id).await?;
        let needs_profile = goals.iter().any(|goal| goal.weakness().is_some() && goal.table() == table.id);
        let (profile, features) = if needs_profile {
            let profile = match profile {
                Some(profile) => profile,
                None => self.weakness_profile(account_id).await?.profile,
            };
            (Some(profile), self.features_of(&progress.practice_pool()).await?)
        } else {
            (None, FeaturesOfCharts::new())
        };
        Ok(GoalContext {
            progress,
            now: now.millis(),
            profile,
            features,
        })
    }

    /// The goals of a player that are not put away, the oldest one first.
    pub async fn goals(&self, account_id: &str) -> Result<Vec<GoalView>> {
        let goals = self.stored_goals(account_id).await?;
        if goals.is_empty() {
            return Ok(Vec::new());
        }
        let table = self.bundled_table()?;
        let params: Vec<_> = goals.iter().map(|goal| &goal.params).collect();
        let context = self.goal_context(account_id, &table, &params, None, Timestamp::now()).await?;
        let views = goals.into_iter().map(|goal| {
            let progress = context.state_of(&goal.params).map(|state| state.progress);
            GoalView::of(goal, progress)
        });
        Ok(views.collect())
    }

    /// Adds a goal, if the table or the profile has what it is about.
    pub async fn add_goal(&self, account_id: &str, params: GoalParams) -> Result<GoalView> {
        let table = self.table_for_ai(Some(params.table()))?;
        params.check_table(&table)?;
        let (params, profile) = if params.weakness().is_some() {
            let CurrentProfile { profile, .. } = self.weakness_profile(account_id).await?;
            (params.start(&profile)?, Some(profile))
        } else {
            (params, None)
        };
        let now = Timestamp::now();
        let goal = Goal {
            id: new_id(ID_PREFIX),
            params,
            created_at: now.millis(),
        };
        self.store_goal(account_id, &goal).await?;
        let context = self.goal_context(account_id, &table, &[&goal.params], profile, now).await?;
        let progress = context.state_of(&goal.params).map(|state| state.progress);
        Ok(GoalView::of(goal, progress))
    }

    /// Stores a goal unless there are too many. Nobody can add another one until that is done.
    async fn store_goal(&self, account_id: &str, goal: &Goal) -> Result<()> {
        let mut params = json!(goal.params);
        if let Value::Object(fields) = &mut params {
            fields.shift_remove("kind");
        }
        let (kind, params): (&str, _) = (goal.params.kind().into(), json::to_string(&params));
        let is_stored = retry_locked(async || {
            let mut transaction = self.services.database.begin().await?;
            sqlx::query_scalar!("SELECT id FROM rbms_account WHERE id = ? FOR UPDATE", account_id)
                .fetch_optional(&mut *transaction)
                .await?;
            if list_goals(&mut transaction, account_id).await?.len() >= MAX_GOALS {
                return Ok(false);
            }
            sqlx::query!(
                "INSERT INTO rbms_ai_goal (id, account_id, kind, params, created_at) VALUES (?, ?, ?, ?, ?)",
                goal.id,
                account_id,
                kind,
                params,
                goal.created_at
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(true)
        });
        if is_stored.await? {
            Ok(())
        } else {
            Err(RbmsError::invalid("goal", "active_goal_limit"))
        }
    }

    /// Puts a goal away.
    pub async fn archive_goal(&self, account_id: &str, goal_id: &str) -> Result<()> {
        let archived = sqlx::query!(
            "UPDATE rbms_ai_goal SET archived_at = ? WHERE id = ? AND account_id = ? AND archived_at IS NULL",
            Timestamp::now().millis(),
            goal_id,
            account_id
        );
        if archived.execute(&self.services.database).await?.rows_affected() == 0 {
            return Err(not_found());
        }
        Ok(())
    }

    /// Where a goal stands and so many of the charts that it still needs.
    async fn progress_of_goal(&self, account_id: &str, goal: &Goal, limit: usize) -> Result<(Option<GoalProgress>, Vec<Candidate>)> {
        let table = self.bundled_table()?;
        if goal.params.table() != table.id {
            return Ok((None, Vec::new()));
        }
        let context = self
            .goal_context(account_id, &table, &[&goal.params], None, Timestamp::now())
            .await?;
        let Some(GoalState { progress, mut remaining }) = context.state_of(&goal.params) else {
            return Ok((None, Vec::new()));
        };
        remaining.truncate(limit);
        let features = if context.profile.is_some() {
            context.features
        } else {
            self.features_of(&remaining).await?
        };
        let candidates = remaining.iter().map(|chart| Candidate::of(chart, &features));
        Ok((Some(progress), candidates.collect()))
    }

    /// The charts that a goal still needs, the closest ones first.
    pub(super) async fn charts_of_goal(&self, account_id: &str, goal_id: &str, limit: usize) -> Result<GoalCharts> {
        let goal = self.stored_goal(account_id, goal_id).await?;
        let (progress, candidates) = self.progress_of_goal(account_id, &goal, limit).await?;
        Ok(GoalCharts {
            table_id: goal.params.table().to_owned(),
            label: progress.map_or_default(|progress| progress.label),
            candidates,
        })
    }

    /// Where a goal stands, with the weeks that the AI planned last.
    pub async fn goal_plan(&self, account_id: &str, goal_id: &str, language: Language) -> Result<PlanView> {
        let goal = self.stored_goal(account_id, goal_id).await?;
        let (progress, remaining) = self.progress_of_goal(account_id, &goal, MAX_REMAINING).await?;
        let BuiltPlan { remaining, digest, notice } = BuiltPlan::of(&goal.params, progress.as_ref(), remaining);
        let key = subject_key(&goal.id);
        let subject = Subject { account_id, key: &key };
        let ai = self.ai.last_interpretation(&feature(language), subject, &digest).await?;
        Ok(PlanView {
            goal: GoalView::of(goal, progress),
            remaining,
            notice,
            ai,
        })
    }

    pub async fn plan_goal(&self, account_id: &str, goal_id: &str, language: Language) -> Result<Interpretation<Plan>> {
        let goal = self.stored_goal(account_id, goal_id).await?;
        let (progress, remaining) = self.progress_of_goal(account_id, &goal, MAX_REMAINING).await?;
        let BuiltPlan { digest, notice, .. } = BuiltPlan::of(&goal.params, progress.as_ref(), remaining);
        if let Some(Notice { need }) = notice {
            return Err(not_enough_data(need));
        }
        let key = subject_key(&goal.id);
        let subject = Subject { account_id, key: &key };
        let known = digest.clone();
        let refine = move |output| refine(output, &known);
        self.ai.interpret(&feature(language), subject, &digest, refine).await
    }
}
