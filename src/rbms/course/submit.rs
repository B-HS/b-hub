//! Storing what somebody played.

use axum::http::{HeaderMap, header::USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::types::Json;

use super::{
    input::{CourseSubmission, StagePlay},
    play::{BuildTrust, ClearLamp, GaugeType, ScoreFlag, Standing, assist_grade, flags, is_scratch_auto, message},
};
use crate::{
    error::retry_locked,
    extract::ForwardedFor,
    javascript::{json, text},
    rbms::{Account, Rbms, error::Result, new_id},
    time::Timestamp,
};

/// The game counts what it had already sent by this sentence.
const DUPLICATE: &str = "duplicate submission ignored";
const MAX_USER_AGENT_LENGTH: usize = 255;

/// How one chart of a stored run was played, and which chart the game said it was.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StoredStage {
    #[serde(flatten)]
    pub play: StagePlay,
    pub md5: String,
    pub sha256: String,
}

/// A stored run, with everything that decides whether it earns a dan.
#[derive(Clone, Debug)]
pub struct CourseRun {
    pub id: String,
    /// Nothing for somebody who was not signed in.
    pub account_id: Option<String>,
    pub course_hash: String,
    pub clear: ClearLamp,
    pub is_ranked: bool,
    pub is_scratch_auto: bool,
    pub flags: Vec<ScoreFlag>,
    /// Whether it would have been ranked without assistance. Nothing for runs from before the server wrote this down.
    pub is_ranked_without_assist: Option<bool>,
    pub gauge: Option<GaugeType>,
    pub course_gauge: Option<String>,
    pub gauge_value: f64,
    pub stages: Option<Vec<StoredStage>>,
    pub played_at: i64,
}

/// What the game is told about a run that it sent.
#[derive(Debug, Serialize)]
pub struct Submitted {
    accepted: bool,
    rank: Option<i64>,
    previous_best: Option<i64>,
    message: String,
    ranked: bool,
    flags: Vec<ScoreFlag>,
    is_new_best: bool,
    score_id: String,
}

/// Who sent a run, for the records.
pub struct Sender<'a> {
    account_id: &'a str,
    address: String,
    user_agent: Option<String>,
}

/// What an administrator can look up about a run.
struct AuditedRun<'a> {
    id: &'a str,
    submission: &'a CourseSubmission,
    is_ranked: bool,
    flags: &'a [ScoreFlag],
}

/// The best result of an account on a course.
struct Best<'a> {
    course_hash: &'a str,
    account_id: &'a str,
    is_scratch_auto: bool,
    score_id: &'a str,
    standing: Standing,
    max_combo: i64,
}

impl<'a> Sender<'a> {
    pub fn new(account: &'a Account, client: &ForwardedFor, headers: &HeaderMap) -> Self {
        let user_agent = headers
            .get(USER_AGENT)
            .map(|agent| String::from_utf8_lossy(agent.as_bytes()).into_owned());
        Self {
            account_id: &account.id,
            address: client.address().to_owned(),
            user_agent: user_agent.map(|agent| text::prefix(&agent, MAX_USER_AGENT_LENGTH).to_owned()),
        }
    }
}

/// The flags that were stored with a run. Those that this server does not know are left out.
pub fn stored_flags(extra: Option<&Value>) -> Vec<ScoreFlag> {
    let flags = extra.and_then(|extra| extra.get("flags")).and_then(Value::as_array);
    let flags = flags.into_iter().flatten().filter_map(|flag| flag.as_str()?.parse().ok());
    flags.collect()
}

pub fn stored_ranked_without_assist(extra: Option<&Value>) -> Option<bool> {
    extra?.get("ranked_without_assist")?.as_bool()
}

fn stored_stages(submission: &CourseSubmission) -> Option<Vec<StoredStage>> {
    let charts = submission.charts.iter().cloned().map(Some).chain(std::iter::repeat(None));
    let stages = submission.stages.iter().zip(charts).map(|(play, chart)| {
        let chart = chart.unwrap_or_default();
        StoredStage {
            play: *play,
            md5: chart.md5,
            sha256: chart.sha256,
        }
    });
    Some(stages.collect()).filter(|stages: &Vec<_>| !stages.is_empty())
}

/// What the game added on its own, with what the server found out.
pub fn extra(submission: &CourseSubmission, flags: &[ScoreFlag], is_ranked_without_assist: bool) -> String {
    let mut extra: Map<String, Value> = submission.extra.clone();
    if !flags.is_empty() {
        let names = flags.iter().map(|flag| Value::from(<&str>::from(*flag)));
        extra.insert("flags".to_owned(), names.collect());
        extra.insert("scratch_auto".to_owned(), submission.scratch_auto.into());
        extra.insert("assist".to_owned(), submission.assist.clone().into());
        if flags.contains(&ScoreFlag::Assist) {
            extra.insert("ranked_without_assist".to_owned(), is_ranked_without_assist.into());
        }
    }
    json::to_string(&Value::Object(extra))
}

impl CourseRun {
    /// Works out what the server makes of a run that was not stored before.
    pub fn new(id: String, account_id: &str, submission: &CourseSubmission, trust: BuildTrust, is_build_hash_required: bool) -> Self {
        let flags = flags(submission.scratch_auto, &submission.assist, &submission.rule, trust);
        let is_blocked = CourseSubmission::is_blocked_by_build(trust, is_build_hash_required);
        let blocks = |flag: &ScoreFlag| flag.blocks_rank();
        Self {
            id,
            account_id: Some(account_id.to_owned()),
            course_hash: submission.course_hash.clone(),
            clear: submission.clear,
            is_ranked: !is_blocked && !flags.iter().any(blocks),
            is_scratch_auto: is_scratch_auto(submission.scratch_auto, &submission.assist),
            is_ranked_without_assist: Some(!is_blocked && !flags.iter().filter(|flag| **flag != ScoreFlag::Assist).any(blocks)),
            flags,
            gauge: submission.gauge,
            course_gauge: submission.course_gauge.map(|gauge| <&str>::from(gauge).to_owned()),
            gauge_value: submission.gauge_value,
            stages: stored_stages(submission),
            played_at: submission.played_at,
        }
    }
}

/// What a run counts for. A game that sends no points or mistakes leaves them to the server.
pub fn standing(submission: &CourseSubmission) -> Standing {
    let or_derived = |sent: i64, derived: i64| if sent > 0 { sent } else { derived };
    Standing {
        clear: submission.clear.id(),
        assist_grade: assist_grade(submission.clear, submission.gauge),
        ex_score: or_derived(submission.ex_score.0, submission.judge.ex_score()),
        minbp: or_derived(submission.minbp.0, submission.judge.minbp()),
    }
}

impl Rbms {
    /// Stores a run, unless the same one is there already. Returns whether it is new, and what the game is told. The game sends a run
    /// again when it did not get an answer, so what could not be finished the last time is finished then.
    pub async fn submit_course(&self, account: &Account, submission: &CourseSubmission, sender: &Sender<'_>) -> Result<(bool, Submitted)> {
        let trust = self.course_build_trust(submission.build_hash()).await?;
        let is_required = self.config.is_build_hash_required;
        let run = CourseRun::new(new_id("cs_"), &account.id, submission, trust, is_required);
        let stored = self.resubmit_course(account, submission, &run).await?;
        let is_new = stored.is_none();
        let (run, answer) = if let Some(stored) = stored {
            stored
        } else {
            let answer = self.store_course_run(account, submission, &run).await?;
            let audited = AuditedRun {
                id: &run.id,
                submission,
                is_ranked: run.is_ranked,
                flags: &run.flags,
            };
            self.audit_course(sender, Some(audited)).await;
            (run, answer)
        };
        if let Err(error) = self.award_dan(&run).await {
            tracing::error!(?error, "a dan could not be awarded");
        }
        Ok((is_new, answer))
    }

    async fn store_course_run(&self, account: &Account, submission: &CourseSubmission, run: &CourseRun) -> Result<Submitted> {
        let standing = standing(submission);
        let previous = sqlx::query!(
            "SELECT clear, assist_grade, ex_score, minbp FROM rbms_course_best WHERE course_hash = ? AND account_id = ? AND scratch_auto = ?",
            submission.course_hash,
            account.id,
            run.is_scratch_auto
        );
        let previous = previous.fetch_optional(&self.services.database).await?.map(|best| Standing {
            clear: best.clear,
            assist_grade: best.assist_grade,
            ex_score: best.ex_score.into(),
            minbp: best.minbp.into(),
        });
        retry_locked(|| self.insert_course_run(submission, run, &standing)).await?;
        let is_better = run.is_ranked && previous.is_none_or(|previous| standing.beats(&previous));
        let best = Best {
            course_hash: &submission.course_hash,
            account_id: &account.id,
            is_scratch_auto: run.is_scratch_auto,
            score_id: &run.id,
            standing,
            max_combo: submission.max_combo.0,
        };
        let is_new_best = is_better && retry_locked(|| self.improve_course_best(&best)).await?;
        Ok(Submitted {
            accepted: true,
            rank: self.course_rank_if(run.is_ranked, &best).await?,
            previous_best: previous.map(|previous| previous.ex_score),
            message: message(run.is_ranked, &run.flags),
            ranked: run.is_ranked,
            flags: run.flags.clone(),
            is_new_best,
            score_id: run.id.clone(),
        })
    }

    /// Answers a run that was stored before. Its rank is that of what is stored, while the flags are those of what was sent now.
    async fn resubmit_course(
        &self,
        account: &Account,
        submission: &CourseSubmission,
        sent: &CourseRun,
    ) -> Result<Option<(CourseRun, Submitted)>> {
        let row = sqlx::query!(
            r#"SELECT id, clear, ex_score, minbp, max_combo, ranked AS "ranked: bool", scratch_auto AS "scratch_auto: bool", gauge, course_gauge,
                      gauge_value, stages AS "stages: Json<Vec<StoredStage>>", played_at, extra
               FROM rbms_course_score WHERE account_id = ? AND course_hash = ? AND played_at = ?"#,
            account.id,
            submission.course_hash,
            submission.played_at
        );
        let Some(row) = row.fetch_optional(&self.services.database).await? else {
            return Ok(None);
        };
        let (clear, gauge) = (ClearLamp::from_id(row.clear), row.gauge.map(GaugeType::from_id));
        let stored = CourseRun {
            id: row.id,
            account_id: Some(account.id.clone()),
            course_hash: submission.course_hash.clone(),
            clear,
            is_ranked: row.ranked,
            is_scratch_auto: row.scratch_auto,
            flags: stored_flags(row.extra.as_ref()),
            is_ranked_without_assist: stored_ranked_without_assist(row.extra.as_ref()),
            gauge,
            course_gauge: row.course_gauge,
            gauge_value: row.gauge_value.into(),
            stages: row.stages.map(|Json(stages)| stages),
            played_at: row.played_at,
        };
        let best = Best {
            course_hash: &submission.course_hash,
            account_id: &account.id,
            is_scratch_auto: stored.is_scratch_auto,
            score_id: &stored.id,
            standing: Standing {
                clear: row.clear,
                assist_grade: assist_grade(clear, gauge),
                ex_score: row.ex_score.into(),
                minbp: row.minbp.into(),
            },
            max_combo: row.max_combo.into(),
        };
        if stored.is_ranked {
            retry_locked(|| self.improve_course_best(&best)).await?;
        }
        let answer = Submitted {
            accepted: true,
            rank: self.course_rank_if(stored.is_ranked, &best).await?,
            previous_best: None,
            message: DUPLICATE.to_owned(),
            ranked: sent.is_ranked,
            flags: sent.flags.clone(),
            is_new_best: false,
            score_id: stored.id.clone(),
        };
        Ok(Some((stored, answer)))
    }

    async fn insert_course_run(&self, submission: &CourseSubmission, run: &CourseRun, standing: &Standing) -> sqlx::Result<()> {
        let judge = &submission.judge;
        let is_ranked_without_assist = run.is_ranked_without_assist.unwrap_or_default();
        sqlx::query!(
            "INSERT INTO rbms_course_score (id, account_id, course_hash, clear, epg, lpg, egr, lgr, egd, lgd, ebd, lbd, epr, lpr, ems, lms,
                 pgreat, great, good, bad, poor, miss, fast, slow, combobreak, empty_poor, ex_score, max_ex_score, max_combo, gauge_value,
                 minbp, trophy, scratch_auto, ranked, played_at, gauge, course_gauge, stages, extra)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            run.id,
            run.account_id,
            run.course_hash,
            standing.clear,
            judge.epg.0,
            judge.lpg.0,
            judge.egr.0,
            judge.lgr.0,
            judge.egd.0,
            judge.lgd.0,
            judge.ebd.0,
            judge.lbd.0,
            judge.epr.0,
            judge.lpr.0,
            judge.ems.0,
            judge.lms.0,
            judge.pgreat.0,
            judge.great.0,
            judge.good.0,
            judge.bad.0,
            judge.poor.0,
            judge.miss.0,
            judge.fast.0,
            judge.slow.0,
            judge.combobreak.0,
            judge.empty_poor.0,
            standing.ex_score,
            submission.max_ex_score.0,
            submission.max_combo.0,
            submission.gauge_value,
            standing.minbp,
            submission.trophy,
            run.is_scratch_auto,
            run.is_ranked,
            run.played_at,
            run.gauge.map(GaugeType::id),
            run.course_gauge,
            run.stages.as_ref().map(Json),
            extra(submission, &run.flags, is_ranked_without_assist)
        )
        .execute(&self.services.database)
        .await?;
        Ok(())
    }

    /// Makes a run the best one if it is, whatever order two runs arrive in, and tells whether it did. Both statements lead to the same
    /// when they are repeated. In a transaction, the lock of the first one would make others wait for each other.
    async fn improve_course_best(&self, best: &Best<'_>) -> sqlx::Result<bool> {
        let database = &self.services.database;
        let Standing {
            clear,
            assist_grade,
            ex_score,
            minbp,
        } = best.standing;
        let inserted = sqlx::query!(
            "INSERT IGNORE INTO rbms_course_best
                 (course_hash, account_id, scratch_auto, course_score_id, clear, assist_grade, ex_score, minbp, max_combo)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            best.course_hash,
            best.account_id,
            best.is_scratch_auto,
            best.score_id,
            clear,
            assist_grade,
            ex_score,
            minbp,
            best.max_combo
        );
        if inserted.execute(database).await?.rows_affected() > 0 {
            return Ok(true);
        }
        let replaced = sqlx::query!(
            "UPDATE rbms_course_best
             SET course_score_id = ?, clear = ?, assist_grade = ?, ex_score = ?, minbp = ?, max_combo = ?, updated_at = ?
             WHERE course_hash = ? AND account_id = ? AND scratch_auto = ? AND (?, ?, ?, ?) > (clear, assist_grade, ex_score, -minbp)",
            best.score_id,
            clear,
            assist_grade,
            ex_score,
            minbp,
            best.max_combo,
            Timestamp::now(),
            best.course_hash,
            best.account_id,
            best.is_scratch_auto,
            clear,
            assist_grade,
            ex_score,
            -minbp
        );
        Ok(replaced.execute(database).await?.rows_affected() > 0)
    }

    async fn course_rank_if(&self, is_ranked: bool, best: &Best<'_>) -> Result<Option<i64>> {
        if is_ranked {
            self.course_rank(best.course_hash, &best.standing, best.is_scratch_auto)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    }

    async fn course_build_trust(&self, hash: Option<&str>) -> Result<BuildTrust> {
        let Some(hash) = hash else {
            return Ok(BuildTrust::Unknown);
        };
        let build = sqlx::query_scalar!(r#"SELECT trusted AS "trusted: bool" FROM rbms_client_build WHERE sha256 = ?"#, hash);
        Ok(match build.fetch_optional(&self.services.database).await? {
            None => BuildTrust::Unknown,
            Some(true) => BuildTrust::Trusted,
            Some(false) => BuildTrust::Untrusted,
        })
    }

    /// Writes down that somebody sent something that was refused.
    pub async fn audit_refused_course(&self, sender: &Sender<'_>) {
        self.audit_course(sender, None).await;
    }

    /// Writes down who sent a run, or that what they sent was refused. The run counts even if this fails.
    async fn audit_course(&self, sender: &Sender<'_>, run: Option<AuditedRun<'_>>) {
        let submission = run.as_ref().map(|run| run.submission);
        let flags = run.as_ref().map_or(&[][..], |run| run.flags);
        let audited = sqlx::query!(
            "INSERT INTO rbms_submission_audit
                 (id, score_id, account_id, client_build_sha256, client_platform, ip, user_agent, accepted, ranked, flags)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            new_id("au_"),
            run.as_ref().map(|run| run.id),
            sender.account_id,
            submission.and_then(|submission| submission.client_build_sha256.as_deref()),
            submission.and_then(|submission| submission.client_platform.as_deref()),
            sender.address,
            sender.user_agent,
            run.is_some(),
            run.as_ref().is_some_and(|run| run.is_ranked),
            Json(flags)
        );
        if let Err(error) = audited.execute(&self.services.database).await {
            tracing::warn!(
                number = crate::error::error_number(&error),
                "a submission could not be written down"
            );
        }
    }
}
