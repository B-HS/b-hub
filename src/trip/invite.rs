use sqlx::{query, query_scalar};

use super::{Result, Trip, access::Role, error::retry, touch};
use crate::time::Timestamp;

impl Trip {
    /// Makes a user a member of all trips that their email was invited to, and tells how many these are. Somebody without a profile cannot be
    /// a member yet, and an email that is not verified may belong to somebody else.
    pub async fn accept_invites(&self, user_id: &str) -> Result<usize> {
        // For the database, letters with and without accents are the same, but they belong to different people.
        let invites = query!(
            "SELECT invite.id, invite.trip_id FROM trip_invite AS invite
             JOIN user ON user.email = invite.email AND LOWER(user.email) = invite.email COLLATE utf8mb4_bin
             JOIN trip_profile AS profile ON profile.user_id = user.id
             WHERE user.id = ? AND user.email_verified AND invite.accepted_at IS NULL",
            user_id
        )
        .fetch_all(self.database())
        .await?;
        let mut accepted = 0;
        for invite in invites {
            accepted += usize::from(self.accept_invite(&invite.id, &invite.trip_id, user_id).await?);
        }
        Ok(accepted)
    }

    /// Returns whether the invitation was still there.
    async fn accept_invite(&self, invite_id: &str, trip_id: &str, user_id: &str) -> Result<bool> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            query!("SELECT id FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
                .fetch_optional(&mut *transaction)
                .await?;
            let invite = query!(
                r#"SELECT role AS "role: Role" FROM trip_invite WHERE id = ? AND accepted_at IS NULL FOR UPDATE"#,
                invite_id
            );
            let Some(invite) = invite.fetch_optional(&mut *transaction).await? else {
                return Ok(false);
            };
            let now = Timestamp::now();
            query!(
                "INSERT INTO trip_member (trip_id, user_id, role, created_at) VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE role = ?",
                trip_id,
                user_id,
                invite.role,
                now,
                invite.role
            )
            .execute(&mut *transaction)
            .await?;
            query!("UPDATE trip_invite SET accepted_at = ? WHERE id = ?", now, invite_id)
                .execute(&mut *transaction)
                .await?;
            touch(&mut transaction, trip_id).await?;
            transaction.commit().await?;
            Ok(true)
        })
        .await
    }

    /// Whether invitations wait until a user verifies their email. It tells nothing about the trips, because the email may belong to
    /// somebody else.
    pub async fn has_waiting_invite(&self, user_id: &str) -> Result<bool> {
        let is_waiting = query_scalar!(
            r#"SELECT EXISTS (
                SELECT 1 FROM trip_invite AS invite
                JOIN user ON user.email = invite.email AND LOWER(user.email) = invite.email COLLATE utf8mb4_bin
                WHERE user.id = ? AND NOT user.email_verified AND invite.accepted_at IS NULL
            ) AS "is_waiting!: bool""#,
            user_id
        );
        Ok(is_waiting.fetch_one(self.database()).await?)
    }
}
