use axum::{Router, extract::State, routing::get};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    error::Result,
    extract::{CurrentUser, Permitted, ValidQuery},
    listing::{MAX_LIMIT, Paging, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/follows", get(follows))
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct FollowQuery {
    /// Finds whom somebody follows as well as who follows them.
    user_id: Option<String>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Follow {
    follower_id: String,
    follower_email: Option<String>,
    following_id: String,
    following_email: Option<String>,
    created_at: Timestamp,
}

/// Lists who follows whom. The addresses of both are only for those who may look at users.
async fn follows(
    _: Permitted<resource::Message, action::Read>,
    user: CurrentUser,
    State(database): State<MySqlPool>,
    ValidQuery(FollowQuery { user_id, page, limit }): ValidQuery<FollowQuery>,
) -> Result<Page<Follow>> {
    let may_see_users = user.can(Resource::User, Action::Get);
    let rows = sqlx::query_as!(
        Follow,
        r#"
        SELECT follows.followerId AS follower_id, IF(?, follower.email, NULL) AS "follower_email: String",
               follows.followingId AS following_id, IF(?, following.email, NULL) AS "following_email: String", follows.created_at
        FROM follows
        JOIN user AS follower ON follower.id = follows.followerId
        JOIN user AS following ON following.id = follows.followingId
        WHERE ? IS NULL OR follows.followerId = ? OR follows.followingId = ?
        ORDER BY follows.created_at DESC, follows.followerId, follows.followingId
        LIMIT ? OFFSET ?
        "#,
        may_see_users,
        may_see_users,
        user_id,
        user_id,
        user_id,
        limit,
        Paging::new(page, limit).offset()
    );
    let total = sqlx::query_scalar!(
        "SELECT COUNT(*) FROM follows WHERE ? IS NULL OR followerId = ? OR followingId = ?",
        user_id,
        user_id,
        user_id
    );
    let (items, total) = tokio::try_join!(rows.fetch_all(&database), total.fetch_one(&database))?;
    Ok(Page { items, page, limit, total })
}
