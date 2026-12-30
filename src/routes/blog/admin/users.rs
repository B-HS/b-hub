use axum::{Router, extract::State, routing::get};
use serde::Serialize;
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::Permitted,
    response::Success,
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/users", get(users))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UserOverview {
    id: String,
    name: String,
    email: String,
    image: Option<String>,
    role: Option<String>,
    created_at: Timestamp,
    /// Posts do not record their author.
    posts_count: i64,
    comments_count: i64,
}

#[derive(Serialize)]
struct Users {
    users: Vec<UserOverview>,
}

async fn users(_: Permitted<resource::User, action::List>, State(database): State<MySqlPool>) -> Result<Success<Users>> {
    let users = sqlx::query_as!(
        UserOverview,
        r#"
        SELECT user.id, user.name, user.email, user.image, user.role, user.created_at, 0 AS "posts_count!",
               COUNT(comments.commentId) AS comments_count
        FROM user
        LEFT JOIN comments ON comments.userId = user.id
        GROUP BY user.id
        ORDER BY user.created_at DESC
        "#
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(Users { users }))
}
