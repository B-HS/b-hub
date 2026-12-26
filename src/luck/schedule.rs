use crate::time::Timestamp;

/// The tickets of the first draw were sold until 20:00 in Seoul on Saturday, December 7, 2002. There is a draw every week since.
const FIRST_SALE_END: i64 = 1_039_258_800_000;
const HOUR: i64 = 60 * 60 * 1000;
const WEEK: i64 = 7 * 24 * HOUR;
/// How long after the end of the sale a draw becomes the latest one.
const RESULT_DELAY: i64 = 2 * HOUR;

/// The draw whose result should be known by now.
pub fn latest_episode(now: Timestamp) -> i32 {
    let weeks = (now.millis() - FIRST_SALE_END - RESULT_DELAY).div_euclid(WEEK);
    i32::try_from(weeks + 1).expect("an instant is not that many weeks away")
}

/// Whether the sale for a draw has ended, so that there may be a result.
pub fn has_draw_started(episode: i32, now: Timestamp) -> bool {
    now.millis() >= FIRST_SALE_END + (i64::from(episode) - 1) * WEEK
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use serde_json::Value;

    use super::*;
    use crate::golden;

    fn instant(text: &Value) -> Timestamp {
        DateTime::parse_from_rfc3339(text.as_str().unwrap()).unwrap().to_utc().into()
    }

    #[test]
    fn finds_the_latest_draw_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/luck/latest-episode.json")) {
            assert_eq!(output, latest_episode(instant(&input)), "{input}");
        }
    }

    #[test]
    fn knows_when_a_draw_started_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/luck/draw-started.json")) {
            let episode = input["episode"].as_i64().unwrap().try_into().unwrap();
            assert_eq!(output, has_draw_started(episode, instant(&input["now"])), "{input}");
        }
    }
}
