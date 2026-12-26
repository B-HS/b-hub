//! What each member checks and notes in a trip. Nobody else sees it, and it does not change the trip.

use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::{query, query_scalar};

use super::{Result, Trip, TripError};
use crate::time::Timestamp;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserState {
    schedule_checked_ids: Vec<String>,
    booking_checked_ids: Vec<String>,
    /// The notes by day.
    memos: BTreeMap<String, String>,
}

/// Whether something was found in the trip that it is said to be in.
fn belongs(found: Option<impl Sized>) -> Result<()> {
    found.map(|_| ()).ok_or_else(|| TripError::not_found("error.itemNotFound"))
}

impl Trip {
    pub async fn user_state(&self, trip_id: &str, user_id: &str) -> Result<UserState> {
        let mut snapshot = self.snapshot().await?;
        let schedule_checked_ids = query_scalar!(
            "SELECT item.id FROM trip_schedule_check AS checked
             JOIN trip_schedule_item AS item ON item.id = checked.schedule_item_id
             JOIN trip_day AS day ON day.id = item.day_id
             WHERE checked.user_id = ? AND day.trip_id = ? ORDER BY item.id",
            user_id,
            trip_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        let booking_checked_ids = query_scalar!(
            "SELECT booking.id FROM trip_booking_check AS checked JOIN trip_booking AS booking ON booking.id = checked.booking_id
             WHERE checked.user_id = ? AND booking.trip_id = ? ORDER BY booking.id",
            user_id,
            trip_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        let memos = query!(
            "SELECT memo.day_id, memo.content FROM trip_day_memo AS memo JOIN trip_day AS day ON day.id = memo.day_id
             WHERE memo.user_id = ? AND day.trip_id = ?",
            user_id,
            trip_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        Ok(UserState {
            schedule_checked_ids,
            booking_checked_ids,
            memos: memos.into_iter().map(|memo| (memo.day_id, memo.content)).collect(),
        })
    }

    pub async fn check_schedule_item(&self, trip_id: &str, item_id: &str, user_id: &str, checked: bool) -> Result<()> {
        let item = query!(
            "SELECT item.id FROM trip_schedule_item AS item JOIN trip_day AS day ON day.id = item.day_id WHERE item.id = ? AND day.trip_id = ?",
            item_id,
            trip_id
        );
        belongs(item.fetch_optional(self.database()).await?)?;
        if checked {
            let now = Timestamp::now();
            query!(
                "INSERT INTO trip_schedule_check (schedule_item_id, user_id, checked_at) VALUES (?, ?, ?)
                 ON DUPLICATE KEY UPDATE checked_at = ?",
                item_id,
                user_id,
                now,
                now
            )
            .execute(self.database())
            .await?;
        } else {
            query!(
                "DELETE FROM trip_schedule_check WHERE schedule_item_id = ? AND user_id = ?",
                item_id,
                user_id
            )
            .execute(self.database())
            .await?;
        }
        Ok(())
    }

    pub async fn check_booking(&self, trip_id: &str, booking_id: &str, user_id: &str, checked: bool) -> Result<()> {
        let booking = query!("SELECT id FROM trip_booking WHERE id = ? AND trip_id = ?", booking_id, trip_id);
        belongs(booking.fetch_optional(self.database()).await?)?;
        if checked {
            let now = Timestamp::now();
            query!(
                "INSERT INTO trip_booking_check (booking_id, user_id, checked_at) VALUES (?, ?, ?) ON DUPLICATE KEY UPDATE checked_at = ?",
                booking_id,
                user_id,
                now,
                now
            )
            .execute(self.database())
            .await?;
        } else {
            query!(
                "DELETE FROM trip_booking_check WHERE booking_id = ? AND user_id = ?",
                booking_id,
                user_id
            )
            .execute(self.database())
            .await?;
        }
        Ok(())
    }

    /// Forgets what a user has checked on one day.
    pub async fn reset_day_checks(&self, trip_id: &str, day_id: &str, user_id: &str) -> Result<()> {
        self.find_day(trip_id, day_id).await?;
        query!(
            "DELETE FROM trip_schedule_check WHERE user_id = ? AND schedule_item_id IN (SELECT id FROM trip_schedule_item WHERE day_id = ?)",
            user_id,
            day_id
        )
        .execute(self.database())
        .await?;
        Ok(())
    }

    pub async fn save_memo(&self, trip_id: &str, day_id: &str, user_id: &str, content: &str) -> Result<()> {
        self.find_day(trip_id, day_id).await?;
        let now = Timestamp::now();
        query!(
            "INSERT INTO trip_day_memo (day_id, user_id, content, updated_at) VALUES (?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE content = ?, updated_at = ?",
            day_id,
            user_id,
            content,
            now,
            content,
            now
        )
        .execute(self.database())
        .await?;
        Ok(())
    }

    async fn find_day(&self, trip_id: &str, day_id: &str) -> Result<()> {
        let day = query!("SELECT id FROM trip_day WHERE id = ? AND trip_id = ?", day_id, trip_id);
        belongs(day.fetch_optional(self.database()).await?)
    }
}
