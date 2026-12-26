//! What players pressed and when, so that others can watch it.

use axum::body::Bytes;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlExecutor};

use super::{
    API_VERSION, Account, Rbms,
    chart::ChartHashes,
    error::{Code, RbmsError, Result},
    new_id,
    score::{
        input::{ChartId, check_length, check_replay_id, first_version},
        play::{Arrangement, Gauge},
        record::PlayerRef,
        value::{Count, Cut, Object, Seed, Unstored, deserialize_objects, deserialize_text_integer},
    },
};
use crate::{error::retry_locked, extract::Reason, javascript::number::deserialize_integer, time::Timestamp};

const HASH_LENGTH: usize = 64;
const DEFAULT_LIMIT: u32 = 50;
/// What the replays of a player may take.
const MAX_REPLAYS: i64 = 20_000;
const MAX_BYTES: i64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewReplay {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    #[allow(dead_code, reason = "only its form is checked")]
    api_version: i64,
    #[serde(default)]
    format: Cut<32>,
    chart: Option<Object<ChartId>>,
    /// The run that the replay belongs to. It is stored even if the player has no such run.
    #[garde(custom(check_replay_id))]
    score_id: Option<String>,
    #[serde(default)]
    mode: Cut<16>,
    random: Option<Arrangement>,
    random_p2: Option<Arrangement>,
    seed: Option<Seed>,
    #[serde(default, deserialize_with = "deserialize_integer")]
    lntype: i32,
    #[serde(default, deserialize_with = "deserialize_integer")]
    offset_ms: i32,
    #[serde(default, deserialize_with = "deserialize_integer")]
    judge_rate: i32,
    #[serde(default)]
    scratch_auto: bool,
    #[serde(default)]
    constant: bool,
    gauge: Option<Gauge>,
    #[garde(custom(check_build))]
    client_build_sha256: Option<String>,
    #[serde(deserialize_with = "deserialize_objects")]
    events: Vec<ReplayEvent>,
    event_count: Option<Count>,
    #[serde(default, deserialize_with = "crate::javascript::number::deserialize_optional_integer")]
    #[garde(inner(range(min = 0)))]
    duration_us: Option<i64>,
    size: Option<Count>,
    #[serde(default)]
    #[allow(dead_code, reason = "only its form is checked")]
    extra: Unstored,
}

/// A key that was pressed or let go. Replays are stored as a list of these, with the fields in this order.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
struct ReplayEvent {
    /// In microseconds. What happened before the chart began is below zero.
    #[serde(deserialize_with = "deserialize_integer")]
    t_us: i64,
    #[serde(deserialize_with = "deserialize_integer")]
    lane: u64,
    press: bool,
}

/// A replay whose events are ready to be stored.
pub struct PreparedReplay {
    input: NewReplay,
    events: String,
    event_count: i32,
    duration_us: i64,
}

/// Which replays of a chart to list.
#[derive(Debug, Deserialize, Validate)]
pub struct ReplayQuery {
    #[garde(length(min = 1))]
    pub player: Option<String>,
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 200))]
    pub limit: u32,
}

#[derive(Debug, Serialize)]
pub struct UploadedReplay {
    id: String,
    url: String,
    event_count: i32,
    /// Whether the replay was stored just now.
    #[serde(skip)]
    pub is_new: bool,
}

/// A replay in a list, without its events.
#[derive(Debug, Serialize)]
pub struct ReplaySummary {
    id: String,
    url: String,
    player: PlayerRef,
    player_name: String,
    chart_sha256: String,
    score_id: Option<String>,
    format: String,
    mode: String,
    seed: i64,
    lntype: i32,
    event_count: i32,
    duration_us: i64,
    size: i32,
    client_build_sha256: Option<String>,
    created_at: i64,
}

/// What comes before the events of a replay.
#[derive(Serialize)]
struct ReplayHead {
    api_version: u32,
    id: String,
    format: String,
    chart: ReplayChart,
    score_id: Option<String>,
    mode: String,
    random: String,
    random_p2: Option<String>,
    seed: i64,
    lntype: i32,
    offset_ms: i32,
    judge_rate: i32,
    scratch_auto: bool,
    constant: bool,
    gauge: Gauge,
    client_build_sha256: Option<String>,
}

/// What comes after them.
#[derive(Serialize)]
struct ReplayTail {
    event_count: i32,
    duration_us: i64,
    size: i32,
    extra: NoExtra,
}

#[derive(Serialize)]
struct ReplayChart {
    md5: String,
    sha256: String,
}

/// The game expects the field, but nothing is stored for it.
#[derive(Serialize)]
struct NoExtra {}

#[derive(FromRow)]
struct StoredReplay {
    id: String,
    chart_sha256: String,
    md5: Option<String>,
    score_id: Option<String>,
    format: String,
    mode: String,
    random: String,
    random_p2: Option<String>,
    seed: i64,
    lntype: i32,
    offset_ms: i32,
    judge_rate: i32,
    scratch_auto: bool,
    constant: bool,
    gauge: i8,
    client_build_sha256: Option<String>,
    event_count: i32,
    duration_us: i64,
    size: i32,
    data: Option<String>,
}

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_build(hash: &Option<String>, (): &()) -> garde::Result {
    check_length(hash.as_deref(), HASH_LENGTH)?;
    if hash
        .as_deref()
        .is_some_and(|hash| crate::javascript::text::length(hash) < HASH_LENGTH)
    {
        return Err(Reason::TooShort.with_limit(HASH_LENGTH));
    }
    Ok(())
}

fn url_of(id: &str) -> String {
    format!("/api/replays/{id}")
}

impl NewReplay {
    /// Writes the events the way they are stored.
    pub fn prepare(mut self) -> Result<PreparedReplay> {
        let events = std::mem::take(&mut self.events);
        let times = || events.iter().map(|event| event.t_us);
        let measured = times().max().unwrap_or_default() - times().min().unwrap_or_default();
        let count = i64::try_from(events.len()).unwrap_or(i64::MAX);
        let text = serde_json::to_string(&events).map_err(|error| RbmsError::internal(error.to_string()))?;
        Ok(PreparedReplay {
            event_count: self.event_count.unwrap_or_else(|| Count::from(count)).get(),
            duration_us: self.duration_us.unwrap_or(measured),
            events: text,
            input: self,
        })
    }
}

impl StoredReplay {
    /// Writes the whole answer. The events can take megabytes and are stored the way they are sent, so nobody reads them here.
    fn into_json(self) -> Result<Vec<u8>> {
        let write_error = |error: serde_json::Error| RbmsError::internal(error.to_string());
        let events = self.data.as_deref().filter(|data| data.starts_with('[')).unwrap_or("[]");
        let tail = serde_json::to_string(&ReplayTail {
            event_count: self.event_count,
            duration_us: self.duration_us,
            size: self.size,
            extra: NoExtra {},
        })
        .map_err(write_error)?;
        let head = serde_json::to_string(&ReplayHead {
            api_version: API_VERSION,
            id: self.id,
            format: self.format,
            chart: ReplayChart {
                md5: self.md5.unwrap_or_default(),
                sha256: self.chart_sha256,
            },
            score_id: self.score_id,
            mode: self.mode,
            random: self.random,
            random_p2: self.random_p2,
            seed: self.seed,
            lntype: self.lntype,
            offset_ms: self.offset_ms,
            judge_rate: self.judge_rate,
            scratch_auto: self.scratch_auto,
            constant: self.constant,
            gauge: Gauge::from_id(self.gauge),
            client_build_sha256: self.client_build_sha256,
        })
        .map_err(write_error)?;
        // Both are objects, and the braces between them make way for the events.
        let (head, tail) = (head.trim_end_matches('}'), tail.trim_start_matches('{'));
        Ok([head, ",\"events\":", events, ",", tail].concat().into_bytes())
    }
}

/// The replay that a run of the player has already.
async fn replay_of_score(database: impl MySqlExecutor<'_>, account: &Account, score_id: &str) -> sqlx::Result<Option<UploadedReplay>> {
    let replay = sqlx::query!(
        "SELECT replay.id, replay.event_count FROM rbms_score score JOIN rbms_replay replay ON replay.id = score.replay_id
         WHERE score.id = ? AND score.account_id = ?",
        score_id,
        account.id
    );
    let replay = replay.fetch_optional(database).await?;
    Ok(replay.map(|replay| UploadedReplay {
        url: url_of(&replay.id),
        id: replay.id,
        event_count: replay.event_count,
        is_new: false,
    }))
}

impl Rbms {
    /// Finds the chart that a replay is of. A SHA-256 in the path is taken as it is, and an MD5 that nobody knows can be made up for by
    /// a chart in the body.
    async fn chart_of_replay(&self, hash: &str, input: &NewReplay) -> Result<String> {
        let hashes = ChartHashes::of(hash);
        if let Some(sha256) = hashes.sha256 {
            return Ok(sha256.to_owned());
        }
        if let Some(chart) = self.find_chart(hashes).await? {
            return Ok(chart.sha256);
        }
        let named = input.chart.as_ref().map(|Object(chart)| ChartHashes {
            md5: None,
            sha256: ChartHashes::of(chart.sha256.as_str()).sha256,
        });
        let chart = self.find_chart(named.unwrap_or_default()).await?;
        chart.map(|chart| chart.sha256).ok_or_else(|| Code::IrChartNotFound.into())
    }

    /// Stores a replay of a chart, unless the run that it belongs to has one already.
    pub async fn store_replay(&self, account: &Account, hash: &str, replay: PreparedReplay) -> Result<UploadedReplay> {
        let PreparedReplay {
            input,
            events,
            event_count,
            duration_us,
        } = replay;
        let chart_sha256 = self.chart_of_replay(hash, &input).await?;
        self.refuse_blocked(ChartHashes {
            md5: input.chart.as_ref().map(|Object(chart)| chart.md5.as_str()),
            sha256: Some(&chart_sha256),
        })
        .await?;
        let score_id = input.score_id.as_deref().filter(|id| !id.is_empty());
        if let Some(score_id) = score_id
            && let Some(linked) = replay_of_score(&self.services.database, account, score_id).await?
        {
            return Ok(linked);
        }
        // Everything in the events is ASCII, so bytes are characters.
        let bytes = i64::try_from(events.len()).unwrap_or(i64::MAX);
        self.check_quota(account, bytes).await?;

        let id = new_id("rp_");
        let size = input.size.unwrap_or_default().max(bytes.into());
        let linked = retry_locked(async || {
            let mut transaction = self.services.database.begin().await?;
            if let Some(score_id) = score_id {
                // Of two uploads for the same run, the later one waits here and then finds the replay of the other.
                let replay_id = sqlx::query_scalar!(
                    "SELECT replay_id FROM rbms_score WHERE id = ? AND account_id = ? FOR UPDATE",
                    score_id,
                    account.id
                );
                let replay_id = replay_id.fetch_optional(&mut *transaction).await?.flatten();
                if replay_id.is_some()
                    && let Some(linked) = replay_of_score(&mut *transaction, account, score_id).await?
                {
                    return Ok(Some(linked));
                }
            }
            sqlx::query!(
                "INSERT INTO rbms_replay
                     (id, account_id, chart_sha256, score_id, format, mode, random, random_p2, seed, lntype, offset_ms, judge_rate,
                      scratch_auto, constant, gauge, client_build_sha256, event_count, duration_us, size, data)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                id,
                account.id,
                chart_sha256,
                input.score_id,
                input.format.as_str(),
                input.mode.as_str(),
                <&str>::from(input.random.unwrap_or_default()),
                input.random_p2.map(<&str>::from),
                input.seed.unwrap_or_default().0,
                input.lntype,
                input.offset_ms,
                input.judge_rate,
                input.scratch_auto,
                input.constant,
                input.gauge.map_or(0, Gauge::id),
                input.client_build_sha256,
                event_count,
                duration_us,
                size,
                events
            )
            .execute(&mut *transaction)
            .await?;
            if let Some(score_id) = score_id {
                sqlx::query!(
                    "UPDATE rbms_score SET replay_id = ? WHERE id = ? AND account_id = ?",
                    id,
                    score_id,
                    account.id
                )
                .execute(&mut *transaction)
                .await?;
            }
            transaction.commit().await?;
            Ok(None)
        })
        .await?;
        if let Some(linked) = linked {
            return Ok(linked);
        }
        Ok(UploadedReplay {
            url: url_of(&id),
            id,
            event_count,
            is_new: true,
        })
    }

    async fn check_quota(&self, account: &Account, bytes: i64) -> Result<()> {
        let used = sqlx::query!(
            r#"SELECT COUNT(*) AS replays, CAST(COALESCE(SUM(size), 0) AS SIGNED) AS "bytes!" FROM rbms_replay WHERE account_id = ?"#,
            account.id
        );
        let used = used.fetch_one(&self.services.database).await?;
        if used.replays >= MAX_REPLAYS || used.bytes + bytes > MAX_BYTES {
            Err(Code::IrPayloadTooLarge.into())
        } else {
            Ok(())
        }
    }

    /// Lists the replays of a chart, or only those of a player. The latest comes first.
    pub async fn replays(&self, chart_sha256: &str, account_id: Option<&str>, limit: u32) -> Result<Vec<ReplaySummary>> {
        let replays = sqlx::query!(
            r#"SELECT replay.id, account.login_id AS "login_id?", account.name AS "name?", replay.chart_sha256, replay.score_id, replay.format,
                      replay.mode, replay.seed, replay.lntype, replay.event_count, replay.duration_us, replay.size,
                      replay.client_build_sha256, replay.created_at AS "created_at: Timestamp"
               FROM rbms_replay replay LEFT JOIN rbms_account account ON account.id = replay.account_id
               WHERE replay.chart_sha256 = ? AND (? IS NULL OR replay.account_id = ?)
               ORDER BY replay.created_at DESC LIMIT ?"#,
            chart_sha256,
            account_id,
            account_id,
            limit
        );
        let replays = replays.fetch_all(&self.services.database).await?.into_iter();
        Ok(replays
            .map(|replay| ReplaySummary {
                url: url_of(&replay.id),
                id: replay.id,
                player: PlayerRef {
                    id: replay.login_id.unwrap_or_default(),
                },
                player_name: replay.name.unwrap_or_default(),
                chart_sha256: replay.chart_sha256,
                score_id: replay.score_id,
                format: replay.format,
                mode: replay.mode,
                seed: replay.seed,
                lntype: replay.lntype,
                event_count: replay.event_count,
                duration_us: replay.duration_us,
                size: replay.size,
                client_build_sha256: replay.client_build_sha256,
                created_at: replay.created_at.millis(),
            })
            .collect())
    }

    /// Writes a replay with its events as JSON, which can take megabytes. It keeps its place until it was sent.
    pub async fn replay_json(&self, id: &str) -> Result<Bytes> {
        let place = self.room.answer().await?;
        let replay = sqlx::query_as!(
            StoredReplay,
            r#"SELECT replay.id, replay.chart_sha256, chart.md5, replay.score_id, replay.format, replay.mode, replay.random,
                      replay.random_p2, replay.seed, replay.lntype, replay.offset_ms, replay.judge_rate,
                      replay.scratch_auto AS "scratch_auto: bool", replay.constant AS "constant: bool", replay.gauge,
                      replay.client_build_sha256, replay.event_count, replay.duration_us, replay.size, replay.data
               FROM rbms_replay replay LEFT JOIN rbms_chart chart ON chart.sha256 = replay.chart_sha256 WHERE replay.id = ?"#,
            id
        );
        let replay = replay
            .fetch_optional(&self.services.database)
            .await?
            .ok_or(Code::IrReplayNotFound)?;
        replay.into_json().map(|json| place.hold(json))
    }
}
