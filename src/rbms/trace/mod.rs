//! How runs went note by note, as the game judged them. A trace is never sent back to anybody: only the numbers that are worked out from it
//! reach a screen.

mod analysis;
mod check;
pub mod input;
mod list;
pub mod pattern;
#[allow(dead_code, reason = "bundles S11 and S12 use this")]
mod plays;
mod stored;
#[cfg(test)]
mod tests;

use serde::Serialize;

use super::{
    Account, Rbms,
    analysis::constants::{ANALYSIS_VERSION, PLAY_ANALYSIS_VERSION},
    error::{Code, RbmsError, Result},
    new_id,
};
use crate::{
    domain::Domain,
    error::{is_duplicate, retry_locked},
    heavy::{self, Lane},
    time::Timestamp,
};
use analysis::StoredTrace;
use check::{TracedScore, find_mismatch};
use input::{TraceBatch, TraceUpload};
use pattern::count;
use stored::compress;

#[allow(unused_imports, reason = "bundles S11 and S12 use these")]
pub use pattern::{PreparedPattern, StoredFeatures};
#[allow(unused_imports, reason = "bundles S11 and S12 use these")]
pub use plays::{AnalyzedPlay, AnalyzedPlays, PlaysFingerprint, RivalPlay, RivalSegment, RivalSegments, TracedPlay};

/// What the level of an answer is measured against.
const MAX_TRACES: i64 = 5000;
const MAX_BYTES: i64 = 512 * 1024 * 1024;
const NEAR_RATIO: f64 = 0.9;
/// The same with that ratio.
const NEAR_TRACES: i64 = 4500;
const NEAR_BYTES: i64 = 483_183_821;
/// How many players an administrator sees by name.
const LISTED_PLAYERS: u32 = 20;

/// How close somebody is to what they may keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Level {
    Ok,
    Near,
    Over,
}

#[derive(Debug, Serialize)]
struct Storage {
    traces: i64,
    bytes: i64,
    limit_traces: i64,
    limit_bytes: i64,
    level: Level,
}

/// Whether the trace is analyzed already.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum AnalysisState {
    Stored,
    Pending,
}

#[derive(Debug, Serialize)]
pub struct UploadedTrace {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<AnalysisState>,
    storage: Storage,
    /// Whether the trace was stored just now.
    #[serde(skip)]
    pub is_new: bool,
}

/// Whether rivals see how a player did in each part of a chart.
#[derive(Debug, Serialize)]
pub struct Sharing {
    rival_segments: bool,
    /// In milliseconds.
    updated_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct TraceUsage {
    limits: UsageLimits,
    totals: UsageTotals,
    accounts_near: i64,
    accounts_over: i64,
    top: Vec<PlayerUsage>,
    analysis: AnalysisUsage,
}

#[derive(Debug, Serialize)]
struct UsageLimits {
    traces: i64,
    bytes: i64,
    near_ratio: f64,
}

#[derive(Debug, Serialize)]
struct UsageTotals {
    users: i64,
    traces: i64,
    bytes: i64,
    stored_bytes: i64,
}

#[derive(Debug, Serialize)]
struct PlayerUsage {
    login_id: String,
    traces: i64,
    bytes: i64,
    stored_bytes: i64,
    level: Level,
}

#[derive(Debug, Serialize)]
struct AnalysisUsage {
    analysis_version: i64,
    pattern_analysis_version: i64,
    missing: i64,
    stale: i64,
}

#[derive(Debug, Serialize)]
pub struct RepeatedTraces {
    analysis_version: i64,
    pattern_analysis_version: i64,
    examined: usize,
    recomputed: usize,
    /// Those that could not be analyzed.
    skipped: Vec<String>,
    /// The last one of this batch, for the next one.
    next_after: Option<String>,
    remaining: i64,
}

impl Level {
    fn of(traces: i64, bytes: i64) -> Self {
        if traces > MAX_TRACES || bytes > MAX_BYTES {
            Self::Over
        } else if traces >= NEAR_TRACES || bytes >= NEAR_BYTES {
            Self::Near
        } else {
            Self::Ok
        }
    }
}

impl Rbms {
    /// Stores a trace of a run that the player has, unless the run has one already, whatever it says. Both have to agree about everything
    /// that the run counts.
    pub async fn store_trace(&self, account: &Account, path_hash: &str, upload: TraceUpload) -> Result<UploadedTrace> {
        let not_found = || RbmsError::from(Code::IrScoreNotFound).with_field("score_id");
        let score = self.traced_score(account, &upload.score_id).await?.ok_or_else(not_found)?;
        if let Some(id) = self.trace_of_score(account, &score.id).await? {
            return self.known_trace(account, id).await;
        }
        if let Some(mismatch) = find_mismatch(&upload, path_hash, &score) {
            return Err(mismatch.into());
        }

        let (version, notes) = (upload.version, count(upload.notes.time_us.len()));
        let sent_md5 = upload.chart.md5.clone();
        let prepare = move || compress(&upload).map(|document| (document, upload.into_trace()));
        let prepared = heavy::run(Domain::Rbms, Lane::Shared, prepare).await?;
        let (document, trace) = prepared.map_err(|error| RbmsError::internal(error.to_string()))?;
        let id = new_id("tr_");
        let md5 = score
            .chart_md5
            .as_deref()
            .or(Some(&sent_md5).filter(|md5| !md5.is_empty()).map(String::as_str));
        let inserted = retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_play_trace
                     (id, score_id, account_id, chart_sha256, chart_md5, played_at, format_version, note_count, byte_size, stored_size,
                      data, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                id,
                score.id,
                account.id,
                score.chart_sha256,
                md5,
                score.played_at,
                version,
                notes,
                count(document.text_size),
                count(document.data.len()),
                document.data,
                Timestamp::now().millis()
            )
            .execute(&self.services.database)
            .await
        });
        match inserted.await {
            Ok(_) => {}
            Err(error) if is_duplicate(&error) => {
                let id = self.trace_of_score(account, &score.id).await?;
                let id = id.ok_or_else(|| RbmsError::internal("a trace was in the way that is not there"))?;
                return self.known_trace(account, id).await;
            }
            Err(error) => return Err(error.into()),
        }
        drop(document);

        let stored = StoredTrace { trace, md5: sent_md5 };
        let analyzed = self.analyze(&id, score.chart_sha256, stored).await;
        let state = match analyzed {
            Ok(_) => AnalysisState::Stored,
            Err(failure) => {
                tracing::error!(%failure, trace_id = id, "a new trace could not be analyzed");
                AnalysisState::Pending
            }
        };
        Ok(UploadedTrace {
            storage: self.storage_of(account).await?,
            id,
            analysis: Some(state),
            is_new: true,
        })
    }

    /// The run that a trace names. That of somebody else is missing, too.
    async fn traced_score(&self, account: &Account, score_id: &str) -> Result<Option<TracedScore>> {
        let score = sqlx::query_as(
            "SELECT id, chart_sha256, chart_md5, mode, lntype, random, scratch_auto, played_at, pgreat, great, good, bad, poor, epg, lpg,
                    egr, lgr, egd, lgd, ebd, lbd, empty_poor
             FROM rbms_score WHERE id = ? AND account_id = ?",
        );
        let score = score.bind(score_id).bind(&account.id);
        Ok(score.fetch_optional(&self.services.database).await?)
    }

    async fn trace_of_score(&self, account: &Account, score_id: &str) -> Result<Option<String>> {
        let id = sqlx::query_scalar!(
            "SELECT id FROM rbms_play_trace WHERE score_id = ? AND account_id = ?",
            score_id,
            account.id
        );
        Ok(id.fetch_optional(&self.services.database).await?)
    }

    async fn known_trace(&self, account: &Account, id: String) -> Result<UploadedTrace> {
        Ok(UploadedTrace {
            id,
            analysis: None,
            storage: self.storage_of(account).await?,
            is_new: false,
        })
    }

    async fn storage_of(&self, account: &Account) -> Result<Storage> {
        let used = sqlx::query!(
            r#"SELECT COUNT(*) AS traces, CAST(COALESCE(SUM(byte_size), 0) AS SIGNED) AS "bytes!" FROM rbms_play_trace WHERE account_id = ?"#,
            account.id
        );
        let used = used.fetch_one(&self.services.database).await?;
        Ok(Storage {
            traces: used.traces,
            bytes: used.bytes,
            limit_traces: MAX_TRACES,
            limit_bytes: MAX_BYTES,
            level: Level::of(used.traces, used.bytes),
        })
    }

    /// What all players keep, for the administrators.
    pub async fn trace_usage(&self) -> Result<TraceUsage> {
        let database = &self.services.database;
        let top = sqlx::query!(
            r#"SELECT account.login_id, COUNT(*) AS traces, CAST(SUM(trace.byte_size) AS SIGNED) AS "bytes!",
                      CAST(SUM(trace.stored_size) AS SIGNED) AS "stored_bytes!"
               FROM rbms_play_trace trace JOIN rbms_account account ON account.id = trace.account_id
               GROUP BY trace.account_id, account.login_id ORDER BY SUM(trace.byte_size) DESC LIMIT ?"#,
            LISTED_PLAYERS
        );
        let top = top.fetch_all(database).await?;
        let totals = sqlx::query_as!(
            UsageTotals,
            r#"SELECT COUNT(DISTINCT account_id) AS users, COUNT(*) AS traces, CAST(COALESCE(SUM(byte_size), 0) AS SIGNED) AS "bytes!",
                      CAST(COALESCE(SUM(stored_size), 0) AS SIGNED) AS "stored_bytes!"
               FROM rbms_play_trace"#
        );
        let totals = totals.fetch_one(database).await?;
        let past = sqlx::query!(
            r#"SELECT COUNT(CASE WHEN traces >= ? OR bytes >= ? THEN 1 END) AS near,
                      COUNT(CASE WHEN traces > ? OR bytes > ? THEN 1 END) AS over_limit
               FROM (SELECT COUNT(*) AS traces, SUM(byte_size) AS bytes FROM rbms_play_trace GROUP BY account_id) player"#,
            NEAR_TRACES,
            NEAR_BYTES,
            MAX_TRACES,
            MAX_BYTES
        );
        let past = past.fetch_one(database).await?;
        let (missing, stale) = self.old_analyses().await?;
        let top = top.into_iter().map(|player| PlayerUsage {
            login_id: player.login_id,
            traces: player.traces,
            bytes: player.bytes,
            stored_bytes: player.stored_bytes,
            level: Level::of(player.traces, player.bytes),
        });
        Ok(TraceUsage {
            limits: UsageLimits {
                traces: MAX_TRACES,
                bytes: MAX_BYTES,
                near_ratio: NEAR_RATIO,
            },
            totals,
            accounts_near: past.near,
            accounts_over: past.over_limit,
            top: top.collect(),
            analysis: AnalysisUsage {
                analysis_version: PLAY_ANALYSIS_VERSION,
                pattern_analysis_version: ANALYSIS_VERSION,
                missing,
                stale,
            },
        })
    }

    /// How many traces have no analysis, and how many have one of an older version.
    async fn old_analyses(&self) -> Result<(i64, i64)> {
        let old = sqlx::query!(
            "SELECT COUNT(CASE WHEN analysis.trace_id IS NULL THEN 1 END) AS missing,
                    COUNT(CASE WHEN analysis.analysis_version < ?
                                   OR COALESCE(CAST(analysis.summary ->> '$.pattern_analysis_version' AS SIGNED), 0) < ?
                               THEN analysis.trace_id END) AS stale
             FROM rbms_play_trace trace LEFT JOIN rbms_play_analysis analysis ON analysis.trace_id = trace.id",
            PLAY_ANALYSIS_VERSION,
            ANALYSIS_VERSION
        );
        let old = old.fetch_one(&self.services.database).await?;
        Ok((old.missing, old.stale))
    }

    /// Analyzes the next traces whose analysis is missing or of an older version, one after another.
    pub async fn repeat_traces(&self, batch: &TraceBatch) -> Result<RepeatedTraces> {
        let traces = sqlx::query!(
            "SELECT trace.id, trace.account_id
             FROM rbms_play_trace trace LEFT JOIN rbms_play_analysis analysis ON analysis.trace_id = trace.id
             WHERE (analysis.trace_id IS NULL OR analysis.analysis_version < ?
                    OR COALESCE(CAST(analysis.summary ->> '$.pattern_analysis_version' AS SIGNED), 0) < ?)
                 AND (? IS NULL OR trace.id > ?)
             ORDER BY trace.id LIMIT ?",
            PLAY_ANALYSIS_VERSION,
            ANALYSIS_VERSION,
            batch.after,
            batch.after,
            batch.limit
        );
        let traces = traces.fetch_all(&self.services.database).await?;
        let mut skipped = Vec::new();
        for trace in &traces {
            if self.repeat_analysis(&trace.account_id, &trace.id).await.is_err() {
                skipped.push(trace.id.clone());
            }
        }
        let (missing, stale) = self.old_analyses().await?;
        Ok(RepeatedTraces {
            analysis_version: PLAY_ANALYSIS_VERSION,
            pattern_analysis_version: ANALYSIS_VERSION,
            examined: traces.len(),
            recomputed: traces.len() - skipped.len(),
            skipped,
            next_after: traces.last().map(|trace| trace.id.clone()),
            remaining: missing + stale,
        })
    }

    /// Nobody shares anything until they say so.
    pub async fn sharing(&self, account: &Account) -> Result<Sharing> {
        let sharing = sqlx::query!(
            r#"SELECT rival_segments AS "rival_segments: bool", updated_at FROM rbms_play_share_setting WHERE account_id = ?"#,
            account.id
        );
        let sharing = sharing.fetch_optional(&self.services.database).await?;
        Ok(Sharing {
            rival_segments: sharing.as_ref().is_some_and(|sharing| sharing.rival_segments),
            updated_at: sharing.map(|sharing| sharing.updated_at),
        })
    }

    pub async fn change_sharing(&self, account: &Account, rival_segments: bool) -> Result<Sharing> {
        let updated_at = Timestamp::now().millis();
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_play_share_setting (account_id, rival_segments, updated_at) VALUES (?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE rival_segments = new.rival_segments, updated_at = new.updated_at",
                account.id,
                rival_segments,
                updated_at
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(Sharing {
            rival_segments,
            updated_at: Some(updated_at),
        })
    }
}
