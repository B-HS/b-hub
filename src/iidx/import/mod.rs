//! Records that somebody brings from the site of the game. The browser extension collects them, and a page of the site sends them.
//! What was sent is described in `docs/memory/iidx.md`.

mod input;
mod matching;
mod plan;
mod status;

use std::mem::take;

use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{MySqlConnection, QueryBuilder};

use self::{
    matching::{KnownChart, Matches, Unmatched},
    plan::{Change, Current, plan},
};
use super::{
    Iidx,
    account::lock_account,
    error::{IidxError, Result},
    record::{Lamp, ScoreGrade, Source, note_change},
};
use crate::{
    domain::Domain,
    error::retry_locked,
    heavy::{self, Lane},
    time::Timestamp,
};

pub use input::{Import, MAX_IMPORT_BYTES, NotesRadar};
pub use status::ImportStatus;

/// How long somebody has to wait after one import before the next.
const COOLDOWN: TimeDelta = TimeDelta::seconds(10);
/// How many changes the answer tells about. All of them are stored and counted.
const MAX_SHOWN_CHANGES: usize = 1000;

/// How the records came here. It is only shown, and never decides what somebody may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Channel {
    Extension,
    File,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    received_count: usize,
    matched_count: usize,
    changed_count: usize,
    import_id: u64,
    channel: Channel,
    imported_at: Timestamp,
    changes: Vec<ShownChange>,
    unmatched: Vec<Unmatched>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownChange {
    chart_id: String,
    previous_lamp: Option<Lamp>,
    lamp: Lamp,
    score_grade: Option<ScoreGrade>,
    ex_score: Option<i64>,
}

impl From<&Change> for ShownChange {
    fn from(change: &Change) -> Self {
        Self {
            chart_id: change.chart_id.clone(),
            previous_lamp: change.previous_lamp,
            lamp: change.lamp,
            score_grade: change.score_grade,
            ex_score: change.ex_score,
        }
    }
}

fn show(changes: &[Change]) -> Vec<ShownChange> {
    changes.iter().take(MAX_SHOWN_CHANGES).map(Into::into).collect()
}

impl Iidx {
    /// Stores everything that is new in what somebody sent, or nothing of it.
    pub async fn import_records(&self, account_id: &str, channel: Channel, mut import: Import) -> Result<Imported> {
        if import.is_double_play() {
            return Err(IidxError::UnsupportedStyle);
        }
        let known = sqlx::query_as!(KnownChart, "SELECT id, title, difficulty FROM iidx_chart WHERE is_active");
        let known = known.fetch_all(&self.services.database).await?;
        let charts = take(&mut import.charts);
        // Comparing the titles takes too long to do it while others wait for the account.
        let matches = heavy::run(Domain::Iidx, Lane::Shared, move || Matches::find(&known, charts)).await?;
        retry_locked(|| self.try_import(account_id, channel, &import, &matches)).await?
    }

    async fn try_import(&self, account_id: &str, channel: Channel, import: &Import, matches: &Matches) -> sqlx::Result<Result<Imported>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, account_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let now = Timestamp::now();
        let latest = sqlx::query_scalar!(
            "SELECT created_at FROM iidx_import WHERE account_id = ? ORDER BY id DESC LIMIT 1",
            account_id
        );
        let latest = latest.fetch_optional(&mut *transaction).await?;
        if latest.is_some_and(|latest| latest > now - COOLDOWN) {
            return Ok(Err(IidxError::ImportCooldown));
        }
        let current = sqlx::query_as!(
            Current,
            r#"SELECT chart_id, lamp AS "lamp: Lamp", score_grade AS "score_grade: ScoreGrade", ex_score, miss_count, updated_at
               FROM iidx_record WHERE account_id = ?"#,
            account_id
        );
        let current = current.fetch_all(&mut *transaction).await?;
        // Files can claim to be from the future.
        let observed_at = import.generated_at.min(now);
        let changes = plan(current, &matches.matched, observed_at);
        let counts = [matches.received_count, matches.matched.len(), changes.len()];
        let import_id = insert_import(&mut transaction, account_id, channel, import, counts, now).await?;
        if !changes.is_empty() {
            store_records(&mut transaction, account_id, &changes, observed_at).await?;
            store_history(&mut transaction, account_id, &changes, import_id, now).await?;
            note_change(&mut transaction, account_id, now).await?;
        }
        forget_unchanged(&mut transaction, account_id, import_id).await?;
        transaction.commit().await?;
        let [received_count, matched_count, changed_count] = counts;
        Ok(Ok(Imported {
            received_count,
            matched_count,
            changed_count,
            import_id,
            channel,
            imported_at: now,
            changes: show(&changes),
            unmatched: matches.unmatched.clone(),
        }))
    }
}

/// Notes the import itself, even one that changes nothing.
async fn insert_import(
    connection: &mut MySqlConnection,
    account_id: &str,
    channel: Channel,
    import: &Import,
    counts: [usize; 3],
    now: Timestamp,
) -> sqlx::Result<u64> {
    let [received_count, matched_count, changed_count] = counts.map(|count| i32::try_from(count).expect("an import has few charts"));
    let player = import.player.as_ref();
    let radar = import.notes_radar.as_ref();
    let inserted = sqlx::query!(
        "INSERT INTO iidx_import (account_id, channel, game_version, style, generated_at,
             dj_name, iidx_id, dan_rank, dj_point, play_count_sp, play_count_dp,
             radar_notes, radar_chord, radar_peak, radar_charge, radar_scratch, radar_soflan,
             received_count, matched_count, changed_count, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        account_id,
        channel,
        import.game_version,
        import.style,
        import.generated_at,
        player.and_then(|player| player.dj_name.as_deref()),
        player.and_then(|player| player.iidx_id.as_deref()),
        player.and_then(|player| player.dan_rank.as_deref()),
        player.and_then(|player| player.dj_point),
        player.and_then(|player| player.play_count_sp),
        player.and_then(|player| player.play_count_dp),
        radar.and_then(|radar| radar.notes),
        radar.and_then(|radar| radar.chord),
        radar.and_then(|radar| radar.peak),
        radar.and_then(|radar| radar.charge),
        radar.and_then(|radar| radar.scratch),
        radar.and_then(|radar| radar.soflan),
        received_count,
        matched_count,
        changed_count,
        now
    );
    Ok(inserted.execute(connection).await?.last_insert_id())
}

/// Deletes the earlier imports that changed nothing, which nothing refers to. The last one that knew the player stays, because the site shows
/// them from there.
async fn forget_unchanged(connection: &mut MySqlConnection, account_id: &str, import_id: u64) -> sqlx::Result<()> {
    let known_id = sqlx::query_scalar!(
        "SELECT id FROM iidx_import WHERE account_id = ? AND dj_name IS NOT NULL ORDER BY id DESC LIMIT 1",
        account_id
    );
    let known_id = known_id.fetch_optional(&mut *connection).await?;
    sqlx::query!(
        "DELETE FROM iidx_import WHERE account_id = ? AND id < ? AND changed_count = 0 AND NOT id <=> ?",
        account_id,
        import_id,
        known_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// The records are as old as what was seen, so that a file does not replace what was entered after it. Notes stay.
async fn store_records(connection: &mut MySqlConnection, account_id: &str, changes: &[Change], observed_at: Timestamp) -> sqlx::Result<()> {
    let mut insert =
        QueryBuilder::new("INSERT INTO iidx_record (account_id, chart_id, lamp, score_grade, ex_score, miss_count, source, updated_at) ");
    insert.push_values(changes, |mut row, change| {
        row.push_bind(account_id)
            .push_bind(&change.chart_id)
            .push_bind(change.lamp)
            .push_bind(change.score_grade)
            .push_bind(change.ex_score)
            .push_bind(change.miss_count)
            .push_bind(Source::Eamusement)
            .push_bind(observed_at);
    });
    insert.push(
        " AS new ON DUPLICATE KEY UPDATE lamp = new.lamp, score_grade = new.score_grade, ex_score = new.ex_score,
        miss_count = new.miss_count, source = new.source, updated_at = new.updated_at",
    );
    insert.build().execute(connection).await?;
    Ok(())
}

async fn store_history(
    connection: &mut MySqlConnection,
    account_id: &str,
    changes: &[Change],
    import_id: u64,
    now: Timestamp,
) -> sqlx::Result<()> {
    let mut insert = QueryBuilder::new(
        "INSERT INTO iidx_record_history (account_id, chart_id, lamp, score_grade, ex_score, miss_count, source, import_id, recorded_at) ",
    );
    insert.push_values(changes, |mut row, change| {
        row.push_bind(account_id)
            .push_bind(&change.chart_id)
            .push_bind(change.lamp)
            .push_bind(change.score_grade)
            .push_bind(change.ex_score)
            .push_bind(change.miss_count)
            .push_bind(Source::Eamusement)
            .push_bind(import_id)
            .push_bind(now);
    });
    insert.build().execute(connection).await?;
    Ok(())
}
