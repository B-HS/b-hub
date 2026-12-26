//! What people get for helping others. A reason counts once for each post or comment, however often it comes up again.

use sqlx::{MySqlConnection, query, query_scalar};
use uuid::Uuid;

use super::{Result, Trip};
use crate::time::Timestamp;

const FOR_ANSWER: i32 = 2;
const FOR_ACCEPTANCE: i32 = 10;

#[derive(Clone, Copy, Debug, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
enum Reason {
    Answer,
    Accepted,
    /// Takes back what an accepted comment brought.
    Revoked,
}

impl Trip {
    pub async fn points(&self, user_id: &str) -> Result<i64> {
        let points = query_scalar!(
            r#"SELECT CAST(COALESCE(SUM(delta), 0) AS SIGNED) AS "points!: i64" FROM trip_point_ledger WHERE user_id = ?"#,
            user_id
        );
        Ok(points.fetch_one(self.database()).await?)
    }
}

/// Rewards somebody for the first answer that they give to a question.
pub async fn reward_answer(connection: &mut MySqlConnection, user_id: &str, post_id: &str) -> sqlx::Result<()> {
    record(connection, user_id, FOR_ANSWER, Reason::Answer, post_id).await
}

/// Rewards the author of a comment that was accepted. If it had been accepted before, they get back what was taken from them.
pub async fn reward_acceptance(connection: &mut MySqlConnection, user_id: &str, comment_id: &str) -> sqlx::Result<()> {
    query!(
        "DELETE FROM trip_point_ledger WHERE user_id = ? AND reason = ? AND ref_id = ?",
        user_id,
        Reason::Revoked,
        comment_id
    )
    .execute(&mut *connection)
    .await?;
    record(connection, user_id, FOR_ACCEPTANCE, Reason::Accepted, comment_id).await
}

pub async fn revoke_acceptance(connection: &mut MySqlConnection, user_id: &str, comment_id: &str) -> sqlx::Result<()> {
    record(connection, user_id, -FOR_ACCEPTANCE, Reason::Revoked, comment_id).await
}

async fn record(connection: &mut MySqlConnection, user_id: &str, delta: i32, reason: Reason, about_id: &str) -> sqlx::Result<()> {
    query!(
        "INSERT INTO trip_point_ledger (id, user_id, delta, reason, ref_id, created_at) VALUES (?, ?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE ref_id = trip_point_ledger.ref_id",
        Uuid::new_v4().to_string(),
        user_id,
        delta,
        reason,
        about_id,
        Timestamp::now()
    )
    .execute(connection)
    .await?;
    Ok(())
}
