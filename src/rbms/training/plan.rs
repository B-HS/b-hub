//! What an AI service is told when it plans a chart, and which plans are accepted.

use std::str::FromStr;

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::{Value, json};

use crate::rbms::{
    ai::{DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Language, Output, Shape as Form, clean_line},
    analysis::{
        number::float,
        weakness_key::{WeaknessKey, WeaknessKind},
        weakness_profile::{ProfileItem, SampleLevel, WeaknessProfile},
    },
    synthesis::{
        Bounds, Intensity, LaneHint, MAX_SECTIONS, MIN_SECTIONS, PatternKind, Plan, PlannedSection, PlayerDensity, WARMUP_KEY, kinds_of_key,
    },
};

/// How many weaknesses, strengths and earlier charts the service is told of.
const MAX_WEAKNESSES: usize = 8;
const MAX_STRENGTHS: usize = 3;
pub const MAX_PREVIOUS: usize = 3;
const MAX_DESCRIPTION_LENGTH: usize = 255;
const MAX_ADVICE_LENGTH: usize = 300;
const MAX_INTENT_LENGTH: usize = 100;
/// Leaves the choice of the weaknesses to the server.
const AUTO: &str = "auto";
const LANE_HINTS: [LaneHint; 6] = [
    LaneHint::All,
    LaneHint::Left,
    LaneHint::Right,
    LaneHint::Center,
    LaneHint::Wide,
    LaneHint::Adjacent,
];

/// What a chart is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Auto,
    Weakness(WeaknessKey),
}

/// The chart that a player wants.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct ChartRequest {
    pub focus_key: Focus,
    pub intensity: Intensity,
}

/// A chart that the player got before, and how much better the last run on it was than the first one.
#[derive(Clone, Debug, Serialize)]
pub struct PreviousChart {
    pub created_at: i64,
    pub focus_keys: Vec<String>,
    pub kinds: Vec<PatternKind>,
    pub result_delta: Option<f64>,
}

/// What a plan is made from, with the parts of it that the plan is checked against.
#[derive(Clone, Debug)]
pub struct PlanInput {
    pub digest: Value,
    pub bounds: Bounds,
    pub allowed_keys: Vec<String>,
}

impl FromStr for Focus {
    type Err = <WeaknessKey as FromStr>::Err;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == AUTO {
            Ok(Self::Auto)
        } else {
            text.parse().map(Self::Weakness)
        }
    }
}

impl std::fmt::Display for Focus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auto => formatter.write_str(AUTO),
            Self::Weakness(key) => key.fmt(formatter),
        }
    }
}

impl Serialize for Focus {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Focus {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

impl ChartRequest {
    /// What answers of the service are stored under.
    pub fn subject_key(self) -> String {
        let intensity = json!(self.intensity);
        format!("train:{}:{}", self.focus_key, intensity.as_str().unwrap_or_default())
    }
}

/// The weaknesses that a chart can be about without the player naming one, the strongest first.
fn trainable(profile: &WeaknessProfile) -> impl Iterator<Item = &ProfileItem> {
    let weaknesses = profile.weaknesses.iter();
    weaknesses.filter(|item| !item.training_kinds.is_empty() && item.sample_level != SampleLevel::Insufficient)
}

/// The weaknesses that a chart is planned for. Next to the one that was named are the pairs that share a tag with it.
fn weaknesses_for(profile: &WeaknessProfile, focus: Focus) -> Option<Vec<&ProfileItem>> {
    let mut weaknesses: Vec<_> = match focus {
        Focus::Auto => trainable(profile).collect(),
        Focus::Weakness(key) => {
            let named = profile
                .weaknesses
                .iter()
                .find(|item| item.key == key && !item.training_kinds.is_empty())?;
            let tags = key.tags();
            let is_related = |item: &&ProfileItem| {
                item.key != key && item.kind == WeaknessKind::Combo && item.key.tags().iter().any(|tag| tags.contains(tag))
            };
            [named].into_iter().chain(trainable(profile).filter(is_related)).collect()
        }
    };
    weaknesses.truncate(MAX_WEAKNESSES);
    (!weaknesses.is_empty()).then_some(weaknesses)
}

/// Whether the profile has something that a chart can train.
pub fn can_train(profile: &WeaknessProfile, focus: Focus) -> bool {
    weaknesses_for(profile, focus).is_some()
}

fn pick(items: &Value, names: &[(&str, &str)]) -> Value {
    let items = items.as_array().into_iter().flatten();
    let picked = items.map(|item| {
        let fields = names.iter().map(|(name, of)| ((*name).to_owned(), item[*of].clone()));
        Value::Object(fields.collect())
    });
    picked.collect()
}

/// Puts together what the service learns. `profile_digest` is what every feature tells of the profile.
pub fn plan_input(
    profile: &WeaknessProfile,
    profile_digest: &Value,
    previous: &[PreviousChart],
    request: ChartRequest,
    frontier_level: Option<&str>,
) -> PlanInput {
    let weaknesses = weaknesses_for(profile, request.focus_key).unwrap_or_default();
    let mut allowed_keys: Vec<String> = match request.focus_key {
        Focus::Weakness(key) if !weaknesses.is_empty() => vec![key.to_string()],
        _ => weaknesses.iter().map(|item| item.key.to_string()).collect(),
    };
    allowed_keys.push(WARMUP_KEY.to_owned());
    let mut kinds: Vec<PatternKind> = Vec::new();
    for kind in allowed_keys.iter().flat_map(|key| kinds_of_key(key)) {
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    let density = PlayerDensity {
        limit_nps_ex: profile.density.limit_nps_ex,
        max_seen_nps: profile.density.max_seen_nps.map(float),
    };
    let bounds = Bounds::new(density, request.intensity);
    let weaknesses = weaknesses.iter().map(|item| {
        json!({
            "key": item.key,
            "kind": item.kind,
            "value": item.value,
            "evidence": item.evidence,
            "sample_level": item.sample_level,
            "trend_delta": item.trend_delta,
            "training_kinds": item.training_kinds,
        })
    });
    let mut strengths = pick(&profile_digest["strengths"], &[("key", "key"), ("value", "value")]);
    if let Some(strengths) = strengths.as_array_mut() {
        strengths.truncate(MAX_STRENGTHS);
    }
    let (window, density) = (&profile_digest["window"], &profile_digest["density"]);
    let digest = json!({
        "request": request,
        "window": { "plays": window["plays"], "charts": window["charts"], "days": window["days"] },
        "density": {
            "comfort_nps": density["comfort_nps"],
            "limit_nps_ex": density["limit_nps_ex"],
            "limit_nps_bp": density["limit_nps_bp"],
            "max_seen_nps": density["max_seen_nps"],
            "peak_seen_2s": density["peak_seen_2s"],
            "sustained_minus_burst": profile_digest["sustained_minus_burst"]["value"],
        },
        "weaknesses": weaknesses.collect::<Value>(),
        "strengths": strengths,
        "timing": pick(&profile_digest["timing"], &[("key", "key"), ("mean_ms", "mean_ms"), ("fast_share", "fast_share")]),
        "context": pick(&profile_digest["context"], &[("key", "key"), ("lift", "lift")]),
        "hands": pick(&profile_digest["hands"], &[("key", "key"), ("value", "ex_residual")]),
        "frontier_level": frontier_level,
        "previous": previous.iter().take(MAX_PREVIOUS).collect::<Vec<_>>(),
        "bounds": bounds,
        "allowed": { "kinds": kinds, "lane_hints": LANE_HINTS, "keys": allowed_keys },
    });
    PlanInput {
        digest,
        bounds,
        allowed_keys,
    }
}

const SECTION: Form = Form::Object(&[
    ("focus_key", Form::Text),
    (
        "kind",
        Form::Choice(&[
            "stream",
            "chord_stream",
            "trill",
            "stair",
            "jack",
            "chord_jack",
            "scratch_solo",
            "scratch_mixed",
            "scratch_run",
            "ln_hold",
            "ln_release",
            "burst",
            "rest",
        ]),
    ),
    ("weight", Form::Number),
    ("lane_hint", Form::Choice(&["all", "left", "right", "center", "wide", "adjacent"])),
    ("chord_size", Form::Number),
    ("scratch_ratio", Form::Number),
    ("ln_ratio", Form::Number),
    ("bpm_ratio", Form::Number),
    ("intent", Form::Line(MAX_INTENT_LENGTH)),
]);

impl Output for Plan {
    const SHAPE: Form = Form::Object(&[
        ("description", Form::Line(MAX_DESCRIPTION_LENGTH)),
        ("base_bpm", Form::Number),
        ("level", Form::Number),
        ("shape", Form::Choice(&["flat", "rising", "dip", "front_dip"])),
        ("sections", Form::Filled(&SECTION, MAX_SECTIONS)),
        ("advice", Form::Line(MAX_ADVICE_LENGTH)),
    ]);
}

pub fn feature(language: Language) -> Feature {
    Feature {
        name: "training_plan",
        analysis_version: 2,
        prompt_version: 2,
        system: prompt(language),
        schema_name: "training_plan",
        max_output_tokens: 8000,
        effort: Some(Effort::Low),
    }
}

fn prompt(language: Language) -> String {
    let language = language.name();
    let texts = format!(
        "`intent` is one {language} line the player reads for the section; `description` and `advice` are short {language} sentences on the chart and on how to play it."
    );
    [
        "You plan one training chart of about one minute for a rhythm game (BMS, 7 keys and a scratch) player from their weakness profile.",
        DIGEST_IS_DATA_RULE,
        DIGEST_KEY_RULE,
        "Every section `focus_key` must be one of `allowed.keys`.",
        "A section's `kind` must be one of the `training_kinds` of the weakness its `focus_key` names; a `warmup` section is `rest` or `stream`.",
        "Give each section a `weight`: only the ratio of the weights matters, and the server fits the sections to about 60 seconds.",
        "The server sets every density: the chart body keeps its 2-second density p90 between `bounds.p90_min` and `bounds.p90_max` (shares of the limit `bounds.limit_nps`), and `level` from 0 to 1 picks the point in that range.",
        "`shape` is how the density moves over the minute: `flat` stays even, `rising` starts low and climbs, `dip` falls early and climbs to the end, `front_dip` starts high, falls in the middle and climbs to the end.",
        "Keep `base_bpm` within `bounds.bpm_min` and `bounds.bpm_max`; the server raises it when the densest moments need a faster grid.",
        "You may open with one short `warmup` section (at most `bounds.warmup_max_s` seconds); there is no cool-down, as the chart ends at its densest. Every other section trains a focus weakness, each focus at least twice.",
        &texts,
    ]
    .join("\n")
}

/// Checks a plan before it is stored, and puts its sentences on one line each. What else is wrong with it is corrected for every chart
/// that is made from it, so that the player sees what was changed each time.
pub fn refine(plan: Plan, allowed_keys: &[String]) -> Option<Plan> {
    let is_allowed = |section: &&PlannedSection| allowed_keys.contains(&section.focus_key);
    if plan.sections.iter().filter(is_allowed).count() < MIN_SECTIONS {
        return None;
    }
    let sections = plan.sections.into_iter().map(|section| PlannedSection {
        intent: clean_line(&section.intent, MAX_INTENT_LENGTH),
        ..section
    });
    Some(Plan {
        description: clean_line(&plan.description, MAX_DESCRIPTION_LENGTH),
        advice: clean_line(&plan.advice, MAX_ADVICE_LENGTH),
        sections: sections.collect(),
        ..plan
    })
}
