use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use serde::Serialize;
use sqlx::{MySqlConnection, MySqlPool};

use crate::{
    AppState,
    access::{self, Action, Resource, action, resource},
    error::{AppError, Result, retry_locked},
    extract::{CurrentUser, Id, Permitted, Reason},
    response::Success,
    time::Timestamp,
    user_cleanup::{self, AfterDeletion, UserCleanups},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/users", get(users)).route("/users/{id}", delete(remove_user))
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

#[derive(Serialize)]
struct DeletedUser {
    id: String,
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

/// Lists who can sign in and appoint others. They stay the same until the transaction ends, because two of them may be deleting
/// each other.
async fn lock_administrators(connection: &mut MySqlConnection) -> sqlx::Result<Vec<String>> {
    let users = sqlx::query!(
        "
        SELECT id, role
        FROM user
        WHERE role IS NOT NULL AND NOT (COALESCE(banned, FALSE) AND (ban_expires IS NULL OR ban_expires > ?))
        FOR UPDATE
        ",
        Timestamp::now()
    )
    .fetch_all(connection)
    .await?;
    let administrators = users
        .into_iter()
        .filter(|user| access::allows(user.role.as_deref(), Resource::User, Action::SetRole));
    Ok(administrators.map(|user| user.id).collect())
}

/// Deletes somebody else with everything they own. Somebody always remains who can manage the users.
async fn remove_user(
    _: Permitted<resource::User, action::Delete>,
    CurrentUser(current): CurrentUser,
    State(database): State<MySqlPool>,
    State(cleanups): State<UserCleanups>,
    Id(id): Id<String>,
) -> Result<Success<DeletedUser>> {
    let left = retry_locked(|| delete_user(&database, &cleanups, &current.id, &id)).await??;
    user_cleanup::finish(left);
    Ok(Success(DeletedUser { id }))
}

/// Returns what is left to do, or why the user stays.
async fn delete_user(
    database: &MySqlPool,
    cleanups: &UserCleanups,
    current_id: &str,
    id: &str,
) -> sqlx::Result<Result<Vec<AfterDeletion>>> {
    let mut transaction = database.begin().await?;
    let administrators = lock_administrators(&mut transaction).await?;
    // The database does not tell the case of ids apart, so this compares the one that it finds.
    let found = sqlx::query_scalar!("SELECT id FROM user WHERE id = ?", id)
        .fetch_optional(&mut *transaction)
        .await?;
    if found.as_deref() == Some(current_id) {
        return Ok(Err(AppError::invalid_field("id", Reason::InvalidValue)));
    }
    if administrators.iter().all(|administrator| Some(administrator) == found.as_ref()) {
        return Ok(Err(AppError::LastAdmin));
    }
    let left = cleanups.run(&mut transaction, id).await?;
    sqlx::query!("DELETE FROM user WHERE id = ?", id).execute(&mut *transaction).await?;
    transaction.commit().await?;
    Ok(Ok(left))
}
