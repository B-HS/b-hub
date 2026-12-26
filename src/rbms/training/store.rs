//! Where the charts that were made for players are kept, and what the players did on them.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::MySqlConnection;

use crate::{
    error::{is_duplicate, retry_locked},
    rbms::{
        Rbms,
        analysis::{number::round_ratio, record::Record, sample::Evidence, to_json, weakness_profile::Unit},
        error::{RbmsError, Result},
        synthesis::Spec,
        training::view::ratio,
    },
};

/// How many charts are kept for a player.
pub const MAX_CHARTS: usize = 20;
/// Only so many of the latest runs on a chart are shown.
pub const MAX_PLAYS: u32 = 50;

/// What the profile said about a weakness when a chart was made for it.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Target {
    pub value: f64,
    pub unit: Unit,
    pub notes: i64,
    pub charts: i64,
    pub evidence: Evidence,
}

/// The profile that a chart was planned from.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Snapshot {
    pub profile_version: i64,
    pub fingerprint: String,
    pub computed_at: i64,
    pub targets: Record<String, Target>,
}

/// The parts of the plan that the player reads. What was asked for lies next to them.
#[derive(Clone, Debug, Deserialize)]
pub struct Texts {
    pub description: String,
    pub advice: String,
}

/// A chart without its bytes.
#[derive(Clone, Debug)]
pub struct StoredChart {
    pub id: String,
    pub md5: String,
    pub sha256: String,
    pub title: String,
    pub play_level: i32,
    pub bpm: i32,
    pub note_count: i32,
    pub length_ms: i32,
    /// In milliseconds.
    pub created_at: i64,
    pub spec: Spec,
    pub texts: Texts,
    pub snapshot: Snapshot,
}

/// What is only written down.
pub struct Origin<'a> {
    pub request: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub bms: &'a [u8],
}

struct ChartRow {
    id: String,
    md5: String,
    sha256: String,
    title: String,
    play_level: i32,
    bpm: i32,
    note_count: i32,
    length_ms: i32,
    created_at: i64,
    spec: String,
    request: String,
    profile_snapshot: String,
}

/// What a player did on one chart.
pub struct PlayStats {
    pub chart_id: String,
    pub plays: i64,
    pub best_ex_ratio: Option<f64>,
    pub last_played_at: Option<i64>,
}

pub struct ScoreRow {
    pub score_id: String,
    pub played_at: i64,
    pub clear: i8,
    pub ex_score: i32,
    pub max_ex_score: i64,
    pub bp: i32,
    pub random: String,
}

impl ScoreRow {
    pub fn ex_ratio(&self) -> Option<f64> {
        ratio(self.ex_score.into(), self.max_ex_score)
    }
}

pub fn write<T: Serialize>(document: &T) -> Result<String> {
    to_json(document).map_err(|error| RbmsError::internal(error.to_string()))
}

/// Only the server writes these, so one that cannot be read is a mistake.
fn read<T: DeserializeOwned>(document: &str) -> Result<T> {
    serde_json::from_str(document).map_err(|error| RbmsError::internal(format!("a stored training chart cannot be read: {error}")))
}

impl TryFrom<ChartRow> for StoredChart {
    type Error = RbmsError;

    fn try_from(row: ChartRow) -> Result<Self> {
        Ok(Self {
            spec: read(&row.spec)?,
            texts: read(&row.request)?,
            snapshot: read(&row.profile_snapshot)?,
            id: row.id,
            md5: row.md5,
            sha256: row.sha256,
            title: row.title,
            play_level: row.play_level,
            bpm: row.bpm,
            note_count: row.note_count,
            length_ms: row.length_ms,
            created_at: row.created_at,
        })
    }
}

async fn count_charts(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<usize> {
    let count = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_training_chart WHERE account_id = ?", account_id);
    Ok(usize::try_from(count.fetch_one(connection).await?).unwrap_or_default())
}

impl Rbms {
    pub(super) async fn count_charts(&self, account_id: &str) -> Result<usize> {
        let mut connection = self.services.database.acquire().await?;
        Ok(count_charts(&mut connection, account_id).await?)
    }

    /// The latest charts of a player, or all of them.
    pub(super) async fn stored_charts(&self, account_id: &str, limit: usize) -> Result<Vec<StoredChart>> {
        let rows = sqlx::query_as!(
            ChartRow,
            r#"SELECT id, md5, sha256, title, play_level, bpm, note_count, length_ms, created_at, CAST(spec AS CHAR) AS "spec!: String",
                      CAST(request AS CHAR) AS "request!: String", CAST(profile_snapshot AS CHAR) AS "profile_snapshot!: String"
               FROM rbms_training_chart WHERE account_id = ? ORDER BY created_at DESC, id DESC LIMIT ?"#,
            account_id,
            u32::try_from(limit).unwrap_or(u32::MAX)
        );
        let rows = rows.fetch_all(&self.services.database).await?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// A chart of this player. That of somebody else is missing.
    pub(super) async fn stored_chart(&self, account_id: &str, id: &str) -> Result<Option<StoredChart>> {
        let row = sqlx::query_as!(
            ChartRow,
            r#"SELECT id, md5, sha256, title, play_level, bpm, note_count, length_ms, created_at, CAST(spec AS CHAR) AS "spec!: String",
                      CAST(request AS CHAR) AS "request!: String", CAST(profile_snapshot AS CHAR) AS "profile_snapshot!: String"
               FROM rbms_training_chart WHERE id = ? AND account_id = ?"#,
            id,
            account_id
        );
        row.fetch_optional(&self.services.database)
            .await?
            .map(TryInto::try_into)
            .transpose()
    }

    /// Stores a chart, unless the player has as many as are kept. The account is locked first, so that two charts that are made at once
    /// are counted one after the other.
    pub(super) async fn store_chart(&self, account_id: &str, chart: &StoredChart, origin: &Origin<'_>) -> Result<bool> {
        let (spec, snapshot) = (write(&chart.spec)?, write(&chart.snapshot)?);
        let stored = retry_locked(async || {
            let mut transaction = self.services.database.begin().await?;
            sqlx::query_scalar!("SELECT id FROM rbms_account WHERE id = ? FOR UPDATE", account_id)
                .fetch_optional(&mut *transaction)
                .await?;
            if count_charts(&mut transaction, account_id).await? >= MAX_CHARTS {
                return Ok(false);
            }
            sqlx::query!(
                "INSERT INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms,
                     generator_version, spec, request, profile_snapshot, bms, provider, model, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                chart.id,
                account_id,
                chart.md5,
                chart.sha256,
                chart.title,
                chart.play_level,
                chart.bpm,
                chart.note_count,
                chart.length_ms,
                chart.spec.generator_version,
                spec,
                origin.request,
                snapshot,
                origin.bms,
                origin.provider,
                origin.model,
                chart.created_at
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(true)
        });
        Ok(stored.await?)
    }

    pub(super) async fn delete_chart(&self, account_id: &str, id: &str) -> Result<bool> {
        let deleted = retry_locked(async || {
            sqlx::query!("DELETE FROM rbms_training_chart WHERE id = ? AND account_id = ?", id, account_id)
                .execute(&self.services.database)
                .await
        });
        Ok(deleted.await?.rows_affected() > 0)
    }

    /// The bytes of a chart for whoever knows its id.
    pub(super) async fn chart_bytes(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let bytes = sqlx::query_scalar!("SELECT bms FROM rbms_training_chart WHERE id = ?", id);
        Ok(bytes.fetch_optional(&self.services.database).await?)
    }

    pub(super) async fn linked_folder(&self, account_id: &str) -> Result<Option<String>> {
        let folder_id = sqlx::query_scalar!("SELECT folder_id FROM rbms_training_folder WHERE account_id = ?", account_id);
        Ok(folder_id.fetch_optional(&self.services.database).await?)
    }

    /// Makes a folder the one for training charts, unless there is one already. Returns the id of the one that it is now.
    pub(super) async fn link_folder(&self, account_id: &str, folder_id: &str, created_at: i64) -> Result<String> {
        let linked = retry_locked(async || {
            let insert = sqlx::query!(
                "INSERT INTO rbms_training_folder (account_id, folder_id, created_at) VALUES (?, ?, ?)",
                account_id,
                folder_id,
                created_at
            );
            insert.execute(&self.services.database).await
        });
        match linked.await {
            Err(error) if is_duplicate(&error) => {
                let linked = self.linked_folder(account_id).await?;
                Ok(linked.unwrap_or_else(|| folder_id.to_owned()))
            }
            linked => {
                linked?;
                Ok(folder_id.to_owned())
            }
        }
    }

    /// What a player did on their charts, or on one of them. Charts that they never played are missing.
    pub(super) async fn play_stats(&self, account_id: &str, chart_id: Option<&str>) -> Result<Vec<PlayStats>> {
        let stats = sqlx::query_as!(
            PlayStats,
            r#"SELECT training.id AS chart_id, COUNT(*) AS plays, MAX(score.played_at) AS last_played_at,
                      CAST(MAX(score.ex_score / NULLIF(CASE WHEN score.max_ex_score > 0 THEN score.max_ex_score ELSE score.notes * 2 END, 0))
                          AS DOUBLE) AS best_ex_ratio
               FROM rbms_training_chart training
               JOIN rbms_score score ON score.chart_sha256 = training.sha256 AND score.account_id = training.account_id
               WHERE training.account_id = ? AND (? IS NULL OR training.id = ?)
               GROUP BY training.id"#,
            account_id,
            chart_id,
            chart_id
        );
        let mut stats = stats.fetch_all(&self.services.database).await?;
        for stats in &mut stats {
            stats.best_ex_ratio = stats.best_ex_ratio.map(round_ratio);
        }
        Ok(stats)
    }

    /// The latest runs of a player on a chart.
    pub(super) async fn plays_on_chart(&self, account_id: &str, sha256: &str) -> Result<Vec<ScoreRow>> {
        let plays = sqlx::query_as!(
            ScoreRow,
            r#"SELECT id AS score_id, played_at, clear, ex_score, minbp AS bp, random,
                      CAST(CASE WHEN max_ex_score > 0 THEN max_ex_score ELSE notes * 2 END AS SIGNED) AS "max_ex_score!: i64"
               FROM rbms_score WHERE account_id = ? AND chart_sha256 = ? ORDER BY played_at DESC, id DESC LIMIT ?"#,
            account_id,
            sha256,
            MAX_PLAYS
        );
        Ok(plays.fetch_all(&self.services.database).await?)
    }

    /// How many scores and replays a player has on a chart.
    pub(super) async fn count_results(&self, account_id: &str, sha256: &str) -> Result<(i64, i64)> {
        let counts = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM rbms_score WHERE account_id = ? AND chart_sha256 = ?) AS "scores!",
                      (SELECT COUNT(*) FROM rbms_replay WHERE account_id = ? AND chart_sha256 = ?) AS "replays!""#,
            account_id,
            sha256,
            account_id,
            sha256
        );
        let counts = counts.fetch_one(&self.services.database).await?;
        Ok((counts.scores, counts.replays))
    }
}
