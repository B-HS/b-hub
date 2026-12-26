use sqlx::query;

use super::Trip;
use crate::time::Timestamp;

/// What the application knows about a user of the hub.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// Banned here, which does not matter to the rest of the hub.
    pub is_banned: bool,
}

impl Trip {
    /// Finds the profile of a user. Somebody who has not agreed to the terms yet has none, and the database takes nothing from them.
    pub async fn profile(&self, user_id: &str) -> sqlx::Result<Option<Profile>> {
        let row = query!(
            r#"SELECT banned AS "is_banned: bool", ban_expires FROM trip_profile WHERE user_id = ?"#,
            user_id
        )
        .fetch_optional(self.database())
        .await?;
        let now = Timestamp::now();
        Ok(row.map(|row| Profile {
            is_banned: row.is_banned && row.ban_expires.is_none_or(|ends_at| ends_at >= now),
        }))
    }
}
