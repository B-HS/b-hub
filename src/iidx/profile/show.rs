use serde::Serialize;

use super::{Person, default_handle, ensure_profile, is_handle};
use crate::{
    error::{is_missing_parent, retry_locked},
    iidx::{
        Iidx,
        account::lock_account,
        error::{IidxError, Result},
        import::NotesRadar,
        record::{Lamp, ScoreGrade},
    },
    time::Timestamp,
};

/// A profile as visitors see it. The name and the address that somebody signs in with are not here, nor is their number in the game.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    #[serde(flatten)]
    person: Person,
    bio: String,
    follower_count: i64,
    following_count: i64,
    /// How many charts of the table they have played.
    played_count: i64,
    is_owner: bool,
    /// Whether whoever asks follows them.
    is_following: bool,
    eamusement: Option<Player>,
}

/// What the game last said about somebody.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    dj_name: Option<String>,
    dan_rank: Option<String>,
    notes_radar: Option<NotesRadar>,
    synced_at: Timestamp,
}

/// What somebody achieved, without their notes.
#[derive(Debug, Serialize)]
pub struct ProfileRecords {
    records: Vec<ProfileRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileRecord {
    chart_id: String,
    title: String,
    difficulty: String,
    version: String,
    lamp: Lamp,
    score_grade: Option<ScoreGrade>,
    updated_at: Timestamp,
}

impl Iidx {
    /// Finds whose profile somebody may see. Those that are not public look as if they did not exist.
    async fn visible_owner(&self, handle: &str, viewer_id: Option<&str>) -> Result<String> {
        if !is_handle(handle) {
            return Err(IidxError::ProfileNotFound);
        }
        let owner = sqlx::query_scalar!(
            "SELECT account_id FROM iidx_profile WHERE handle = ? AND (is_public OR account_id = ?)",
            handle,
            viewer_id
        );
        let owner = owner.fetch_optional(&self.services.database).await?;
        owner.ok_or(IidxError::ProfileNotFound)
    }

    /// Accounts that were moved here can lack a profile. Its owner gets it when they first look for it.
    async fn ensure_own_profile(&self, handle: &str, viewer_id: Option<&str>) -> Result<()> {
        if let Some(viewer_id) = viewer_id.filter(|id| handle == default_handle(id)) {
            ensure_profile(&mut *self.services.database.acquire().await?, viewer_id).await?;
        }
        Ok(())
    }

    pub async fn profile(&self, handle: &str, viewer_id: Option<&str>) -> Result<Profile> {
        self.ensure_own_profile(handle, viewer_id).await?;
        let owner_id = self.visible_owner(handle, viewer_id).await?;
        self.show_profile(&owner_id, viewer_id).await
    }

    async fn show_profile(&self, owner_id: &str, viewer_id: Option<&str>) -> Result<Profile> {
        let row = sqlx::query!(
            r#"SELECT profile.handle, account.name AS "name!", profile.avatar_key, profile.is_public AS "is_public: bool", profile.bio,
                   (SELECT COUNT(*) FROM iidx_follow WHERE followee_id = account.id) AS "follower_count!",
                   (SELECT COUNT(*) FROM iidx_follow WHERE follower_id = account.id) AS "following_count!",
                   (SELECT COUNT(*) FROM iidx_record record JOIN iidx_chart chart ON chart.id = record.chart_id
                    WHERE record.account_id = account.id AND chart.is_active AND record.lamp <> 'NO_PLAY') AS "played_count!",
                   EXISTS (SELECT 1 FROM iidx_follow WHERE follower_id = ? AND followee_id = account.id) AS "is_following!: bool"
               FROM iidx_profile profile JOIN iidx_account account ON account.id = profile.account_id WHERE account.id = ?"#,
            viewer_id,
            owner_id
        );
        let row = row.fetch_optional(&self.services.database).await?;
        let row = row.ok_or(IidxError::ProfileNotFound)?;
        Ok(Profile {
            person: Person::new(row.handle, row.name, row.avatar_key.as_deref(), row.is_public),
            bio: row.bio,
            follower_count: row.follower_count,
            following_count: row.following_count,
            played_count: row.played_count,
            is_owner: viewer_id == Some(owner_id),
            is_following: row.is_following,
            eamusement: self.player(owner_id).await?,
        })
    }

    /// Reads the last import that knew who played.
    async fn player(&self, account_id: &str) -> sqlx::Result<Option<Player>> {
        let row = sqlx::query!(
            "SELECT dj_name, dan_rank, radar_notes, radar_chord, radar_peak, radar_charge, radar_scratch, radar_soflan, created_at
             FROM iidx_import WHERE account_id = ? AND dj_name IS NOT NULL ORDER BY id DESC LIMIT 1",
            account_id
        );
        let row = row.fetch_optional(&self.services.database).await?;
        Ok(row.map(|row| Player {
            dj_name: row.dj_name,
            dan_rank: row.dan_rank,
            notes_radar: NotesRadar {
                notes: row.radar_notes,
                chord: row.radar_chord,
                peak: row.radar_peak,
                charge: row.radar_charge,
                scratch: row.radar_scratch,
                soflan: row.radar_soflan,
            }
            .known(),
            synced_at: row.created_at,
        }))
    }

    /// Lists what somebody achieved on the charts that the table has now, the last change first.
    pub async fn profile_records(&self, handle: &str, viewer_id: Option<&str>) -> Result<ProfileRecords> {
        self.ensure_own_profile(handle, viewer_id).await?;
        let owner_id = self.visible_owner(handle, viewer_id).await?;
        let records = sqlx::query_as!(
            ProfileRecord,
            r#"SELECT record.chart_id, chart.title, chart.difficulty, chart.version, record.lamp AS "lamp: Lamp",
                   record.score_grade AS "score_grade: ScoreGrade", record.updated_at
               FROM iidx_record record JOIN iidx_chart chart ON chart.id = record.chart_id
               WHERE record.account_id = ? AND chart.is_active ORDER BY record.updated_at DESC, record.chart_id"#,
            owner_id
        );
        Ok(ProfileRecords {
            records: records.fetch_all(&self.services.database).await?,
        })
    }

    /// Follows somebody or stops doing so. Doing it twice is the same as once.
    pub async fn set_follow(&self, viewer_id: &str, handle: &str, is_following: bool) -> Result<Profile> {
        let owner_id = self.visible_owner(handle, Some(viewer_id)).await?;
        if owner_id == viewer_id {
            return Err(IidxError::CannotFollowSelf);
        }
        if is_following {
            retry_locked(|| self.try_follow(viewer_id, &owner_id)).await??;
        } else {
            sqlx::query!(
                "DELETE FROM iidx_follow WHERE follower_id = ? AND followee_id = ?",
                viewer_id,
                owner_id
            )
            .execute(&self.services.database)
            .await?;
        }
        self.show_profile(&owner_id, Some(viewer_id)).await
    }

    async fn try_follow(&self, follower_id: &str, followee_id: &str) -> sqlx::Result<Result<()>> {
        let mut transaction = self.services.database.begin().await?;
        if !lock_account(&mut transaction, follower_id).await? {
            return Ok(Err(IidxError::AuthRequired));
        }
        let followed = sqlx::query!(
            "INSERT INTO iidx_follow (follower_id, followee_id, created_at) VALUES (?, ?, ?)
             ON DUPLICATE KEY UPDATE created_at = iidx_follow.created_at",
            follower_id,
            followee_id,
            Timestamp::now()
        );
        match followed.execute(&mut *transaction).await {
            Err(error) if is_missing_parent(&error) => return Ok(Err(IidxError::ProfileNotFound)),
            outcome => outcome?,
        };
        transaction.commit().await?;
        Ok(Ok(()))
    }
}
