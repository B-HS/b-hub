//! Which charts to challenge next. The server picks and scores them, and the AI only puts some of them in an order and tells why.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    ANALYSIS_VERSION, MAX_OUTPUT_TOKENS, MAX_REASON_LENGTH, MAX_SUMMARY_LENGTH, Notice, check_table_id, present,
    progress::{Candidate, DENSITY_OVER_RATIO, FeaturesOfCharts, MIN_WEAKNESS_SHARE, Ranking, TableProgress, weakness_share},
};
use crate::{
    javascript::text::trim,
    rbms::{
        Rbms,
        ai::{
            ASSIST_GRADE_RULE, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, LevelProgress, Output,
            Shape, Subject, cut_text, digest_keys, fits_line, not_enough_data,
        },
        analysis::{
            sample::Evidence,
            weakness_key::{DensityPart, WeaknessKey, WeaknessKind},
            weakness_profile::{ProfileItem, SampleLevel, Unit, WeaknessProfile},
        },
        error::{RbmsError, Result},
        table::Table,
    },
};

const MAX_CANDIDATES: usize = 40;
const MAX_PICKS: usize = 10;
/// The digest tells of so many levels on either side of the frontier.
const DIGEST_LEVELS: usize = 2;
/// Charts are matched with so many weaknesses.
const MAX_WEAKNESSES: u32 = 3;
/// From this share on, a weakness counts fully.
const FULL_WEAKNESS_SHARE: f64 = 0.3;
/// What a chart that is too dense loses.
const DENSITY_PENALTY: f64 = 1.0;

#[derive(Debug, Deserialize, Validate)]
pub struct TableQuery {
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(custom(check_table_id)))]
    pub table: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Recommendation {
    summary: String,
    picks: Vec<Pick>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pick {
    md5: String,
    reason: String,
    focus_key: String,
}

impl Output for Recommendation {
    const SHAPE: Shape = Shape::Object(&[
        ("summary", Shape::Text),
        (
            "picks",
            Shape::List(&Shape::Object(&[
                ("md5", Shape::Text),
                ("reason", Shape::Text),
                ("focus_key", Shape::Text),
            ])),
        ),
    ]);
}

#[derive(Clone, Debug, Serialize)]
pub struct TableName {
    pub id: String,
    name: String,
    symbol: String,
}

#[derive(Debug, Serialize)]
struct Weakness {
    key: WeaknessKey,
    kind: WeaknessKind,
    value: Option<f64>,
    unit: Unit,
    evidence: Evidence,
    sample_level: SampleLevel,
}

#[derive(Debug, Serialize)]
struct Density {
    key: WeaknessKey,
    limit_nps_ex: f64,
    over_ratio: f64,
}

/// What the AI is told.
#[derive(Debug, Serialize)]
pub struct Digest {
    table: TableName,
    frontier: Option<LevelProgress>,
    levels: Vec<LevelProgress>,
    weaknesses: Vec<Weakness>,
    density: Option<Density>,
    candidates: Vec<Candidate>,
}

#[derive(Debug, Serialize)]
struct PatternCoverage {
    with_features: usize,
    candidates: usize,
    stale_features: usize,
}

#[derive(Debug, Serialize)]
pub struct Recommendations {
    table: TableName,
    frontier: Option<LevelProgress>,
    levels: Vec<LevelProgress>,
    candidates: Vec<Candidate>,
    pattern_coverage: PatternCoverage,
    profile_keys: Vec<WeaknessKey>,
    notice: Option<Notice>,
    ai: Option<Interpretation<Recommendation>>,
}

/// Everything that is worked out before anybody is asked.
pub(super) struct Built {
    pub digest: Digest,
    pub view: Recommendations,
}

pub(super) fn feature(language: Language) -> Feature {
    let language = language.name();
    let system = [
        "You help a rhythm game (BMS, 7 keys and a scratch) player choose which charts of a difficulty table to challenge next.",
        DIGEST_IS_DATA_RULE,
        "The server already chose the candidates in `candidates` and scored them; `frontier` is the level the player is working on and `levels` summarises nearby levels.",
        &format!("Pick up to {MAX_PICKS} charts from `candidates` only, in the order you would play them, each identified by its `md5`."),
        &format!(
            "For each pick give one short {language} sentence `reason` and a `focus_key` naming the digest item the reason rests on (the chart key, a level key, `frontier`, or one of that candidate's `focus_keys`)."
        ),
        "Chart `tags` describe the chart layout with no lane option (layout \"original\"), not how the player plays it.",
        "`weaknesses` are the strongest weaknesses of the player's profile that charts can train; a candidate's `focus_keys` names those its chart trains, and its score already counts them. `density` is the player's EX density limit; a candidate far beyond it scores lower.",
        ASSIST_GRADE_RULE,
        DIGEST_KEY_RULE,
        &format!("`summary` is two {language} sentences at most about where the player stands in the table."),
    ];
    Feature {
        name: "recommend",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: system.join("\n"),
        schema_name: "chart_recommendations",
        max_output_tokens: MAX_OUTPUT_TOKENS,
        effort: Some(Effort::Low),
    }
}

fn subject_key(table: &Table) -> String {
    format!("table:{}", table.id)
}

/// The strongest weaknesses that charts can be picked for.
fn weaknesses_of(profile: &WeaknessProfile) -> Vec<&ProfileItem> {
    let weaknesses = profile.weaknesses.iter();
    weaknesses
        .filter(|item| item.evidence == Evidence::Strong && item.selectable_for_folder)
        .take(MAX_WEAKNESSES as usize)
        .collect()
}

impl Built {
    pub fn of(progress: &TableProgress<'_>, profile: &WeaknessProfile, features: &FeaturesOfCharts, limit: usize) -> Self {
        let table = TableName {
            id: progress.table.id.clone(),
            name: progress.table.name.clone(),
            symbol: progress.table.symbol.clone(),
        };
        let weaknesses = weaknesses_of(profile);
        let limit_nps = profile.density.limit_nps_ex;
        let share = |md5: &str, key| weakness_share(features.get(md5), key, limit_nps);
        let challenges = progress.challenges(limit, |chart| {
            let md5 = &chart.entry.md5;
            let shares = weaknesses.iter().map(|item| (share(md5, item.key) / FULL_WEAKNESS_SHARE).min(1.0));
            let matching = shares.fold(0.0, |sum, share| sum + share) / f64::from(MAX_WEAKNESSES);
            let is_too_dense = features.get(md5).is_some_and(|features| features.is_too_dense(limit_nps));
            matching - if is_too_dense { DENSITY_PENALTY } else { 0.0 }
        });
        let candidates: Vec<_> = challenges
            .iter()
            .map(|challenge| {
                let trained = weaknesses
                    .iter()
                    .filter(|item| share(&challenge.chart.entry.md5, item.key) >= MIN_WEAKNESS_SHARE);
                let mut candidate = Candidate::of(&challenge.chart, features);
                candidate.ranking = Some(Ranking {
                    kind: challenge.kind,
                    score: challenge.score,
                    focus_keys: trained.map(|item| item.key.to_string()).collect(),
                });
                candidate
            })
            .collect();
        let known = || candidates.iter().filter_map(|candidate| features.get(&candidate.md5));
        let pattern_coverage = PatternCoverage {
            with_features: known().count(),
            candidates: candidates.len(),
            stale_features: known().filter(|features| features.is_stale).count(),
        };
        let notice = if !progress.is_played() {
            Some(Notice::of("table_records"))
        } else if candidates.is_empty() {
            Some(Notice::of("candidates"))
        } else {
            None
        };
        let nearby = progress
            .summary
            .frontier
            .map(|frontier| progress.levels_around(frontier, DIGEST_LEVELS, DIGEST_LEVELS));
        Self {
            digest: Digest {
                table: table.clone(),
                frontier: progress.frontier().map(|frontier| LevelProgress {
                    key: "frontier".to_owned(),
                    ..frontier.clone()
                }),
                levels: nearby.unwrap_or_default().to_vec(),
                weaknesses: weaknesses
                    .iter()
                    .map(|item| Weakness {
                        key: item.key,
                        kind: item.kind,
                        value: item.value,
                        unit: item.unit,
                        evidence: item.evidence,
                        sample_level: item.sample_level,
                    })
                    .collect(),
                density: limit_nps.map(|limit_nps_ex| Density {
                    key: WeaknessKey::Density(DensityPart::Limit),
                    limit_nps_ex,
                    over_ratio: DENSITY_OVER_RATIO,
                }),
                candidates: candidates.clone(),
            },
            view: Recommendations {
                table,
                frontier: progress.frontier().cloned(),
                levels: progress.summary.levels.clone(),
                candidates,
                pattern_coverage,
                profile_keys: weaknesses.iter().map(|item| item.key).collect(),
                notice,
                ai: None,
            },
        }
    }

    pub fn into_candidates(self) -> Vec<Candidate> {
        self.digest.candidates
    }
}

/// Keeps the picks that are candidates and rest on something in the digest. A weakness only explains a chart that trains it.
pub(super) fn refine(output: Recommendation, digest: &Value) -> Option<Recommendation> {
    let keys = digest_keys(digest);
    let candidates = digest["candidates"].as_array()?.iter();
    let focus_keys: HashMap<&str, Vec<&str>> = candidates
        .filter_map(|candidate| {
            let keys = candidate["focus_keys"].as_array().into_iter().flatten();
            Some((candidate["md5"].as_str()?, keys.filter_map(Value::as_str).collect()))
        })
        .collect();
    let is_known = |pick: &Pick| {
        focus_keys.get(pick.md5.as_str()).is_some_and(|trained| {
            if pick.focus_key.parse::<WeaknessKey>().is_ok() {
                trained.contains(&pick.focus_key.as_str())
            } else {
                keys.contains(&pick.focus_key)
            }
        })
    };
    let mut picked = HashSet::new();
    let picks = output
        .picks
        .into_iter()
        .filter(|pick| is_known(pick) && fits_line(&pick.reason, MAX_REASON_LENGTH))
        .filter(|pick| picked.insert(pick.md5.clone()))
        .take(MAX_PICKS)
        .map(|pick| Pick {
            reason: trim(&pick.reason).to_owned(),
            ..pick
        });
    let picks: Vec<_> = picks.collect();
    (!picks.is_empty()).then(|| Recommendation {
        summary: cut_text(&output.summary, MAX_SUMMARY_LENGTH),
        picks,
    })
}

fn to_value(digest: &Digest) -> Result<Value> {
    serde_json::to_value(digest).map_err(|error| RbmsError::internal(error.to_string()))
}

impl Rbms {
    pub(super) async fn build_recommendations(&self, account_id: &str, table: &Table, limit: usize) -> Result<Built> {
        let progress = self.chart_progress(table, account_id).await?;
        let profile = self.weakness_profile(account_id).await?.profile;
        let features = self.features_of(&progress.challenge_window()).await?;
        Ok(Built::of(&progress, &profile, &features, limit))
    }

    /// The charts to challenge next, with what the AI said about them last.
    pub async fn recommendations(&self, account_id: &str, table_id: Option<&str>, language: Language) -> Result<Recommendations> {
        let table = self.table_for_ai(table_id)?;
        let Built { digest, view } = self.build_recommendations(account_id, &table, MAX_CANDIDATES).await?;
        let key = subject_key(&table);
        let subject = Subject { account_id, key: &key };
        let ai = self
            .ai
            .last_interpretation(&feature(language), subject, &to_value(&digest)?)
            .await?;
        Ok(Recommendations { ai, ..view })
    }

    pub async fn interpret_recommendations(
        &self,
        account_id: &str,
        table_id: Option<&str>,
        language: Language,
    ) -> Result<Interpretation<Recommendation>> {
        let table = self.table_for_ai(table_id)?;
        let Built { digest, view } = self.build_recommendations(account_id, &table, MAX_CANDIDATES).await?;
        if let Some(Notice { need }) = view.notice {
            return Err(not_enough_data(need));
        }
        let digest = to_value(&digest)?;
        let key = subject_key(&table);
        let subject = Subject { account_id, key: &key };
        let known = digest.clone();
        let refine = move |output| refine(output, &known);
        self.ai.interpret(&feature(language), subject, &digest, refine).await
    }
}
