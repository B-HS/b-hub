use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, de::Error};

use crate::{
    extract::Reason,
    iidx::{
        record::{Lamp, ScoreGrade, check_chart_id},
        text::{deserialize_name, deserialize_optional_name},
    },
    javascript::{
        is_utc_instant,
        number::{deserialize_integer, deserialize_optional_integer},
    },
    time::Timestamp,
};

pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;
const VERSION: i64 = 2;
const MAX_CHARTS: usize = 20_000;
const MAX_TITLE_LENGTH: usize = 200;
const MAX_PLAYER_TEXT_LENGTH: usize = 64;
const DOUBLE_PLAY: i8 = 1;
/// The database does not take the year 0 for a leap year, unlike everybody else.
const UNKNOWN_DAY: &str = "0000-02-29";

/// What the browser extension writes, as a file or for the page that sends it. Nothing may be missing, and nothing else may be there.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Import {
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(custom(check_version))]
    version: i64,
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    #[allow(dead_code, reason = "only a file of this kind can be read at all")]
    kind: Kind,
    /// When the extension saw the records, as it claims.
    #[serde(deserialize_with = "instant")]
    #[garde(skip)]
    pub generated_at: Timestamp,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    pub game_version: i64,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 0, max = DOUBLE_PLAY))]
    pub style: i8,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(dive)]
    pub player: Option<Player>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(dive)]
    pub notes_radar: Option<NotesRadar>,
    #[garde(length(max = MAX_CHARTS), dive)]
    pub charts: Vec<ImportedChart>,
}

#[derive(Debug, Deserialize)]
enum Kind {
    #[serde(rename = "iidx-rank-import")]
    Records,
}

/// Who played, as the game shows it. Only the player may see their number.
#[derive(Debug, PartialEq, Deserialize, Serialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Player {
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(length(chars, max = MAX_PLAYER_TEXT_LENGTH)))]
    pub dj_name: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(length(chars, max = MAX_PLAYER_TEXT_LENGTH)))]
    pub iidx_id: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(length(chars, max = MAX_PLAYER_TEXT_LENGTH)))]
    pub dan_rank: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub dj_point: Option<f64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 0)))]
    pub play_count_sp: Option<i64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 0)))]
    pub play_count_dp: Option<i64>,
}

/// What somebody is good at, as the game shows it.
#[derive(Debug, PartialEq, Deserialize, Serialize, Validate)]
#[serde(rename_all = "UPPERCASE", deny_unknown_fields)]
pub struct NotesRadar {
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub notes: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub chord: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub peak: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub charge: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub scratch: Option<f64>,
    #[serde(rename = "SOF-LAN", deserialize_with = "Option::deserialize")]
    #[garde(inner(range(min = 0.0)))]
    pub soflan: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportedChart {
    #[garde(custom(check_chart_id))]
    pub chart_id: String,
    #[garde(length(chars, min = 1, max = MAX_TITLE_LENGTH))]
    pub title: String,
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    pub difficulty: Difficulty,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = 12))]
    pub level: u8,
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    pub lamp: Lamp,
    #[serde(deserialize_with = "deserialize_optional_name")]
    #[garde(skip)]
    pub score_grade: Option<ScoreGrade>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 0)))]
    pub ex_score: Option<i64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 0)))]
    pub miss_count: Option<i64>,
}

/// The game has more of them than the table does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, strum::IntoStaticStr)]
pub enum Difficulty {
    B,
    N,
    H,
    A,
    L,
}

impl Import {
    /// Whether the records are for both sides of the controller. They have the same ids as those for one side.
    pub fn is_double_play(&self) -> bool {
        self.style == DOUBLE_PLAY
    }
}

fn instant<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
    let text = String::deserialize(deserializer)?;
    if !is_utc_instant(&text) || text.starts_with(UNKNOWN_DAY) {
        return Err(D::Error::custom("expected an instant in UTC"));
    }
    text.parse().map_err(D::Error::custom)
}

fn check_version(version: &i64, (): &()) -> garde::Result {
    if *version == VERSION {
        Ok(())
    } else {
        Err(Reason::OutOfRange.into())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{extract::parse_json, golden, iidx::record::RecordInput, testing::assert_agreed};

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/import-input.json")) {
            let is_valid = parse_json::<Import>(input["body"].to_string().as_bytes()).is_ok();
            let is_unknown_day = input["body"]["generatedAt"]
                .as_str()
                .is_some_and(|text| text.starts_with(UNKNOWN_DAY));
            assert_eq!(output == true && !is_unknown_day, is_valid, "{}", input["name"]);
        }
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/record-input.json")) {
            let is_valid = parse_json::<RecordInput>(input.to_string().as_bytes()).is_ok();
            assert_eq!(output, is_valid, "{input}");
        }
    }

    #[test]
    fn takes_no_object_for_a_name() {
        let cases = golden::cases(include_str!("../../../tools/compare/golden/iidx/import-input.json"));
        let body = &cases[0].0["body"];
        assert!(parse_json::<Import>(body.to_string().as_bytes()).is_ok());
        for (path, name) in [
            ("/kind", "iidx-rank-import"),
            ("/charts/0/difficulty", "A"),
            ("/charts/0/lamp", "HARD"),
            ("/charts/0/scoreGrade", "AA"),
        ] {
            for (value, expected) in [(json!(name), true), (json!({ name: null }), false)] {
                let mut body = body.clone();
                *body.pointer_mut(path).unwrap() = value;
                assert_eq!(parse_json::<Import>(body.to_string().as_bytes()).is_ok(), expected, "{path}");
            }
        }
        for (field, name) in [("lamp", "HARD"), ("scoreGrade", "AA")] {
            for (value, expected) in [(json!(name), true), (json!({ name: null }), false)] {
                let mut body = json!({ "chartId": body["charts"][0]["chartId"], "lamp": "CLEAR" });
                body[field] = value;
                assert_eq!(parse_json::<RecordInput>(body.to_string().as_bytes()).is_ok(), expected, "{field}");
            }
        }
    }

    #[test]
    fn limits_the_number_of_charts() {
        let cases = golden::cases(include_str!("../../../tools/compare/golden/iidx/import-input.json"));
        let mut body = cases[0].0["body"].clone();
        let chart = body["charts"][0].clone();
        for (count, expected) in [(MAX_CHARTS, true), (MAX_CHARTS + 1, false)] {
            body["charts"] = json!(vec![&chart; count]);
            assert_eq!(parse_json::<Import>(body.to_string().as_bytes()).is_ok(), expected);
        }
    }

    #[test]
    fn cuts_an_instant_to_milliseconds() {
        for (text, expected) in [
            ("2026-10-07T10:05:00Z", "2026-10-07T10:05:00.000Z"),
            ("2026-10-07T10:05:00.1239999999999Z", "2026-10-07T10:05:00.123Z"),
            ("0000-02-28T23:59:59Z", "0000-02-28T23:59:59.000Z"),
            ("0004-02-29T00:00:00Z", "0004-02-29T00:00:00.000Z"),
        ] {
            assert_eq!(instant(json!(text)).unwrap().to_string(), expected);
        }
        assert!(instant(json!("0000-02-29T00:00:00Z")).is_err());
    }

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("iidx.importBytes", MAX_IMPORT_BYTES);
        assert_agreed("iidx.importCharts", MAX_CHARTS);
        assert_agreed("iidx.importTitleLength", MAX_TITLE_LENGTH);
    }
}
