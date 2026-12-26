//! A client for the results that the operator of the lottery publishes.

use reqwest::{StatusCode, header::ACCEPT};
use serde_json::{Map, Number, Value};

use super::store::{LuckResult, NOT_STORED};
use crate::{
    javascript::number,
    outbound::{self, Outbound},
};

const RESULT_URL: &str = "https://www.dhlottery.co.kr/lt645/selectPstLt645InfoNew.do";
const JSON: &str = "application/json";
const USER_AGENT: &str = "lotto-checker/1.0";
const MAX_ANSWER_BYTES: usize = 512 * 1024;
const BYTE_ORDER_MARK: char = '\u{feff}';
const HIGHEST_NUMBER: i8 = 45;
const DATE_LENGTH: usize = "yyyymmdd".len();

/// Why there is no telling whether a draw has a result. The answer itself is not repeated.
#[derive(Debug, thiserror::Error)]
pub enum LotteryError {
    #[error("the lottery could not be reached: {0}")]
    Unreachable(String),
    #[error("the lottery answered with the status {0}")]
    Status(StatusCode),
    #[error("the answer of the lottery is too large or broke off")]
    Incomplete,
    #[error("the answer of the lottery is no JSON: {0}")]
    NoJson(#[from] serde_json::Error),
    #[error("the lottery answered in another form than before, at: {}", .0.join(", "))]
    Refused(Vec<&'static str>),
}

impl LotteryError {
    /// Whether waiting is unlikely to help, because the lottery has changed how it answers or refuses this server.
    pub fn is_lasting(&self) -> bool {
        match self {
            Self::Unreachable(_) | Self::Incomplete | Self::Status(StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS) => false,
            Self::Status(status) => status.is_client_error(),
            Self::NoJson(_) | Self::Refused(_) => true,
        }
    }
}

/// Asks for the result of a draw. There is none if the lottery does not list the draw.
pub async fn fetch(outbound: &Outbound, episode: i32) -> Result<Option<LuckResult>, LotteryError> {
    let request = outbound.get(RESULT_URL).query(&[("srchLtEpsd", episode)]);
    let request = request.header(ACCEPT, JSON).header(reqwest::header::USER_AGENT, USER_AGENT);
    let response = request
        .send()
        .await
        .map_err(|error| LotteryError::Unreachable(outbound::describe(error)))?;
    if response.status() != StatusCode::OK {
        return Err(LotteryError::Status(response.status()));
    }
    let answer = outbound::read(response, MAX_ANSWER_BYTES).await.ok_or(LotteryError::Incomplete)?;
    read(&answer, episode)
}

fn read(answer: &[u8], episode: i32) -> Result<Option<LuckResult>, LotteryError> {
    let answer = String::from_utf8_lossy(answer);
    let answer: Value = serde_json::from_str(answer.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&answer))?;
    let answer = answer.as_object().ok_or_else(|| LotteryError::Refused(Vec::new()))?;
    let list = match answer.get("data") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(data)) => data.get("list"),
        Some(_) => return Err(LotteryError::Refused(vec!["data"])),
    };
    let draws = match list {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(draws)) => draws,
        Some(_) => return Err(LotteryError::Refused(vec!["data.list"])),
    };
    let is_wanted = |draw: &&Map<String, Value>| draw.get("ltEpsd").and_then(read_count) == Some(episode.into());
    let draw = draws.iter().filter_map(Value::as_object).find(is_wanted);
    draw.map(|draw| read_draw(draw, episode)).transpose()
}

fn read_draw(draw: &Map<String, Value>, episode: i32) -> Result<LuckResult, LotteryError> {
    let mut fields = Fields { draw, refused: Vec::new() };
    let result = LuckResult {
        id: NOT_STORED,
        episode_id: episode,
        num1: fields.number("tm1WnNo"),
        num2: fields.number("tm2WnNo"),
        num3: fields.number("tm3WnNo"),
        num4: fields.number("tm4WnNo"),
        num5: fields.number("tm5WnNo"),
        num6: fields.number("tm6WnNo"),
        bonus_num: fields.number("bnsWnNo"),
        draw_date: fields.date("ltRflYmd"),
        rank1_winners: fields.count("rnk1WnNope"),
        rank1_prize: fields.count("rnk1WnAmt"),
        rank1_total_prize: fields.count("rnk1SumWnAmt"),
        rank2_winners: fields.count("rnk2WnNope"),
        rank2_prize: fields.count("rnk2WnAmt"),
        rank2_total_prize: fields.count("rnk2SumWnAmt"),
        rank3_winners: fields.count("rnk3WnNope"),
        rank3_prize: fields.count("rnk3WnAmt"),
        rank3_total_prize: fields.count("rnk3SumWnAmt"),
        rank4_winners: fields.count("rnk4WnNope"),
        rank4_prize: fields.count("rnk4WnAmt"),
        rank4_total_prize: fields.count("rnk4SumWnAmt"),
        rank5_winners: fields.count("rnk5WnNope"),
        rank5_prize: fields.count("rnk5WnAmt"),
        rank5_total_prize: fields.count("rnk5SumWnAmt"),
        total_sales: fields.count("wholEpsdSumNtslAmt"),
        related_sales: fields.count("rlvtEpsdSumNtslAmt"),
        win_type0: fields.optional_count("winType0"),
        win_type1: fields.optional_count("winType1"),
        win_type2: fields.optional_count("winType2"),
        win_type3: fields.optional_count("winType3"),
        total_winners: fields.optional_count("sumWnNope"),
        game_seq_no: fields.optional_count("gmSqNo"),
    };
    if fields.refused.is_empty() {
        Ok(result)
    } else {
        Err(LotteryError::Refused(fields.refused))
    }
}

/// Reads the values of a draw and collects the names of those that are not as expected.
struct Fields<'a> {
    draw: &'a Map<String, Value>,
    refused: Vec<&'static str>,
}

impl Fields<'_> {
    fn read<T: Default>(&mut self, name: &'static str, read: impl Fn(&Value) -> Option<T>) -> T {
        self.draw.get(name).and_then(read).unwrap_or_else(|| {
            self.refused.push(name);
            T::default()
        })
    }

    fn count<T: TryFrom<i64> + Default>(&mut self, name: &'static str) -> T {
        self.read(name, |value| read_count(value)?.try_into().ok())
    }

    fn optional_count(&mut self, name: &'static str) -> Option<i32> {
        match self.draw.get(name) {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if text.is_empty() => None,
            Some(_) => Some(self.count(name)),
        }
    }

    fn number(&mut self, name: &'static str) -> i8 {
        self.read(name, |value| {
            let number = read_count(value)?.try_into().ok()?;
            (1..=HIGHEST_NUMBER).contains(&number).then_some(number)
        })
    }

    fn date(&mut self, name: &'static str) -> String {
        self.read(name, |value| {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number::integer(number)?.to_string(),
                _ => return None,
            };
            is_date(&text).then_some(text)
        })
    }
}

/// Whether a text consists of the digits of a date. The date itself may not exist.
pub fn is_date(text: &str) -> bool {
    text.len() == DATE_LENGTH && is_digits(text)
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Reads an integer that is not negative. The lottery writes some as text.
fn read_count(value: &Value) -> Option<i64> {
    let integer = match value {
        Value::Number(number) => number::integer(number),
        Value::String(text) if is_digits(text) => number::integer(&Number::from(text.parse::<u64>().ok()?)),
        _ => None,
    };
    integer.filter(|integer| *integer >= 0)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use axum::http::HeaderMap;
    use serde_json::json;

    use super::*;
    use crate::{
        golden,
        luck::testing::{Lottery, draw},
    };

    const EPISODE: i32 = 1210;

    #[test]
    fn reads_answers_like_the_original() {
        let names = |names: Vec<&str>| json!(names.into_iter().collect::<BTreeSet<_>>());
        let texts = golden::cases(include_str!("../../tools/compare/golden/luck/lottery-answer.json")).into_iter();
        let texts = texts.map(|(input, output)| (input.as_str().unwrap().as_bytes().to_vec(), output));
        let bytes = golden::cases(include_str!("../../tools/compare/golden/luck/lottery-bytes.json")).into_iter();
        let bytes = bytes.map(|(input, output)| (serde_json::from_value(input).unwrap(), output));
        for (input, output) in texts.chain(bytes) {
            let found = match read(&input, EPISODE) {
                Ok(result) => {
                    let mut result = json!({ "result": result });
                    if let Some(result) = result["result"].as_object_mut() {
                        result.shift_remove("id");
                    }
                    result
                }
                Err(LotteryError::NoJson(_)) => json!({ "isJson": false }),
                Err(LotteryError::Refused(refused)) => json!({ "refused": names(refused) }),
                Err(error) => panic!("{error}"),
            };
            let expected = match output["refused"].as_array() {
                Some(refused) => json!({ "refused": names(refused.iter().map(|name| name.as_str().unwrap()).collect()) }),
                None => output,
            };
            assert_eq!(found, expected, "{}", String::from_utf8_lossy(&input));
        }
    }

    #[test]
    fn refuses_what_the_columns_have_no_room_for() {
        let mut large = draw(EPISODE);
        large["rnk5WnNope"] = json!(i64::from(i32::MAX) + 1);
        large["sumWnNope"] = json!(i64::from(i32::MAX) + 1);
        let answer = json!({ "data": { "list": [large] } }).to_string();
        let Err(LotteryError::Refused(refused)) = read(answer.as_bytes(), EPISODE) else {
            panic!("this is too large");
        };
        assert_eq!(refused, ["rnk5WnNope", "sumWnNope"]);
    }

    #[tokio::test]
    async fn asks_like_the_original() {
        let lottery = Lottery::start().await;
        lottery.publish(EPISODE);
        let result = fetch(&lottery.outbound(), EPISODE).await.unwrap().unwrap();
        assert_eq!(result.episode_id, EPISODE);
        let (address, headers): (String, HeaderMap) = lottery.last_request();
        assert_eq!(address, "/www.dhlottery.co.kr/lt645/selectPstLt645InfoNew.do?srchLtEpsd=1210");
        assert_eq!(headers["accept"], "application/json");
        assert_eq!(headers["user-agent"], "lotto-checker/1.0");
        assert!(fetch(&lottery.outbound(), EPISODE + 1).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn tells_failures_that_pass_from_changes() {
        let lottery = Lottery::start().await;
        for (status, body, message, is_lasting) in [
            (503, String::new(), "the status 503", false),
            (429, String::new(), "the status 429", false),
            (403, String::new(), "the status 403", true),
            (404, String::new(), "the status 404", true),
            (200, " ".repeat(MAX_ANSWER_BYTES + 1), "too large", false),
            (200, "<html>".to_owned(), "no JSON", true),
            (200, "[]".to_owned(), "another form", true),
        ] {
            lottery.answer_with(status, &body);
            let error = fetch(&lottery.outbound(), EPISODE).await.unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(error.is_lasting(), is_lasting, "{error}");
        }
        let nobody = Outbound::new(Some("http://127.0.0.1:1".parse().unwrap()));
        let error = fetch(&nobody, EPISODE).await.unwrap_err();
        assert!(!error.is_lasting() && error.to_string().contains("Connection refused"), "{error}");
        assert!(!error.to_string().contains("dhlottery.co.kr"), "{error}");
    }
}
