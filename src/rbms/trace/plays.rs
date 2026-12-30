//! The analyzed runs that the features for players read. A summary only leaves the server as what one of them makes of it.

use std::collections::HashMap;

use sqlx::{FromRow, MySql, QueryBuilder};

use super::analysis::{Failure, Stored};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    rbms::{
        Rbms,
        analysis::{gauge::RunEnd, trace_analysis::TraceSummary},
        error::Result,
        room::ListPlace,
    },
    sql::push_list,
};

/// How many runs one read analyzes again. The rest is counted, and an administrator can catch up with it.
const MAX_REPEATED: usize = 10;
/// How much text of summaries one read takes. Three hundred runs with ten thousand notes each have less.
const MAX_TEXT_SIZE: usize = 24 * 1024 * 1024;
/// How many summaries one query fetches. Nothing is fetched for the runs after those that were too much.
const SUMMARIES_AT_ONCE: usize = 10;

const SELECT: &str = "
    SELECT trace.id AS trace_id, trace.score_id, trace.chart_sha256, trace.chart_md5, trace.played_at, score.clear, score.ex_score,
           CAST(CASE WHEN score.max_ex_score > 0 THEN score.max_ex_score ELSE score.notes * 2 END AS SIGNED) AS max_ex_score,
           score.minbp, score.gauge, score.random, score.scratch_auto, score.judge_rate, score.assist, score.autoplay, score.auto_offset,
           score.constant, score.green_number,
           EXISTS (SELECT 1 FROM rbms_training_chart training
                   WHERE training.account_id = trace.account_id AND training.sha256 = trace.chart_sha256) AS is_training
    FROM rbms_play_trace trace
    JOIN rbms_score score ON score.id = trace.score_id
    WHERE trace.account_id = ";

/// A run with its result, the way it was played, and its summary.
#[derive(Clone, Debug)]
pub struct AnalyzedPlay {
    pub play: TracedPlay,
    pub summary: TraceSummary,
}

#[derive(Clone, Debug, FromRow)]
pub struct TracedPlay {
    pub trace_id: String,
    pub score_id: String,
    pub chart_sha256: String,
    pub chart_md5: Option<String>,
    /// In milliseconds.
    pub played_at: i64,
    /// The id of the lamp.
    pub clear: i8,
    pub ex_score: i32,
    pub max_ex_score: i64,
    pub minbp: i32,
    /// The id of the gauge.
    pub gauge: i8,
    pub random: String,
    pub scratch_auto: bool,
    pub judge_rate: i32,
    pub assist: i32,
    pub autoplay: bool,
    pub auto_offset: bool,
    pub constant: bool,
    pub green_number: Option<i32>,
    /// Whether the chart is one of the training charts of the player.
    pub is_training: bool,
}

/// The runs that a read found. They take much memory, so they keep their place until they are dropped. Whoever needs two lists lets go of
/// the first one before.
pub struct AnalyzedPlays {
    pub plays: Vec<AnalyzedPlay>,
    /// How many were left out because their analysis is of an older version. The next read may have more of them.
    pub stale: usize,
    /// How many were left out because the summaries of the later ones are so large. The next read leaves them out again.
    pub oversized: usize,
    /// How many were analyzed again for this, which changes the fingerprint.
    pub repeated: usize,
    /// How many cannot be analyzed.
    pub failed: usize,
    pub place: Option<ListPlace>,
}

/// What a rival shows of their best run on a chart.
#[derive(Clone, Debug, PartialEq)]
pub enum RivalSegments {
    /// The two are not rivals of each other, or the rival has not agreed.
    Hidden,
    /// The rival has no analyzed run there.
    Missing,
    Shown(Box<RivalPlay>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RivalPlay {
    pub score_id: String,
    pub played_at: i64,
    pub ex_score: i32,
    pub clear: i8,
    pub random: String,
    pub scratch_auto: bool,
    pub lntype: i64,
    pub run_end: RunEnd,
    pub segments: Vec<RivalSegment>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RivalSegment {
    pub id: String,
    pub chart_notes: i64,
    pub notes: i64,
    pub ex_score: i64,
    pub bp: i64,
}

/// What a profile of the runs since some time depends on. As long as none of these changes, neither does the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaysFingerprint {
    pub analyses: i64,
    pub latest_computed_at: Option<i64>,
    pub latest_played_at: Option<i64>,
    pub training_charts: i64,
}

#[derive(FromRow)]
struct AnalysisRow {
    trace_id: String,
    analysis_version: i32,
    summary: String,
}

/// A run with its analysis, unless that is missing.
type PlayRow = (TracedPlay, Option<AnalysisRow>);

fn read((play, analysis): PlayRow) -> (TracedPlay, Stored) {
    let version = analysis.as_ref().map(|analysis| analysis.analysis_version);
    let stored = Stored::read(version, analysis.as_ref().map(|analysis| analysis.summary.as_str()));
    (play, stored)
}

fn select(account_id: &str) -> QueryBuilder<MySql> {
    let mut query = QueryBuilder::new(SELECT);
    query.push_bind(account_id.to_owned());
    query
}

impl Rbms {
    /// Reads the runs of a query, and then their summaries. What comes after too much text is only counted.
    async fn read_plays(&self, mut query: QueryBuilder<MySql>) -> Result<(Vec<PlayRow>, usize)> {
        let plays: Vec<TracedPlay> = query.build_query_as().fetch_all(&self.services.database).await?;
        let (count, mut kept, mut size) = (plays.len(), Vec::new(), 0);
        let mut plays = plays.into_iter().peekable();
        while plays.peek().is_some() {
            let some: Vec<_> = plays.by_ref().take(SUMMARIES_AT_ONCE).collect();
            let mut analyses = self.analyses_of(&some).await?;
            for play in some {
                let analysis = analyses.remove(&play.trace_id);
                size += analysis.as_ref().map_or(0, |analysis| analysis.summary.len());
                if size > MAX_TEXT_SIZE {
                    let left_out = count - kept.len();
                    return Ok((kept, left_out));
                }
                kept.push((play, analysis));
            }
        }
        Ok((kept, 0))
    }

    async fn analyses_of(&self, plays: &[TracedPlay]) -> Result<HashMap<String, AnalysisRow>> {
        let mut query = QueryBuilder::new(
            "SELECT trace_id, analysis_version, CAST(summary AS CHAR) AS summary FROM rbms_play_analysis WHERE trace_id IN ",
        );
        push_list(&mut query, plays.iter().map(|play| play.trace_id.as_str()));
        let analyses: Vec<AnalysisRow> = query.build_query_as().fetch_all(&self.services.database).await?;
        Ok(analyses.into_iter().map(|analysis| (analysis.trace_id.clone(), analysis)).collect())
    }

    /// Takes the summaries that are current, and analyzes the first ones of the others again.
    async fn analyzed(&self, account_id: &str, query: QueryBuilder<MySql>, place: Option<ListPlace>) -> Result<AnalyzedPlays> {
        let (rows, oversized) = self.read_plays(query).await?;
        let mut found = AnalyzedPlays {
            plays: Vec::new(),
            stale: 0,
            oversized,
            repeated: 0,
            failed: 0,
            place,
        };
        if rows.is_empty() {
            return Ok(found);
        }
        let work = move || rows.into_iter().map(read).collect::<Vec<_>>();
        for (play, stored) in heavy::run(Domain::Rbms, Lane::Shared, work).await? {
            let summary = match stored {
                Stored::Current(summary) => *summary,
                Stored::Failed => {
                    found.failed += 1;
                    continue;
                }
                Stored::Old if found.repeated == MAX_REPEATED => {
                    found.stale += 1;
                    continue;
                }
                Stored::Old => {
                    found.repeated += 1;
                    match self.repeat_analysis(account_id, &play.trace_id).await {
                        Ok(summary) => summary,
                        Err(Failure::Broken(_)) => {
                            found.failed += 1;
                            continue;
                        }
                        Err(Failure::Delayed(_)) => {
                            found.stale += 1;
                            continue;
                        }
                    }
                }
            };
            found.plays.push(AnalyzedPlay { play, summary });
        }
        Ok(found)
    }

    /// The latest runs of a player, without those that the game played.
    pub async fn recent_plays(&self, account_id: &str, limit: u32) -> Result<AnalyzedPlays> {
        let place = self.room.plays(account_id).await?;
        let mut query = select(account_id);
        query.push(" AND score.autoplay = FALSE ORDER BY trace.played_at DESC, trace.id DESC LIMIT ");
        query.push_bind(limit);
        self.analyzed(account_id, query, Some(place)).await
    }

    /// The runs of a player since then, in milliseconds, that were taken apart note by note. The latest one comes first, and at most this
    /// many are looked at.
    pub async fn plays_since(&self, account_id: &str, since: i64, limit: u32) -> Result<AnalyzedPlays> {
        let place = self.room.plays(account_id).await?;
        self.plays_since_in(place, account_id, since, limit).await
    }

    /// The same for whoever has the place already.
    pub async fn plays_since_in(&self, place: ListPlace, account_id: &str, since: i64, limit: u32) -> Result<AnalyzedPlays> {
        let mut query = select(account_id);
        query.push(" AND trace.played_at >= ").push_bind(since);
        query.push(" AND score.autoplay = FALSE ORDER BY trace.played_at DESC, trace.id DESC LIMIT ");
        query.push_bind(limit);
        let mut found = self.analyzed(account_id, query, Some(place)).await?;
        found.plays.retain(|play| play.summary.metrics.is_some());
        Ok(found)
    }

    /// The runs of a player that belong to these scores, in no order. A score without a trace is missing.
    pub async fn plays_of_scores(&self, account_id: &str, score_ids: &[&str]) -> Result<AnalyzedPlays> {
        let place = self.room.plays(account_id).await?;
        if score_ids.is_empty() {
            return Ok(AnalyzedPlays {
                plays: Vec::new(),
                stale: 0,
                oversized: 0,
                repeated: 0,
                failed: 0,
                place: None,
            });
        }
        let mut query = select(account_id);
        query.push(" AND trace.score_id IN ");
        push_list(&mut query, score_ids.iter().copied());
        self.analyzed(account_id, query, Some(place)).await
    }

    /// The run of a player that belongs to a score.
    pub async fn play_of_score(&self, account_id: &str, score_id: &str) -> Result<Option<AnalyzedPlay>> {
        let mut query = select(account_id);
        query.push(" AND trace.score_id = ").push_bind(score_id.to_owned());
        Ok(self.analyzed(account_id, query, None).await?.plays.pop())
    }

    /// The run of a player on a chart with the highest score, and of several the latest one. It can leave out the one that it is compared
    /// with.
    pub async fn best_play(
        &self,
        account_id: &str,
        chart_sha256: &str,
        is_scratch_auto: bool,
        except_score_id: Option<&str>,
    ) -> Result<Option<AnalyzedPlay>> {
        let best = sqlx::query_scalar!(
            "SELECT trace.id FROM rbms_play_trace trace JOIN rbms_score score ON score.id = trace.score_id
             WHERE trace.chart_sha256 = ? AND trace.account_id = ? AND score.scratch_auto = ? AND score.autoplay = FALSE
                 AND (? IS NULL OR trace.score_id <> ?)
             ORDER BY score.ex_score DESC, trace.played_at DESC, trace.id DESC LIMIT 1",
            chart_sha256,
            account_id,
            is_scratch_auto,
            except_score_id,
            except_score_id
        );
        let Some(trace_id) = best.fetch_optional(&self.services.database).await? else {
            return Ok(None);
        };
        let mut query = select(account_id);
        query.push(" AND trace.id = ").push_bind(trace_id);
        Ok(self.analyzed(account_id, query, None).await?.plays.pop())
    }

    /// How a rival did in each part of a chart. Both have to be rivals of each other, because anybody can add a rival without asking, and
    /// the rival has to agree. Nothing else about the run of the rival is shown.
    pub async fn rival_segments(
        &self,
        account_id: &str,
        rival_id: &str,
        chart_sha256: &str,
        is_scratch_auto: bool,
    ) -> Result<RivalSegments> {
        let is_shown = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM rbms_rival WHERE account_id = ? AND rival_account_id = ?)
                   AND EXISTS (SELECT 1 FROM rbms_rival WHERE account_id = ? AND rival_account_id = ?)
                   AND EXISTS (SELECT 1 FROM rbms_play_share_setting WHERE account_id = ? AND rival_segments = TRUE) AS "is_shown!: bool""#,
            account_id,
            rival_id,
            rival_id,
            account_id,
            rival_id
        );
        if !is_shown.fetch_one(&self.services.database).await? {
            return Ok(RivalSegments::Hidden);
        }
        let best = self.best_play(rival_id, chart_sha256, is_scratch_auto, None).await?;
        let Some(AnalyzedPlay { play, summary }) = best else {
            return Ok(RivalSegments::Missing);
        };
        let Some(metrics) = summary.metrics else {
            return Ok(RivalSegments::Missing);
        };
        let segments = metrics.segments.into_iter().map(|segment| RivalSegment {
            id: segment.id,
            chart_notes: segment.chart_notes,
            notes: segment.notes,
            ex_score: segment.ex_score,
            bp: segment.bp,
        });
        Ok(RivalSegments::Shown(Box::new(RivalPlay {
            score_id: play.score_id,
            played_at: play.played_at,
            ex_score: play.ex_score,
            clear: play.clear,
            random: summary.random,
            scratch_auto: summary.scratch_auto,
            lntype: summary.lntype,
            run_end: summary.run_end,
            segments: segments.collect(),
        })))
    }

    /// Tells whether the runs of a player since then, in milliseconds, are still the same.
    pub async fn plays_fingerprint(&self, account_id: &str, since: i64) -> Result<PlaysFingerprint> {
        let fingerprint = sqlx::query_as!(
            PlaysFingerprint,
            "SELECT COUNT(analysis.trace_id) AS analyses, MAX(analysis.computed_at) AS latest_computed_at,
                    MAX(trace.played_at) AS latest_played_at,
                    (SELECT COUNT(*) FROM rbms_training_chart WHERE account_id = ?) AS `training_charts!`
             FROM rbms_play_trace trace
             JOIN rbms_score score ON score.id = trace.score_id
             LEFT JOIN rbms_play_analysis analysis ON analysis.trace_id = trace.id
             WHERE trace.account_id = ? AND trace.played_at >= ? AND score.autoplay = FALSE",
            account_id,
            account_id,
            since
        );
        Ok(fingerprint.fetch_one(&self.services.database).await?)
    }

    /// How many traces of runs on a chart a player has.
    pub async fn trace_count(&self, account_id: &str, chart_sha256: &str) -> Result<i64> {
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rbms_play_trace WHERE account_id = ? AND chart_sha256 = ?",
            account_id,
            chart_sha256
        );
        Ok(count.fetch_one(&self.services.database).await?)
    }
}
