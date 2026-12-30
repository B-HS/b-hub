use futures_util::{FutureExt, future::BoxFuture};
use sqlx::{MySql, MySqlConnection, QueryBuilder, query, query_scalar};

use super::Trip;
use crate::{
    sql::push_list,
    user_cleanup::{AfterDeletion, UserCleanup},
};

impl UserCleanup for Trip {
    /// Deletes what a user has here before the hub deletes the user. The days of trips go first, because their entries hold on to the kinds of
    /// the trip. Others keep their trips and posts, which count what is left of the likes and comments.
    ///
    /// Everything that a user adds refers to the profile. Once that is locked, requests that are still running have either added their rows,
    /// or wait and are refused. What is there is then read with locks, because other reads may show an older state. Requests that have locked
    /// a trip or a post and wait for the profile can force this transaction to start again.
    fn clean_up<'a>(
        &'a self,
        transaction: &'a mut MySqlConnection,
        user_id: &'a str,
    ) -> BoxFuture<'a, sqlx::Result<Option<AfterDeletion>>> {
        async move {
            query_scalar!("SELECT user_id FROM trip_profile WHERE user_id = ? FOR UPDATE", user_id)
                .fetch_optional(&mut *transaction)
                .await?;
            let pictures = query_scalar!("SELECT `key` FROM trip_upload WHERE owner_id = ? FOR SHARE", user_id)
                .fetch_all(&mut *transaction)
                .await?;
            let trips = query_scalar!(
                "SELECT trip.id FROM trip_trip AS trip
                 WHERE trip.owner_id = ? OR trip.id IN (SELECT trip_id FROM trip_like WHERE user_id = ? FOR SHARE) ORDER BY trip.id FOR UPDATE",
                user_id,
                user_id
            )
            .fetch_all(&mut *transaction)
            .await?;
            let posts = query_scalar!(
                "SELECT post.id FROM trip_post AS post
                 WHERE post.id IN (SELECT post_id FROM trip_post_like WHERE user_id = ? FOR SHARE)
                    OR post.id IN (SELECT post_id FROM trip_comment WHERE author_id = ? FOR SHARE) ORDER BY post.id FOR UPDATE",
                user_id,
                user_id
            )
            .fetch_all(&mut *transaction)
            .await?;
            query!(
                "DELETE trip_day FROM trip_day JOIN trip_trip ON trip_trip.id = trip_day.trip_id WHERE trip_trip.owner_id = ?",
                user_id
            )
            .execute(&mut *transaction)
            .await?;
            query!("DELETE FROM trip_trip WHERE owner_id = ?", user_id)
                .execute(&mut *transaction)
                .await?;
            query!("DELETE FROM trip_profile WHERE user_id = ?", user_id)
                .execute(&mut *transaction)
                .await?;
            recount(
                transaction,
                "UPDATE trip_trip SET like_count = (SELECT COUNT(*) FROM trip_like WHERE trip_id = trip_trip.id) WHERE id IN ",
                &trips,
            )
            .await?;
            recount(
                transaction,
                "UPDATE trip_post SET
                    like_count = (SELECT COUNT(*) FROM trip_post_like WHERE post_id = trip_post.id),
                    comment_count = (SELECT COUNT(*) FROM trip_comment WHERE post_id = trip_post.id AND deleted_at IS NULL),
                    accepted_comment_id = (SELECT id FROM trip_comment WHERE id = trip_post.accepted_comment_id)
                 WHERE id IN ",
                &posts,
            )
            .await?;
            Ok(self.delete_afterwards(pictures))
        }
        .boxed()
    }
}

impl Trip {
    /// Their records are gone by then, so the log names the files that stay.
    fn delete_afterwards(&self, keys: Vec<String>) -> Option<AfterDeletion> {
        let storage = self.pictures.clone().filter(|_| !keys.is_empty())?;
        if !self.deletes_pictures {
            return Some(Box::new(move || {
                tracing::info!(?keys, "pictures of a deleted user were kept, and their records are gone");
            }));
        }
        let background = self.services.background.clone();
        Some(Box::new(move || {
            background.spawn("trip upload cleanup", async move {
                for key in keys {
                    if let Err(error) = storage.delete(&key).await {
                        tracing::warn!(%error, key, "a picture of a deleted user could not be deleted");
                    }
                }
            });
        }))
    }
}

/// Runs a statement that ends where the list of rows begins.
async fn recount(connection: &mut MySqlConnection, statement: &'static str, ids: &[String]) -> sqlx::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut recounting: QueryBuilder<MySql> = QueryBuilder::new(statement);
    push_list(&mut recounting, ids);
    recounting.build().execute(connection).await?;
    Ok(())
}
