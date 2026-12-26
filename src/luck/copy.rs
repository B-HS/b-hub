//! Copies the results from the database that the site used before.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    io::Write,
    time::Duration,
};

use reqwest::{Method, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Number, Value, json};
use sqlx::{Connection, MySqlConnection, query, query_scalar};
use url::Url;

use super::{
    EPISODES,
    dhlottery::is_date,
    store::{self, Episode, LuckResult},
};
use crate::{
    config::{optional, required},
    outbound::{self, Outbound},
};

const URL_VARIABLE: &str = "LUCK_TURSO_DATABASE_URL";
const TOKEN_VARIABLE: &str = "LUCK_TURSO_AUTH_TOKEN";
/// The libSQL protocol over HTTP, which takes several statements at once.
const PIPELINE_PATH: &str = "/v2/pipeline";
const LOCAL_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];
const TIMEOUT: Duration = Duration::from_mins(1);
const MAX_ANSWER_BYTES: usize = 32 * 1024 * 1024;

/// Draws and their results are stored together, so that reading in this order finds the draw of every result.
const STATEMENTS: [&str; 2] = [
    "SELECT id, episode_id, num1, num2, num3, num4, num5, num6, bonus_num, draw_date, rank1_winners,
            rank1_prize, rank1_total_prize, rank2_winners, rank2_prize, rank2_total_prize, rank3_winners,
            rank3_prize, rank3_total_prize, rank4_winners, rank4_prize, rank4_total_prize, rank5_winners,
            rank5_prize, rank5_total_prize, total_sales, related_sales, win_type0, win_type1, win_type2,
            win_type3, total_winners, game_seq_no
     FROM lotto_results ORDER BY episode_id",
    "SELECT id, draw_date, is_drawn FROM episodes ORDER BY id",
];
const FLAG: &str = "is_drawn";

/// JavaScript, which shows the results, has no other integers beyond this.
const MAX_AMOUNT: i64 = (1 << 53) - 1;
const NUMBERS: [&str; 7] = ["num1", "num2", "num3", "num4", "num5", "num6", "bonusNum"];
const HIGHEST_NUMBER: i64 = 45;
/// How many of the values that cannot be copied are shown. All of them are counted.
const MAX_SHOWN: usize = 20;

/// The former database. It is only read.
pub struct ResultSource {
    url: Url,
    token: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    #[error("원본의 주소는 libsql 이나 https 로 시작해야 합니다")]
    Address,
    #[error("원본에 접속하지 못했습니다: {0}")]
    Unreachable(String),
    #[error("원본이 {0} 으로 답했습니다")]
    Status(StatusCode),
    #[error("원본의 답이 너무 크거나 끊겼습니다")]
    Incomplete,
    #[error("원본의 답을 읽지 못했습니다: {0}")]
    Unreadable(#[from] serde_json::Error),
    #[error("원본이 조회를 거절했습니다: {0}")]
    Refused(String),
    #[error("옮길 수 없는 값이 {0}건 있어 아무것도 바꾸지 않았습니다")]
    Invalid(usize),
    #[error("원본에 결과가 없습니다")]
    Empty,
    #[error("luck_episodes 나 luck_results 에 이미 행이 있어 아무것도 바꾸지 않았습니다")]
    NotEmpty,
    #[error("저장한 값이 원본과 달라 되돌렸습니다")]
    Different,
}

#[derive(Deserialize)]
struct PipelineAnswer {
    results: Vec<StepAnswer>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum StepAnswer {
    Ok { response: StepResponse },
    Error { error: StepError },
}

#[derive(Deserialize)]
struct StepError {
    message: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum StepResponse {
    Execute { result: Table },
    Close,
}

#[derive(Deserialize)]
struct Table {
    cols: Vec<Column>,
    rows: Vec<Vec<Cell>>,
}

#[derive(Deserialize)]
struct Column {
    name: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Cell {
    Null,
    /// Written as text, because it may be too large for JavaScript.
    Integer {
        value: String,
    },
    Float {
        value: f64,
    },
    Text {
        value: String,
    },
    Blob,
}

impl ResultSource {
    pub fn from_env() -> Result<Self, Box<dyn Error>> {
        Ok(Self::new(&required(URL_VARIABLE)?, optional(TOKEN_VARIABLE)?)?)
    }

    fn new(url: &Url, token: Option<String>) -> Result<Self, CopyError> {
        let is_local = url.host_str().is_some_and(|host| LOCAL_HOSTS.contains(&host));
        let scheme = match url.scheme() {
            "http" if is_local => "http",
            "libsql" | "https" => "https",
            _ => return Err(CopyError::Address),
        };
        let host = url.host_str().ok_or(CopyError::Address)?;
        let port = url.port().map_or_default(|port| format!(":{port}"));
        let url = format!("{scheme}://{host}{port}{PIPELINE_PATH}")
            .parse()
            .map_err(|_| CopyError::Address)?;
        Ok(Self { url, token })
    }

    async fn read(&self) -> Result<[Table; STATEMENTS.len()], CopyError> {
        let execute = STATEMENTS.map(|sql| json!({ "type": "execute", "stmt": { "sql": sql, "want_rows": true } }));
        let steps: Vec<_> = execute.into_iter().chain([json!({ "type": "close" })]).collect();
        let mut request = Outbound::new(None).request(Method::POST, self.url.clone()).timeout(TIMEOUT);
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.json(&json!({ "requests": steps })).send().await;
        let response = response.map_err(|error| CopyError::Unreachable(outbound::describe(error)))?;
        if response.status() != StatusCode::OK {
            return Err(CopyError::Status(response.status()));
        }
        let answer = outbound::read(response, MAX_ANSWER_BYTES).await.ok_or(CopyError::Incomplete)?;
        let answer: PipelineAnswer = serde_json::from_slice(&answer)?;
        let mut tables = Vec::new();
        for step in answer.results {
            match step {
                StepAnswer::Ok {
                    response: StepResponse::Execute { result },
                } => tables.push(result),
                StepAnswer::Ok {
                    response: StepResponse::Close,
                } => {}
                StepAnswer::Error { error } => return Err(CopyError::Refused(error.message)),
            }
        }
        tables.try_into().map_err(|_| CopyError::Incomplete)
    }
}

impl Table {
    /// Turns the rows into objects with the names of the columns.
    fn into_objects(self) -> Vec<Value> {
        let names: Vec<_> = self.cols.into_iter().map(|column| column.name).collect();
        let rows = self.rows.into_iter();
        rows.map(|row| {
            let values = names.iter().zip(row);
            Value::Object(values.map(|(name, cell)| (name.clone(), cell.into_value(name == FLAG))).collect())
        })
        .collect()
    }
}

impl Cell {
    /// Values that JSON does not have become `null`, which only fits where there may be nothing.
    fn into_value(self, is_flag: bool) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Integer { value } if is_flag && value == "0" => false.into(),
            Self::Integer { value } if is_flag && value == "1" => true.into(),
            // A number that is too large stays text, and is refused for it.
            Self::Integer { value } => value.parse::<i64>().map_or_else(|_| value.into(), Value::from),
            Self::Float { value } => Number::from_f64(value).map_or_else(|| value.to_string().into(), Value::Number),
            Self::Text { value } => value.into(),
            Self::Blob => json!({}),
        }
    }
}

/// Everything that is copied.
struct Contents {
    results: Vec<LuckResult>,
    /// The former site marked draws that had no result, and left out others.
    episodes: BTreeMap<i32, Episode>,
}

/// Collects what cannot be copied.
#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    /// Reads rows, and names the column of a value that does not fit.
    fn read<T: DeserializeOwned>(&mut self, table: &str, rows: Vec<Value>) -> Vec<T> {
        let mut items = Vec::new();
        for (place, row) in (1..).zip(rows) {
            match serde_path_to_error::deserialize(row) {
                Ok(item) => items.push(item),
                Err(error) => self.0.push(format!("{table} {place}번째 행: {error}")),
            }
        }
        items
    }

    fn check_results(&mut self, results: &[LuckResult]) -> Result<(), CopyError> {
        for result in results {
            let Value::Object(values) = serde_json::to_value(result)? else {
                continue;
            };
            let wrong = values
                .iter()
                .filter(|(name, value)| !fits(name, value))
                .map(|(name, value)| format!("{name}={value}"));
            let wrong: Vec<_> = wrong.collect();
            if !wrong.is_empty() {
                self.0.push(format!("lotto_results {}회: {}", result.episode_id, wrong.join(", ")));
            }
        }
        self.check_distinct("lotto_results 의 번호", results.iter().map(|result| result.id));
        self.check_distinct("lotto_results 의 회차", results.iter().map(|result| result.episode_id));
        Ok(())
    }

    fn check_episodes(&mut self, episodes: &[Episode]) {
        for episode in episodes {
            let is_dated = episode.draw_date.as_deref().is_none_or(is_date);
            if !EPISODES.contains(&episode.id) || !is_dated {
                self.0.push(format!("episodes {}회: {:?}", episode.id, episode.draw_date));
            }
        }
        self.check_distinct("episodes 의 회차", episodes.iter().map(|episode| episode.id));
    }

    fn check_distinct(&mut self, what: &str, numbers: impl Iterator<Item = i32>) {
        let mut seen = BTreeSet::new();
        self.0.extend(
            numbers
                .filter(|number| !seen.insert(*number))
                .map(|number| format!("{what} {number} 이 겹칩니다")),
        );
    }

    fn show(&self, mut output: impl Write) -> std::io::Result<()> {
        for problem in self.0.iter().take(MAX_SHOWN) {
            writeln!(output, "{problem}")?;
        }
        if self.0.len() > MAX_SHOWN {
            writeln!(output, "이 밖에 {}건", self.0.len() - MAX_SHOWN)?;
        }
        Ok(())
    }
}

fn fits(name: &str, value: &Value) -> bool {
    if name == "drawDate" {
        return value.as_str().is_some_and(is_date);
    }
    let range = match name {
        "id" => 1..=i32::MAX.into(),
        "episodeId" => (*EPISODES.start()).into()..=(*EPISODES.end()).into(),
        _ if NUMBERS.contains(&name) => 1..=HIGHEST_NUMBER,
        _ => 0..=MAX_AMOUNT,
    };
    value.is_null() || value.as_i64().is_some_and(|value| range.contains(&value))
}

impl Contents {
    fn new([results, episodes]: [Table; STATEMENTS.len()], mut output: impl Write) -> Result<Self, Box<dyn Error>> {
        let mut problems = Problems::default();
        let results: Vec<LuckResult> = problems.read("lotto_results", results.into_objects());
        let episodes: Vec<Episode> = problems.read("episodes", episodes.into_objects());
        problems.check_results(&results)?;
        problems.check_episodes(&episodes);
        if !problems.0.is_empty() {
            problems.show(&mut output)?;
            return Err(CopyError::Invalid(problems.0.len()).into());
        }
        if results.is_empty() {
            return Err(CopyError::Empty.into());
        }
        let mut contents = Self {
            results,
            episodes: episodes.into_iter().map(|episode| (episode.id, episode)).collect(),
        };
        for oddity in contents.oddities() {
            writeln!(output, "{oddity}")?;
        }
        for result in &contents.results {
            // Every result needs its draw.
            contents.episodes.entry(result.episode_id).or_insert_with(|| Episode {
                id: result.episode_id,
                draw_date: Some(result.draw_date.clone()),
                is_drawn: true,
            });
        }
        Ok(contents)
    }

    /// What the former site may have stored by mistake. It is copied as it is.
    fn oddities(&self) -> Vec<String> {
        let results: BTreeMap<_, _> = self.results.iter().map(|result| (result.episode_id, result)).collect();
        let without_result = self
            .episodes
            .values()
            .filter(|episode| episode.is_drawn && !results.contains_key(&episode.id));
        let without_result = without_result.map(|episode| format!("살펴볼 것: {}회는 추첨한 것으로 적혔는데 결과가 없습니다", episode.id));
        let different = self.results.iter().filter_map(|result| {
            let problem = match self.episodes.get(&result.episode_id) {
                None => "episodes 에 없어 새로 적습니다",
                Some(episode) if !episode.is_drawn => "episodes 에 추첨 전으로 적혀 있습니다",
                Some(episode) if episode.draw_date.as_ref() != Some(&result.draw_date) => "추첨일이 episodes 와 다릅니다",
                Some(_) => return None,
            };
            Some(format!("살펴볼 것: {}회의 결과가 있는데 {problem}", result.episode_id))
        });
        different.chain(without_result).collect()
    }

    /// Stores everything or nothing.
    async fn store(&self, connection: &mut MySqlConnection) -> Result<(), Box<dyn Error>> {
        let mut transaction = connection.begin().await?;
        for episode in self.episodes.values() {
            query!(
                "INSERT INTO luck_episodes (id, draw_date, is_drawn) VALUES (?, ?, ?)",
                episode.id,
                episode.draw_date,
                episode.is_drawn
            )
            .execute(&mut *transaction)
            .await?;
        }
        for result in &self.results {
            store::insert_result(&mut transaction, result).await?;
        }
        let mut results = store::results(&mut *transaction, *EPISODES.start(), *EPISODES.end()).await?;
        results.reverse();
        let episodes = store::episodes(&mut *transaction, u32::MAX, 0).await?;
        if results != self.results || !episodes.iter().rev().eq(self.episodes.values()) {
            transaction.rollback().await?;
            return Err(CopyError::Different.into());
        }
        Ok(transaction.commit().await?)
    }

    fn describe(&self, mut output: impl Write) -> std::io::Result<()> {
        let sum = |value: fn(&LuckResult) -> i64| self.results.iter().map(value).sum::<i64>();
        writeln!(output, "회차 {}개, 결과 {}개", self.episodes.len(), self.results.len())?;
        writeln!(
            output,
            "가장 큰 회차: {}",
            self.results.iter().map(|result| result.episode_id).max().unwrap_or_default()
        )?;
        writeln!(output, "회차의 합: {}", sum(|result| result.episode_id.into()))?;
        writeln!(output, "1등 총액의 합: {}", sum(|result| result.rank1_total_prize))?;
        writeln!(output, "판매액의 합: {}", sum(|result| result.total_sales))
    }
}

/// Copies all draws and results into empty tables, or only shows what would be copied.
pub async fn copy_results(source: &ResultSource, database_url: &str, is_check: bool, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let contents = Contents::new(source.read().await?, &mut output)?;
    let mut connection = MySqlConnection::connect(database_url).await?;
    let count = query_scalar!("SELECT (SELECT COUNT(*) FROM luck_episodes) + (SELECT COUNT(*) FROM luck_results)");
    if count.fetch_one(&mut connection).await? != Some(0) {
        return Err(CopyError::NotEmpty.into());
    }
    contents.describe(&mut output)?;
    if is_check {
        writeln!(output, "확인만 했습니다. 아무것도 바꾸지 않았습니다.")?;
    } else {
        contents.store(&mut connection).await?;
        writeln!(output, "모두 복사했고 저장한 값이 원본과 같습니다.")?;
    }
    Ok(connection.close().await?)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{Json, Router, http::HeaderMap, routing::post};
    use tokio::net::TcpListener;

    use super::*;
    use crate::{luck::testing::result, testing::TestServer};

    /// Everything that the former database was asked.
    type Requests = Arc<Mutex<Vec<(Option<String>, Value)>>>;

    fn cell(value: &Value) -> Value {
        match value {
            Value::Null => json!({ "type": "null" }),
            Value::Bool(value) => json!({ "type": "integer", "value": u8::from(*value).to_string() }),
            Value::Number(value) if value.is_f64() => json!({ "type": "float", "value": value }),
            Value::Number(value) => json!({ "type": "integer", "value": value.to_string() }),
            _ => json!({ "type": "text", "value": value }),
        }
    }

    fn step(rows: &[Value]) -> Value {
        let objects: Vec<_> = rows.iter().map(|row| row.as_object().unwrap()).collect();
        let names = objects
            .first()
            .map(|row| row.keys().map(|name| json!({ "name": name, "decltype": null })).collect::<Vec<_>>());
        let rows: Vec<Vec<_>> = objects.iter().map(|row| row.values().map(cell).collect()).collect();
        let result = json!({ "cols": names.unwrap_or_default(), "rows": rows, "affected_row_count": 0, "last_insert_rowid": null });
        json!({ "type": "ok", "response": { "type": "execute", "result": result } })
    }

    fn row(id: i32, episode: i32) -> Value {
        let LuckResult { draw_date, .. } = result(episode);
        let mut row = json!({ "id": id, "episode_id": episode });
        for name in STATEMENTS[0]
            .trim_start_matches("SELECT")
            .split("FROM")
            .next()
            .unwrap()
            .split(',')
            .skip(2)
        {
            row[name.trim()] = json!(1);
        }
        row["draw_date"] = draw_date.into();
        row["rank1_total_prize"] = json!(26_455_161_768_i64);
        row["win_type0"] = Value::Null;
        row
    }

    fn episode(id: i32, draw_date: &Value, is_drawn: bool) -> Value {
        json!({ "id": id, "draw_date": draw_date, "is_drawn": is_drawn })
    }

    async fn serve(answer: Value) -> (ResultSource, Requests) {
        let requests = Requests::default();
        let kept = requests.clone();
        let handler = async move |headers: HeaderMap, Json(body): Json<Value>| {
            let authorization = headers.get("authorization").map(|value| value.to_str().unwrap().to_owned());
            kept.lock().unwrap().push((authorization, body));
            Json(answer)
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url: Url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(axum::serve(listener, Router::new().route(PIPELINE_PATH, post(handler))).into_future());
        (ResultSource::new(&url, Some("token".to_owned())).unwrap(), requests)
    }

    async fn serve_rows(results: &[Value], episodes: &[Value]) -> (ResultSource, Requests) {
        let close = json!({ "type": "ok", "response": { "type": "close" } });
        serve(json!({ "baton": null, "base_url": null, "results": [step(results), step(episodes), close] })).await
    }

    async fn copy(server: &TestServer, source: &ResultSource, is_check: bool) -> (Result<(), String>, String) {
        let mut output = Vec::new();
        let result = copy_results(source, server.database_url.as_str(), is_check, &mut output).await;
        (result.map_err(|error| error.to_string()), String::from_utf8(output).unwrap())
    }

    #[tokio::test]
    async fn copies_everything_once() {
        let server = TestServer::start("luck_copy").await;
        let results = [row(3, 1), row(9, 2), row(7, 4)];
        let date = &json!("20260207");
        let episodes = [
            episode(1, date, true),
            episode(2, &Value::Null, false),
            episode(5, date, true),
            episode(6, date, false),
        ];
        let (source, requests) = serve_rows(&results, &episodes).await;

        let (result, output) = copy(&server, &source, true).await;
        result.unwrap();
        for line in [
            "살펴볼 것: 5회는 추첨한",
            "살펴볼 것: 2회의 결과가 있는데 episodes 에 추첨 전으로",
            "살펴볼 것: 4회의 결과가 있는데 episodes 에 없어",
            "회차 5개, 결과 3개",
            "가장 큰 회차: 4",
            "회차의 합: 7",
            "1등 총액의 합: 79365485304",
            "아무것도 바꾸지 않았습니다",
        ] {
            assert!(output.contains(line), "{line}: {output}");
        }
        assert_eq!(store::episodes(&server.database, 10, 0).await.unwrap(), []);

        copy(&server, &source, false).await.0.unwrap();
        let stored = store::results(&server.database, 1, 9999).await.unwrap();
        assert_eq!(
            stored.iter().map(|result| (result.id, result.episode_id)).collect::<Vec<_>>(),
            [(7, 4), (9, 2), (3, 1)]
        );
        assert_eq!(
            (stored[0].rank1_total_prize, stored[0].win_type0, stored[0].win_type1),
            (26_455_161_768, None, Some(1))
        );
        let stored = store::episodes(&server.database, 10, 0).await.unwrap();
        assert_eq!(
            json!(stored),
            json!([
                { "id": 6, "drawDate": "20260207", "isDrawn": false },
                { "id": 5, "drawDate": "20260207", "isDrawn": true },
                { "id": 4, "drawDate": "20260207", "isDrawn": true },
                { "id": 2, "drawDate": null, "isDrawn": false },
                { "id": 1, "drawDate": "20260207", "isDrawn": true },
            ])
        );
        // New results go on after the largest number.
        assert_eq!(
            store::save(&server.database, &super::super::testing::result(7)).await.unwrap().id,
            10
        );

        let (result, _) = copy(&server, &source, false).await;
        assert!(result.unwrap_err().contains("이미 행이 있어"));
        let (authorization, body) = requests.lock().unwrap()[0].clone();
        assert_eq!(authorization.as_deref(), Some("Bearer token"));
        let statements: Vec<_> = body["requests"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|step| step["stmt"]["sql"].as_str())
            .collect();
        assert_eq!(statements, STATEMENTS);
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_everything_that_is_worth_a_look() {
        let server = TestServer::start("luck_copy_oddities").await;
        let date = json!("20260207");
        let without_result = 2..=100;
        let episodes: Vec<_> = [episode(1, &json!("20260131"), true)]
            .into_iter()
            .chain(without_result.clone().map(|id| episode(id, &date, true)))
            .collect();
        let (source, _) = serve_rows(&[row(1, 1)], &episodes).await;
        let (result, output) = copy(&server, &source, true).await;
        result.unwrap();
        let oddities: Vec<_> = output.lines().filter(|line| line.starts_with("살펴볼 것")).collect();
        assert!(oddities[0].contains("1회의 결과가 있는데 추첨일이"), "{output}");
        assert_eq!(oddities.len(), 1 + without_result.count(), "{output}");
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_values_that_do_not_fit() {
        let server = TestServer::start("luck_copy_values").await;
        let with = |name: &str, value: Value| {
            let mut row = row(1, 1);
            row[name] = value;
            row
        };
        for (name, value) in [
            ("num1", json!(46)),
            ("num1", json!(0)),
            ("num1", json!(1000)),
            ("rank1_prize", json!(1.5)),
            ("rank1_prize", json!(9_007_199_254_740_992_i64)),
            ("rank1_prize", json!("많음")),
            ("rank1_prize", Value::Null),
            ("rank1_winners", json!(-1)),
            ("total_winners", json!(3_000_000_000_i64)),
            ("draw_date", json!("2026-02-07")),
            ("episode_id", json!(10_000)),
            ("id", json!(0)),
        ] {
            let (source, _) = serve_rows(&[with(name, value.clone())], &[]).await;
            let (result, output) = copy(&server, &source, false).await;
            assert!(result.unwrap_err().contains("옮길 수 없는 값이 1건"), "{name} {value}");
            let camel_case: String = name.split('_').next().unwrap().to_owned();
            assert!(output.contains(&camel_case), "{output}");
        }
        for (results, episodes) in [
            (vec![row(1, 1), row(1, 2)], vec![]),
            (vec![row(1, 1), row(2, 1)], vec![]),
            (vec![row(1, 1)], vec![episode(1, &json!("2026.02.07"), true)]),
            (vec![row(1, 1)], vec![json!({ "id": 1, "draw_date": null, "is_drawn": 2 })]),
        ] {
            let (source, _) = serve_rows(&results, &episodes).await;
            let (result, _) = copy(&server, &source, false).await;
            assert!(result.unwrap_err().contains("옮길 수 없는 값이 1건"), "{results:?} {episodes:?}");
        }
        let (source, _) = serve_rows(&[], &[]).await;
        assert!(copy(&server, &source, false).await.0.unwrap_err().contains("결과가 없습니다"));
        assert_eq!(store::episodes(&server.database, 10, 0).await.unwrap(), []);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_what_the_former_database_complains_about() {
        let server = TestServer::start("luck_copy_refused").await;
        let refusal = json!({ "type": "error", "error": { "message": "no such table: episodes", "code": "SQLITE_ERROR" } });
        let (source, _) = serve(json!({ "baton": null, "base_url": null, "results": [refusal] })).await;
        assert!(
            copy(&server, &source, false)
                .await
                .0
                .unwrap_err()
                .contains("no such table: episodes")
        );
        let nobody = ResultSource::new(&"http://127.0.0.1:1".parse().unwrap(), None).unwrap();
        let error = copy(&server, &nobody, false).await.0.unwrap_err();
        assert!(error.contains("Connection refused"), "{error}");
        server.stop().await;
    }

    #[test]
    fn only_sends_the_token_over_a_safe_connection() {
        let address = |url: &str| {
            ResultSource::new(&url.parse().unwrap(), None)
                .map(|source| source.url.to_string())
                .ok()
        };
        assert_eq!(
            address("libsql://db.example.test").as_deref(),
            Some("https://db.example.test/v2/pipeline")
        );
        assert_eq!(
            address("https://db.example.test/").as_deref(),
            Some("https://db.example.test/v2/pipeline")
        );
        assert_eq!(
            address("http://127.0.0.1:8080").as_deref(),
            Some("http://127.0.0.1:8080/v2/pipeline")
        );
        for refused in ["http://db.example.test", "file:local.db", "ws://127.0.0.1"] {
            assert_eq!(address(refused), None, "{refused}");
        }
    }
}
