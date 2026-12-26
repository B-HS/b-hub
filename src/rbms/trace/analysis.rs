//! Works out how a run went, and stores it next to its trace. A trace is worth keeping even when that fails.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
};

use serde::Deserialize;

use super::{pattern::read_pattern, stored::to_text};
use crate::{
    domain::Domain,
    error::retry_locked,
    heavy::{self, Busy, Lane},
    rbms::{
        Rbms,
        analysis::{
            constants::{ANALYSIS_VERSION, PLAY_ANALYSIS_VERSION},
            play_metrics::TrainingSpan,
            trace_analysis::{PatternJoin, Trace, TraceFailure, TraceSummary, analyze_trace},
        },
        synthesis::Spec,
        table::decompress,
    },
    time::Timestamp,
};

/// The text of an ordinary summary has less than 100 KB. A made-up trace could have one of many megabytes, and hundreds of these are read
/// at once.
const MAX_SUMMARY_SIZE: usize = 1024 * 1024;
/// The game takes a sample every half a second, so this is almost three hours. Every drop of a gauge is described on its own, and a trace
/// that has nothing else would take hundreds of megabytes.
const MAX_ANALYZED_SAMPLES: usize = 20_000;
/// What is stored in the place of a join when the analysis failed.
const FAILED: &str = "failed";

/// Why there is no summary of a trace.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// The trace itself cannot be analyzed, so that it is not tried again until a version goes up.
    #[error("the trace is broken: {0}")]
    Broken(String),
    /// The server had no time or the database did not answer.
    #[error("the analysis has to wait: {0}")]
    Delayed(String),
}

/// A trace as it is read back from the database.
pub struct StoredTrace {
    pub trace: Trace,
    /// Finds the layout of the chart. Empty when the game did not know it.
    pub md5: String,
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        // The sentence of the database can repeat a part of what somebody sent.
        let number = crate::error::error_number(&error);
        Self::Delayed(format!("the database failed with error {number:?}"))
    }
}

impl From<Busy> for Failure {
    fn from(_: Busy) -> Self {
        Self::Delayed("there was no turn".to_owned())
    }
}

impl StoredTrace {
    pub fn read(data: &[u8]) -> io::Result<Self> {
        #[derive(Deserialize)]
        struct Named {
            chart: Chart,
        }

        #[derive(Deserialize)]
        struct Chart {
            md5: String,
        }

        let text = decompress(data)?;
        let Named { chart } = serde_json::from_slice(&text)?;
        Ok(Self {
            trace: serde_json::from_slice(&text)?,
            md5: chart.md5,
        })
    }
}

/// The text of a summary with the summary itself. What goes wrong in here must not take the request with it, because the trace is stored
/// already.
pub fn summarize(
    trace: &Trace,
    chart_sha256: &str,
    pattern: Option<&[u8]>,
    training: Option<&[TrainingSpan]>,
) -> Result<(TraceSummary, String), Failure> {
    let played = trace.gauge.series.get(trace.gauge.selected);
    if played.is_some_and(|samples| samples.len() > MAX_ANALYZED_SAMPLES) {
        return Err(Failure::Broken("the history of the gauge is too long".to_owned()));
    }
    let work = || {
        let pattern = pattern.and_then(read_pattern);
        let summary = analyze_trace(trace, chart_sha256, pattern.as_ref(), training);
        to_text(&summary, MAX_SUMMARY_SIZE).map(|text| (summary, text))
    };
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result.map_err(|error| Failure::Broken(error.to_string())),
        // The panic itself was told already.
        Err(_) => Err(Failure::Broken("the analysis panicked".to_owned())),
    }
}

const fn join_name(join: PatternJoin) -> &'static str {
    match join {
        PatternJoin::Matched => "matched",
        PatternJoin::Mismatch => "mismatch",
        PatternJoin::Unsupported => "unsupported",
        PatternJoin::Absent => "absent",
    }
}

impl Rbms {
    /// Analyzes a trace that was stored under this id, and stores the result.
    pub(super) async fn analyze(&self, trace_id: &str, chart_sha256: String, stored: StoredTrace) -> Result<TraceSummary, Failure> {
        let StoredTrace { trace, md5 } = stored;
        let pattern = if md5.is_empty() { None } else { self.pattern_data(&md5).await? };
        let training = self.training_spans(&chart_sha256).await?;
        // The layout of a chart and a made-up trace can take much memory, so only one of these runs at a time.
        let work = move || summarize(&trace, &chart_sha256, pattern.as_deref(), training.as_deref());
        let (summary, text) = heavy::run(Domain::Rbms, Lane::Large, work).await??;
        let join = join_name(summary.pattern.join);
        self.save_analysis(trace_id, &text, join, summary.pattern.md5.as_deref()).await?;
        Ok(summary)
    }

    async fn save_analysis(&self, trace_id: &str, summary: &str, join: &str, pattern_md5: Option<&str>) -> sqlx::Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_play_analysis (trace_id, analysis_version, summary, pattern_join, pattern_md5, computed_at)
                 VALUES (?, ?, ?, ?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE analysis_version = new.analysis_version, summary = new.summary,
                     pattern_join = new.pattern_join, pattern_md5 = new.pattern_md5, computed_at = new.computed_at",
                trace_id,
                PLAY_ANALYSIS_VERSION,
                summary,
                join,
                pattern_md5,
                Timestamp::now().millis()
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(())
    }

    /// The parts of a training chart, or nothing for any other chart.
    async fn training_spans(&self, chart_sha256: &str) -> sqlx::Result<Option<Vec<TrainingSpan>>> {
        let spec = sqlx::query_scalar!(
            r#"SELECT CAST(spec AS CHAR) AS "spec!: String" FROM rbms_training_chart WHERE sha256 = ? LIMIT 1"#,
            chart_sha256
        );
        let spec = spec.fetch_optional(&self.services.database).await?;
        let spec: Option<Spec> = spec.and_then(|spec| serde_json::from_str(&spec).ok());
        let sections = spec.map(|spec| spec.sections).filter(|sections| !sections.is_empty());
        let spans = sections.map(|sections| {
            let spans = sections.into_iter().map(|section| TrainingSpan {
                index: section.plan.index.into(),
                kind: <&str>::from(section.plan.kind).to_owned(),
                focus_key: section.plan.focus_key,
                from_us: section.from_us,
                to_us: section.to_us,
            });
            spans.collect()
        });
        Ok(spans)
    }

    /// Analyzes a stored trace again. One that is broken is marked, so that it is left alone until a version goes up.
    pub(super) async fn repeat_analysis(&self, account_id: &str, trace_id: &str) -> Result<TraceSummary, Failure> {
        let repeated = self.try_analysis(account_id, trace_id).await;
        if let Err(failure) = &repeated {
            tracing::error!(%failure, trace_id, "a stored trace could not be analyzed");
            if let Failure::Broken(_) = failure
                && let Err(failure) = self.mark_broken(trace_id).await
            {
                tracing::error!(%failure, trace_id, "a broken trace could not be marked");
            }
        }
        repeated
    }

    async fn try_analysis(&self, account_id: &str, trace_id: &str) -> Result<TraceSummary, Failure> {
        let row = sqlx::query!(
            "SELECT data, chart_sha256 FROM rbms_play_trace WHERE id = ? AND account_id = ?",
            trace_id,
            account_id
        );
        let Some(row) = row.fetch_optional(&self.services.database).await? else {
            return Err(Failure::Delayed("the trace is gone".to_owned()));
        };
        let read = heavy::run(Domain::Rbms, Lane::Large, move || StoredTrace::read(&row.data));
        let stored = read.await?.map_err(|error| Failure::Broken(error.to_string()))?;
        self.analyze(trace_id, row.chart_sha256, stored).await
    }

    async fn mark_broken(&self, trace_id: &str) -> Result<(), Failure> {
        let marker = to_text(&TraceFailure::CURRENT, MAX_SUMMARY_SIZE).map_err(|error| Failure::Broken(error.to_string()))?;
        Ok(self.save_analysis(trace_id, &marker, FAILED, None).await?)
    }
}

/// What the text of a stored analysis turned out to be.
pub enum Stored {
    Current(Box<TraceSummary>),
    /// It is missing or of an older version.
    Old,
    /// The analysis failed in this version, or its summary cannot be read.
    Failed,
}

impl Stored {
    pub fn read(version: Option<i32>, text: Option<&str>) -> Self {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Versions {
            analysis_version: serde_json::Value,
            pattern_analysis_version: serde_json::Value,
            failed: serde_json::Value,
        }

        let Some(text) = text.filter(|_| version.map(i64::from) == Some(PLAY_ANALYSIS_VERSION)) else {
            return Self::Old;
        };
        let versions: Versions = serde_json::from_str(text).unwrap_or_default();
        if versions.analysis_version != PLAY_ANALYSIS_VERSION || versions.pattern_analysis_version != ANALYSIS_VERSION {
            return Self::Old;
        }
        if versions.failed == true {
            return Self::Failed;
        }
        match serde_json::from_str(text) {
            Ok(summary) => Self::Current(Box::new(summary)),
            Err(error) => {
                tracing::warn!(%error, "the stored summary of a run cannot be read");
                Self::Failed
            }
        }
    }
}
