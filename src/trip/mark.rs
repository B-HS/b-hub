//! Likes and favorites. They belong to whoever made them, so none of them raises the revision of the trip, which would reject the save of
//! somebody who is editing it.

use serde::Serialize;
use sqlx::{query, query_scalar};

use super::{Result, Trip, TripError, access::find_role, error::retry, lock};
use crate::time::Timestamp;

/// How many people like a trip or a post, and whether the visitor is one of them.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Likes {
    pub count: i32,
    pub liked: bool,
}

impl Trip {
    /// Turns away whoever may not see a trip. Everybody may see one that is public.
    async fn authorize_view(&self, trip_id: &str, user_id: Option<&str>) -> Result<()> {
        let mut connection = self.database().acquire().await?;
        let is_public = query_scalar!(r#"SELECT is_public AS "is_public: bool" FROM trip_trip WHERE id = ?"#, trip_id)
            .fetch_optional(&mut *connection)
            .await?;
        if is_public == Some(true) {
            return Ok(());
        }
        let user_id = user_id.ok_or_else(TripError::trip_not_found)?;
        let role = find_role(&mut connection, trip_id, user_id).await?;
        role.map(|_| ()).ok_or_else(TripError::trip_not_found)
    }

    pub async fn likes(&self, trip_id: &str, user_id: Option<&str>) -> Result<Likes> {
        self.authorize_view(trip_id, user_id).await?;
        let likes = query!(
            r#"SELECT trip.like_count, EXISTS (SELECT 1 FROM trip_like WHERE trip_id = trip.id AND user_id = ?) AS "liked!: bool"
               FROM trip_trip AS trip WHERE trip.id = ?"#,
            user_id,
            trip_id
        )
        .fetch_optional(self.database())
        .await?
        .ok_or_else(TripError::trip_not_found)?;
        Ok(Likes {
            count: likes.like_count,
            liked: likes.liked,
        })
    }

    pub async fn set_like(&self, trip_id: &str, user_id: &str, liked: bool) -> Result<Likes> {
        self.authorize_view(trip_id, Some(user_id)).await?;
        let count = retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            if liked {
                query!(
                    "INSERT INTO trip_like (trip_id, user_id, created_at) VALUES (?, ?, ?) ON DUPLICATE KEY UPDATE trip_id = trip_like.trip_id",
                    trip_id,
                    user_id,
                    Timestamp::now()
                )
                .execute(&mut *transaction)
                .await?;
            } else {
                query!("DELETE FROM trip_like WHERE trip_id = ? AND user_id = ?", trip_id, user_id)
                    .execute(&mut *transaction)
                    .await?;
            }
            let count = query_scalar!(r#"SELECT COUNT(*) AS "count: i32" FROM trip_like WHERE trip_id = ?"#, trip_id)
                .fetch_one(&mut *transaction)
                .await?;
            query!("UPDATE trip_trip SET like_count = ? WHERE id = ?", count, trip_id)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
            Ok(count)
        })
        .await?;
        Ok(Likes { count, liked })
    }

    /// Puts a trip at the end of the favorites of a user, or takes it out of them.
    pub async fn set_favorite(&self, trip_id: &str, user_id: &str, is_favorite: bool) -> Result<()> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            if is_favorite {
                let last: Option<i32> = query_scalar!("SELECT MAX(sort_order) FROM trip_favorite WHERE user_id = ?", user_id)
                    .fetch_one(&mut *transaction)
                    .await?;
                query!(
                    "INSERT INTO trip_favorite (user_id, trip_id, sort_order, created_at) VALUES (?, ?, ?, ?)
                     ON DUPLICATE KEY UPDATE trip_id = trip_favorite.trip_id",
                    user_id,
                    trip_id,
                    last.map_or(0, |last| last + 1),
                    Timestamp::now()
                )
                .execute(&mut *transaction)
                .await?;
            } else {
                query!("DELETE FROM trip_favorite WHERE user_id = ? AND trip_id = ?", user_id, trip_id)
                    .execute(&mut *transaction)
                    .await?;
            }
            Ok(transaction.commit().await?)
        })
        .await
    }
}
