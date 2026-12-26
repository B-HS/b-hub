use sqlx::{query, query_as};

use super::{Result, Trip, TripError, profile::Author};
use crate::time::Timestamp;

impl Trip {
    /// Lists whom a user has blocked, from the latest.
    pub async fn blocked_users(&self, user_id: &str) -> Result<Vec<Author>> {
        let blocked = query_as(
            "SELECT author.user_id AS author_id, author.name AS author_name, author.username AS author_username, author.image AS author_image
             FROM trip_user_block AS block JOIN trip_profile AS author ON author.user_id = block.blocked_id
             WHERE block.blocker_id = ? ORDER BY block.created_at DESC, block.blocked_id",
        );
        Ok(blocked.bind(user_id).fetch_all(self.database()).await?)
    }

    /// Hides from a user what somebody else writes.
    pub async fn block(&self, user_id: &str, blocked_id: &str) -> Result<()> {
        if blocked_id.eq_ignore_ascii_case(user_id) {
            return Err(TripError::invalid("error.cannotBlockSelf"));
        }
        let added = query!(
            "INSERT INTO trip_user_block (blocker_id, blocked_id, created_at) VALUES (?, ?, ?)
             ON DUPLICATE KEY UPDATE blocked_id = trip_user_block.blocked_id",
            user_id,
            blocked_id,
            Timestamp::now()
        );
        match added.execute(self.database()).await {
            Err(sqlx::Error::Database(error)) if error.is_foreign_key_violation() => Err(TripError::not_found("error.profileNotFound")),
            added => Ok(added.map(|_| ())?),
        }
    }

    pub async fn unblock(&self, user_id: &str, blocked_id: &str) -> Result<()> {
        query!(
            "DELETE FROM trip_user_block WHERE blocker_id = ? AND blocked_id = ?",
            user_id,
            blocked_id
        )
        .execute(self.database())
        .await?;
        Ok(())
    }
}
