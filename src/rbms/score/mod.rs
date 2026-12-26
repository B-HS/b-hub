//! The results that players send, and the lists of the best ones.

pub mod best;
pub mod input;
pub mod play;
pub mod policy;
pub mod record;
#[cfg(test)]
pub mod tests;
pub mod value;

use serde::Serialize;
use sqlx::types::Json;

use self::{
    best::{BestKey, Candidate, Standing},
    input::ScoreSubmission,
    play::assist_grade,
    policy::{BuildTrust, Flag, Verdict, chart_shape, find_contradiction, is_scratch_auto},
};
use super::{
    API_VERSION, Account, Rbms,
    chart::{ChartHashes, KnownChart, SeenChart},
    error::{Code, RbmsError, Result},
    new_id,
};
use crate::{
    error::{is_duplicate, retry_locked},
    javascript::{number::round, text::prefix},
    time::Timestamp,
};

/// The clock of a player may be ahead of this one by five minutes.
const FUTURE_TOLERANCE_MILLIS: i64 = 5 * 60 * 1000;
/// Runs of a player on a chart that ended in the same second are the same run, sent again.
const SAME_RUN_MILLIS: i64 = 1000;
const MAX_USER_AGENT_LENGTH: usize = 255;
/// The game counts what it had already sent by this sentence.
pub const DUPLICATE_MESSAGE: &str = "duplicate submission ignored";

/// Where something was sent from, for the record of all submissions.
#[derive(Clone, Copy, Debug)]
pub struct Sender<'a> {
    pub address: &'a str,
    pub user_agent: Option<&'a str>,
}

/// What the game is told about a run that it sent.
#[derive(Debug, Serialize)]
pub struct Submitted {
    pub accepted: bool,
    pub rank: Option<i64>,
    pub previous_best: Option<i32>,
    pub message: String,
    pub ranked: bool,
    pub flags: Vec<Flag>,
    pub is_new_best: bool,
    pub score_id: String,
    /// Whether the run was stored just now.
    #[serde(skip)]
    pub is_new: bool,
}

/// A run that is stored already.
struct StoredRun {
    id: String,
    clear: i8,
    gauge: i8,
    ex_score: i32,
    minbp: i32,
    max_combo: i32,
    ranked: bool,
    scratch_auto: bool,
}

/// What the server has worked out about a new run.
struct Assessment {
    standing: Standing,
    is_scratch_auto: bool,
    verdict: Verdict,
}

/// The first and the last instant of the second in which a run ended.
fn same_run(played_at: i64) -> (i64, i64) {
    let from = played_at.div_euclid(SAME_RUN_MILLIS) * SAME_RUN_MILLIS;
    (from, from + SAME_RUN_MILLIS - 1)
}

/// Takes the number that was sent, or works it out if none was.
pub fn claimed_or(claimed: i32, derived: i64) -> i32 {
    if claimed > 0 {
        claimed
    } else {
        i32::try_from(derived).unwrap_or(i32::MAX)
    }
}

impl Assessment {
    fn of(input: &ScoreSubmission, trust: BuildTrust, is_build_required: bool) -> Self {
        let judgements = input.judge.judgements();
        let (options, clear) = (&input.options, input.clear.id());
        Self {
            standing: Standing {
                clear,
                assist_grade: assist_grade(clear, options.gauge.id()),
                ex_score: claimed_or(input.ex_score.get(), judgements.ex_score()),
                minbp: claimed_or(input.minbp.get(), judgements.minbp()),
            },
            is_scratch_auto: is_scratch_auto(options.scratch_auto, &options.assist),
            verdict: Verdict::of_score(options, input.rule.as_str(), trust, is_build_required),
        }
    }
}

impl Rbms {
    /// Refuses a run that cannot be stored. The first reason in this order is told.
    pub async fn check_score(&self, account: &Account, input: &ScoreSubmission) -> Result<()> {
        if input.api_version != i64::from(API_VERSION) {
            return Err(Code::IrApiVersionUnsupported.into());
        }
        if input.player.id != account.login_id {
            return Err(Code::Forbidden.into());
        }
        check_time(input.played_at)?;
        if !input.chart.0.sha256.is_complete() {
            return Err(RbmsError::from(Code::ValidationError).with_field("chart.sha256"));
        }
        self.refuse_blocked(ChartHashes {
            md5: Some(input.chart.0.md5.as_str()),
            sha256: Some(input.chart.0.sha256.as_str()),
        })
        .await?;
        if let Some(contradiction) = find_contradiction(input) {
            return Err(contradiction);
        }
        self.check_build(input.client_build_sha256.as_ref().map(value::Hex::as_str))
    }

    /// Refuses a run without a build if the server asks for one.
    pub fn check_build(&self, build: Option<&str>) -> Result<()> {
        if self.config.is_build_hash_required && build.unwrap_or_default().is_empty() {
            Err(RbmsError::from(Code::ValidationError).with_field("client_build_sha256"))
        } else {
            Ok(())
        }
    }

    /// Stores a run that was [checked](Self::check_score), and the chart if nobody has played it before.
    pub async fn submit_score(&self, account: &Account, input: ScoreSubmission, sender: Sender<'_>) -> Result<Submitted> {
        let (mode, notes) = chart_shape(input.mode.as_str(), input.total_notes.get(), &input.options.assist);
        let chart = self
            .ensure_chart(SeenChart {
                sha256: input.chart.0.sha256.as_str(),
                md5: Some(input.chart.0.md5.as_str()).filter(|md5| !md5.is_empty()),
                title: input.chart.0.title.as_str(),
                artist: input.chart.0.artist.as_str(),
                level: input.chart.0.level,
                mode,
                notes,
                lntype: input.options.lntype,
            })
            .await?;
        let build = input.client_build_sha256.as_ref().map(value::Hex::as_str);
        let trust = self.build_trust(build).await?;
        let assessment = Assessment::of(&input, trust, self.config.is_build_hash_required);

        if let Some(run) = self.find_same_run(account, &chart, input.played_at).await? {
            return self.repeat(account, &chart, run, assessment.verdict).await;
        }
        let key = BestKey {
            chart_sha256: &chart.sha256,
            account_id: &account.id,
            is_scratch_auto: assessment.is_scratch_auto,
        };
        let previous = self.best_of(key).await?;
        let id = new_id("sc_");
        let (played_at, max_combo) = (input.played_at, input.max_combo.get());
        let (build, platform) = (
            build.map(str::to_owned),
            input.client_platform.as_ref().map(|platform| platform.as_str().to_owned()),
        );
        match self.insert_score(&id, account, &chart, input, &assessment).await {
            Ok(()) => {}
            // The same run has arrived a moment ago, and is stored by now.
            Err(error) if is_duplicate(&error) => {
                let run = self.find_same_run(account, &chart, played_at).await?.ok_or(error)?;
                return self.repeat(account, &chart, run, assessment.verdict).await;
            }
            Err(error) => return Err(error.into()),
        }

        let Assessment { standing, verdict, .. } = assessment;
        let is_better = previous.is_none_or(|previous| standing.is_better_than(&previous));
        let candidate = Candidate {
            score_id: &id,
            standing,
            max_combo,
        };
        let is_new_best = verdict.is_ranked && is_better && self.improve_best(key, candidate).await?;
        if verdict.is_ranked {
            // Also a run that is not the best one can have the most points on its chart.
            self.forget_rank_points();
        }
        let rank = if verdict.is_ranked {
            Some(self.rank_of(&chart.sha256, &standing, key.is_scratch_auto, None).await?)
        } else {
            None
        };
        let audit = Audit {
            score_id: Some(&id),
            build: build.as_deref(),
            platform: platform.as_deref(),
            is_ranked: verdict.is_ranked,
            flags: &verdict.flags,
        };
        self.record_submission(account, sender, audit).await;
        Ok(Submitted {
            accepted: true,
            rank,
            previous_best: previous.map(|previous| previous.ex_score),
            message: verdict.message(),
            ranked: verdict.is_ranked,
            flags: verdict.flags,
            is_new_best,
            score_id: id,
            is_new: true,
        })
    }

    async fn find_same_run(&self, account: &Account, chart: &KnownChart, played_at: i64) -> Result<Option<StoredRun>> {
        let (from, to) = same_run(played_at);
        let run = sqlx::query_as!(
            StoredRun,
            r#"SELECT id, clear, gauge, ex_score, minbp, max_combo, ranked AS "ranked: bool", scratch_auto AS "scratch_auto: bool"
               FROM rbms_score WHERE account_id = ? AND chart_sha256 = ? AND played_at BETWEEN ? AND ?
               ORDER BY played_at LIMIT 1"#,
            account.id,
            chart.sha256,
            from,
            to
        );
        Ok(run.fetch_optional(&self.services.database).await?)
    }

    /// Answers for a run that is stored already. Whoever stored it may not have come to the best results, so that is made up for. The
    /// flags are those of the body that came now.
    async fn repeat(&self, account: &Account, chart: &KnownChart, run: StoredRun, verdict: Verdict) -> Result<Submitted> {
        let standing = Standing {
            clear: run.clear,
            assist_grade: assist_grade(run.clear, run.gauge),
            ex_score: run.ex_score,
            minbp: run.minbp,
        };
        let mut rank = None;
        if run.ranked {
            let key = BestKey {
                chart_sha256: &chart.sha256,
                account_id: &account.id,
                is_scratch_auto: run.scratch_auto,
            };
            let candidate = Candidate {
                score_id: &run.id,
                standing,
                max_combo: run.max_combo,
            };
            self.improve_best(key, candidate).await?;
            self.forget_rank_points();
            rank = Some(self.rank_of(&chart.sha256, &standing, run.scratch_auto, None).await?);
        }
        Ok(Submitted {
            accepted: true,
            rank,
            previous_best: None,
            message: DUPLICATE_MESSAGE.to_owned(),
            ranked: verdict.is_ranked,
            flags: verdict.flags,
            is_new_best: false,
            score_id: run.id,
            is_new: false,
        })
    }

    #[allow(clippy::too_many_lines, reason = "every column has a line of its own")]
    async fn insert_score(
        &self,
        id: &str,
        account: &Account,
        chart: &KnownChart,
        input: ScoreSubmission,
        assessment: &Assessment,
    ) -> sqlx::Result<()> {
        let Assessment {
            standing,
            is_scratch_auto,
            verdict,
        } = assessment;
        let (judge, options, extra) = (&input.judge, &input.options, input.extra.into_json());
        #[allow(clippy::cast_possible_truncation, reason = "only numbers in range are converted")]
        let green_number = Some(round(options.green_number))
            .filter(|number| (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(number))
            .map(|number| number as i32);
        let assist = i32::try_from(options.assist.len()).unwrap_or(i32::MAX);
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_score
                     (id, account_id, chart_sha256, chart_md5, mode, lntype, clear,
                      epg, lpg, egr, lgr, egd, lgd, ebd, lbd, epr, lpr, ems, lms,
                      pgreat, great, good, bad, poor, miss, fast, slow, combobreak, empty_poor, avgjudge,
                      ex_score, max_ex_score, max_combo, notes, passnotes, minbp, gauge_value, gauge,
                      `option`, random, random_p2, scratch_left, scratch_auto, seed, hispeed, constant, green_number, lift, lane_cover,
                      assist, judge_rate, offset_ms, auto_offset, total_override, autoplay, input_device,
                      judge_algorithm, rule, skin, client, client_build_sha256, client_platform,
                      ranked, flags, replay_id, played_at, extra)
                 VALUES (?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?, ?,
                         ?, ?, ?, ?, ?)",
                id,
                account.id,
                chart.sha256,
                chart.md5,
                input.mode.as_str(),
                options.lntype,
                standing.clear,
                judge.epg,
                judge.lpg,
                judge.egr,
                judge.lgr,
                judge.egd,
                judge.lgd,
                judge.ebd,
                judge.lbd,
                judge.epr,
                judge.lpr,
                judge.ems,
                judge.lms,
                judge.pgreat,
                judge.great,
                judge.good,
                judge.bad,
                judge.poor,
                judge.miss,
                judge.fast,
                judge.slow,
                judge.combobreak,
                judge.empty_poor,
                judge.avgjudge,
                standing.ex_score,
                input.max_ex_score,
                input.max_combo,
                input.total_notes,
                input.passnotes,
                standing.minbp,
                input.gauge_value,
                options.gauge.id(),
                options.option,
                <&str>::from(options.random),
                options.random_p2.map(<&str>::from),
                options.scratch_left,
                is_scratch_auto,
                input.seed.0,
                options.hispeed,
                options.constant,
                green_number,
                options.lift,
                options.lane_cover,
                assist,
                options.judge_rate,
                options.offset_ms,
                options.auto_offset,
                options.total_override,
                options.autoplay,
                options.input_device.as_str(),
                input.judge_algorithm.as_str(),
                input.rule.as_str(),
                input.skin.as_str(),
                input.client.as_str(),
                input.client_build_sha256.as_ref().map(value::Hex::as_str),
                input.client_platform.as_ref().map(value::Cut::as_str),
                verdict.is_ranked,
                Json(&verdict.flags),
                input.replay_id,
                input.played_at,
                extra
            )
            .execute(&self.services.database)
            .await
        })
        .await
        .map(drop)
    }

    /// Writes down that something was refused.
    pub async fn record_refusal(&self, account: &Account, sender: Sender<'_>) {
        self.record_submission(account, sender, Audit::default()).await;
    }

    /// Writes down what was sent. Whether this works makes no difference to the player.
    pub async fn record_submission(&self, account: &Account, sender: Sender<'_>, audit: Audit<'_>) {
        let recorded = sqlx::query!(
            "INSERT INTO rbms_submission_audit
                 (id, score_id, account_id, client_build_sha256, client_platform, ip, user_agent, accepted, ranked, flags)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            new_id("au_"),
            audit.score_id,
            account.id,
            audit.build,
            audit.platform,
            sender.address,
            sender.user_agent.map(|agent| prefix(agent, MAX_USER_AGENT_LENGTH)),
            audit.score_id.is_some(),
            audit.is_ranked,
            Json(audit.flags)
        );
        if let Err(error) = recorded.execute(&self.services.database).await {
            tracing::warn!(number = crate::error::error_number(&error), "a submission was not written down");
        }
    }
}

/// What to write down about a submission. One without a score was refused.
#[derive(Clone, Copy, Debug, Default)]
pub struct Audit<'a> {
    pub score_id: Option<&'a str>,
    pub build: Option<&'a str>,
    pub platform: Option<&'a str>,
    pub is_ranked: bool,
    pub flags: &'a [Flag],
}

/// Refuses a run from the future.
pub fn check_time(played_at: i64) -> Result<()> {
    if played_at - Timestamp::now().millis() > FUTURE_TOLERANCE_MILLIS {
        Err(RbmsError::from(Code::ValidationError).with_field("played_at"))
    } else {
        Ok(())
    }
}
