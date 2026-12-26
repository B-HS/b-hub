//! Storing what somebody played.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;

use super::input::{CourseSubmission, StagePlay};
use crate::{
    error::retry_locked,
    rbms::{
        Account, Rbms,
        error::Result,
        new_id,
        score::{
            Audit, DUPLICATE_MESSAGE, Sender, Submitted,
            best::Standing,
            claimed_or,
            play::{Gauge, Lamp, assist_grade},
            policy::{BuildTrust, Flag, Verdict, is_scratch_auto},
            value::Cut,
        },
    },
    time::Timestamp,
};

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
    pub clear: Lamp,
    pub is_ranked: bool,
    pub is_scratch_auto: bool,
    pub flags: Vec<Flag>,
    /// Whether it would have been ranked without assistance. Nothing for runs from before the server wrote this down.
    pub is_ranked_without_assist: Option<bool>,
    pub gauge: Option<Gauge>,
    pub course_gauge: Option<String>,
    pub gauge_value: f64,
    pub stages: Option<Vec<StoredStage>>,
    pub played_at: i64,
}

/// The best result of an account on a course.
struct Best<'a> {
    course_hash: &'a str,
    account_id: &'a str,
    is_scratch_auto: bool,
    score_id: &'a str,
    standing: Standing,
    max_combo: i32,
}

/// The flags that were stored with a run. Those that this server does not know are left out.
pub fn stored_flags(extra: Option<&Value>) -> Vec<Flag> {
    let flags = extra.and_then(|extra| extra.get("flags")).and_then(Value::as_array);
    let flags = flags.into_iter().flatten().filter_map(|flag| Flag::deserialize(flag).ok());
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

/// What the game added on its own, with what the server found out. Takes it out of the submission, because it can be large.
pub fn take_extra(submission: &mut CourseSubmission, run: &CourseRun) -> String {
    let mut extra = std::mem::take(&mut submission.extra);
    if !run.flags.is_empty() {
        let names = run.flags.iter().map(|flag| serde_json::json!(flag));
        extra.add("flags", names.collect::<Value>());
        extra.add("scratch_auto", submission.scratch_auto);
        extra.add("assist", submission.assist.clone());
        if run.flags.contains(&Flag::Assist) {
            extra.add("ranked_without_assist", run.is_ranked_without_assist.unwrap_or_default());
        }
    }
    extra.into_json()
}

impl CourseRun {
    /// Works out what the server makes of a run that was not stored before.
    pub fn new(id: String, account_id: &str, submission: &CourseSubmission, trust: BuildTrust, is_build_hash_required: bool) -> Self {
        let (scratch_auto, assist) = (submission.scratch_auto, &submission.assist);
        let Verdict { is_ranked, flags } =
            Verdict::of_course(scratch_auto, assist, submission.rule.as_str(), trust, is_build_hash_required);
        let without_assist = flags.iter().copied().filter(|flag| *flag != Flag::Assist).collect();
        Self {
            id,
            account_id: Some(account_id.to_owned()),
            course_hash: submission.course_hash.clone(),
            clear: submission.clear,
            is_ranked,
            is_scratch_auto: is_scratch_auto(scratch_auto, assist),
            is_ranked_without_assist: Some(Verdict::of(without_assist, trust, is_build_hash_required).is_ranked),
            flags,
            gauge: submission.gauge,
            course_gauge: submission.course_gauge.map(|gauge| <&str>::from(gauge).to_owned()),
            gauge_value: submission.gauge_value,
            stages: stored_stages(submission),
            played_at: submission.played_at,
        }
    }

    fn verdict(&self) -> Verdict {
        Verdict {
            is_ranked: self.is_ranked,
            flags: self.flags.clone(),
        }
    }
}

/// What a run counts for. A game that sends no points or mistakes leaves them to the server.
pub fn standing(submission: &CourseSubmission) -> Standing {
    let judgements = submission.judge.judgements();
    Standing {
        clear: submission.clear.id(),
        assist_grade: grade(submission.clear.id(), submission.gauge),
        ex_score: claimed_or(submission.ex_score.get(), judgements.ex_score()),
        minbp: claimed_or(submission.minbp.get(), judgements.minbp()),
    }
}

/// Older versions of the game do not tell the gauge.
fn grade(clear: i8, gauge: Option<Gauge>) -> i8 {
    gauge.map_or(0, |gauge| assist_grade(clear, gauge.id()))
}

impl Rbms {
    /// Stores a run that was [checked](Self::check_course), unless the same one is there already. The game sends a run again when it did
    /// not get an answer, so what could not be finished the last time is finished then.
    pub async fn submit_course(&self, account: &Account, mut submission: CourseSubmission, sender: Sender<'_>) -> Result<Submitted> {
        let trust = self.build_trust(submission.build()).await?;
        let is_required = self.config.is_build_hash_required;
        let run = CourseRun::new(new_id("cs_"), &account.id, &submission, trust, is_required);
        let extra = take_extra(&mut submission, &run);
        let (run, answer) = if let Some(stored) = self.resubmit_course(account, &submission, &run).await? {
            stored
        } else {
            let answer = self.store_course_run(account, &submission, &run, &extra).await?;
            let audit = Audit {
                score_id: Some(&run.id),
                build: submission.build(),
                platform: submission.client_platform.as_ref().map(Cut::as_str),
                is_ranked: run.is_ranked,
                flags: &run.flags,
            };
            self.record_submission(account, sender, audit).await;
            (run, answer)
        };
        if let Err(error) = self.award_dan(&run).await {
            tracing::error!(?error, "a dan could not be awarded");
        }
        Ok(answer)
    }

    async fn store_course_run(&self, account: &Account, submission: &CourseSubmission, run: &CourseRun, extra: &str) -> Result<Submitted> {
        let standing = standing(submission);
        let previous = sqlx::query_as!(
            Standing,
            "SELECT clear, assist_grade, ex_score, minbp FROM rbms_course_best WHERE course_hash = ? AND account_id = ? AND scratch_auto = ?",
            submission.course_hash,
            account.id,
            run.is_scratch_auto
        );
        let previous = previous.fetch_optional(&self.services.database).await?;
        retry_locked(|| self.insert_course_run(submission, run, &standing, extra)).await?;
        let is_better = run.is_ranked && previous.is_none_or(|previous| standing.is_better_than(&previous));
        let best = Best {
            course_hash: &submission.course_hash,
            account_id: &account.id,
            is_scratch_auto: run.is_scratch_auto,
            score_id: &run.id,
            standing,
            max_combo: submission.max_combo.get(),
        };
        let is_new_best = is_better && retry_locked(|| self.improve_course_best(&best)).await?;
        Ok(Submitted {
            accepted: true,
            rank: self.course_rank_if(run.is_ranked, &best).await?,
            previous_best: previous.map(|previous| previous.ex_score),
            message: run.verdict().message(),
            ranked: run.is_ranked,
            flags: run.flags.clone(),
            is_new_best,
            score_id: run.id.clone(),
            is_new: true,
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
        let gauge = row.gauge.map(Gauge::from_id);
        let stored = CourseRun {
            id: row.id,
            account_id: Some(account.id.clone()),
            course_hash: submission.course_hash.clone(),
            clear: Lamp::from_id(row.clear),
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
                assist_grade: grade(row.clear, gauge),
                ex_score: row.ex_score,
                minbp: row.minbp,
            },
            max_combo: row.max_combo,
        };
        if stored.is_ranked {
            retry_locked(|| self.improve_course_best(&best)).await?;
        }
        let answer = Submitted {
            accepted: true,
            rank: self.course_rank_if(stored.is_ranked, &best).await?,
            previous_best: None,
            message: DUPLICATE_MESSAGE.to_owned(),
            ranked: sent.is_ranked,
            flags: sent.flags.clone(),
            is_new_best: false,
            score_id: stored.id.clone(),
            is_new: false,
        };
        Ok(Some((stored, answer)))
    }

    async fn insert_course_run(
        &self,
        submission: &CourseSubmission,
        run: &CourseRun,
        standing: &Standing,
        extra: &str,
    ) -> sqlx::Result<()> {
        let judge = &submission.judge;
        sqlx::query!(
            "INSERT INTO rbms_course_score (id, account_id, course_hash, clear, epg, lpg, egr, lgr, egd, lgd, ebd, lbd, epr, lpr, ems, lms,
                 pgreat, great, good, bad, poor, miss, fast, slow, combobreak, empty_poor, ex_score, max_ex_score, max_combo, gauge_value,
                 minbp, trophy, scratch_auto, ranked, played_at, gauge, course_gauge, stages, extra)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            run.id,
            run.account_id,
            run.course_hash,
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
            standing.ex_score,
            submission.max_ex_score,
            submission.max_combo,
            submission.gauge_value,
            standing.minbp,
            submission.trophy,
            run.is_scratch_auto,
            run.is_ranked,
            run.played_at,
            run.gauge.map(Gauge::id),
            run.course_gauge,
            run.stages.as_ref().map(Json),
            extra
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
}
