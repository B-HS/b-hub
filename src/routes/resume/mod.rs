mod content;

use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{MySqlPool, types::Json};

use crate::{
    AppState,
    error::{AppError, Result},
    extract::{AdminUser, CurrentUser, Id, ValidJson, ValidQuery},
    response::{Page, Success},
    time::Timestamp,
};
use content::{Content, TypedContent, WebResume};

const DEFAULT_LIST_LIMIT: u32 = 20;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(show).patch(update).delete(remove))
        .route("/web", patch(update_web))
        .route("/public/web", get(show_public_web))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Resume {
    id: i32,
    user_id: String,
    r#type: String,
    title: String,
    data: Value,
    is_public: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Clone, Copy, Deserialize, strum::AsRefStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
enum ResumeType {
    Resume,
    Cv,
    Web,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct ListQuery {
    r#type: Option<ResumeType>,
    #[garde(range(min = 1))]
    page: Option<u32>,
    #[garde(range(min = 1, max = 50))]
    limit: Option<u32>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct NewResume {
    #[garde(length(chars, min = 1, max = 255))]
    title: String,
    #[serde(default)]
    is_public: bool,
    #[serde(flatten)]
    content: TypedContent,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct ResumeChanges {
    #[garde(length(chars, min = 1, max = 255))]
    title: Option<String>,
    data: Option<Content>,
    is_public: Option<bool>,
}

#[derive(Serialize)]
struct Created {
    id: u64,
}

#[derive(Serialize)]
struct Done {
    success: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicWebResume {
    web_resume: Value,
    updated_at: Timestamp,
}

async fn list(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidQuery(query): ValidQuery<ListQuery>,
) -> Result<Page<Resume>> {
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let kind = query.r#type.as_ref().map(AsRef::as_ref);
    let resumes = sqlx::query_as!(
        Resume,
        r#"SELECT id, user_id, type, title, data, is_public AS "is_public: bool", created_at, updated_at
           FROM resumes WHERE user_id = ? AND type = COALESCE(?, type)
           ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?"#,
        user.id,
        kind,
        limit,
        u64::from(page - 1) * u64::from(limit)
    )
    .fetch_all(&database);
    let total = sqlx::query_scalar!(
        "SELECT COUNT(*) FROM resumes WHERE user_id = ? AND type = COALESCE(?, type)",
        user.id,
        kind
    )
    .fetch_one(&database);
    let (items, total) = tokio::try_join!(resumes, total)?;
    Ok(Page { items, page, limit, total })
}

async fn show(CurrentUser(user): CurrentUser, State(database): State<MySqlPool>, Id(id): Id) -> Result<Success<Resume>> {
    sqlx::query_as!(
        Resume,
        r#"SELECT id, user_id, type, title, data, is_public AS "is_public: bool", created_at, updated_at
           FROM resumes WHERE id = ? AND user_id = ?"#,
        id,
        user.id
    )
    .fetch_optional(&database)
    .await?
    .map(Success)
    .ok_or(AppError::ResumeNotFound)
}

async fn create(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    ValidJson(resume): ValidJson<NewResume>,
) -> Result<Success<Created>> {
    let (kind, content) = resume.content.into_parts();
    let inserted = sqlx::query!(
        "INSERT INTO resumes (user_id, type, title, data, is_public) VALUES (?, ?, ?, ?, ?)",
        user.id,
        kind,
        resume.title,
        Json(content),
        resume.is_public
    )
    .execute(&database)
    .await?;
    Ok(Success(Created {
        id: inserted.last_insert_id(),
    }))
}

async fn update(
    CurrentUser(user): CurrentUser,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(changes): ValidJson<ResumeChanges>,
) -> Result<Success<Done>> {
    let is_changed = changes.title.is_some() || changes.data.is_some() || changes.is_public.is_some();
    let updated = sqlx::query!(
        "UPDATE resumes
         SET title = COALESCE(?, title), data = COALESCE(?, data), is_public = COALESCE(?, is_public), updated_at = IF(?, ?, updated_at)
         WHERE id = ? AND user_id = ?",
        changes.title,
        changes.data.map(Json),
        changes.is_public,
        is_changed,
        Timestamp::now(),
        id,
        user.id
    )
    .execute(&database)
    .await?;
    done_if_found(updated.rows_affected())
}

async fn remove(CurrentUser(user): CurrentUser, State(database): State<MySqlPool>, Id(id): Id) -> Result<Success<Done>> {
    let deleted = sqlx::query!("DELETE FROM resumes WHERE id = ? AND user_id = ?", id, user.id)
        .execute(&database)
        .await?;
    done_if_found(deleted.rows_affected())
}

/// The site shows the administrator's most recently updated web resume.
async fn show_public_web(State(database): State<MySqlPool>) -> Result<Success<PublicWebResume>> {
    sqlx::query_as!(
        PublicWebResume,
        "SELECT resumes.data AS web_resume, resumes.updated_at
         FROM resumes JOIN user ON user.id = resumes.user_id
         WHERE resumes.type = 'web'
         ORDER BY user.role <=> 'admin' DESC, resumes.updated_at DESC
         LIMIT 1"
    )
    .fetch_optional(&database)
    .await?
    .map(Success)
    .ok_or(AppError::ResumeNotFound)
}

async fn update_web(_: AdminUser, State(database): State<MySqlPool>, ValidJson(resume): ValidJson<WebResume>) -> Result<Success<Done>> {
    let updated = sqlx::query!(
        "UPDATE resumes
         JOIN (SELECT resumes.id FROM resumes JOIN user ON user.id = resumes.user_id
               WHERE resumes.type = 'web'
               ORDER BY user.role <=> 'admin' DESC, resumes.updated_at DESC
               LIMIT 1) AS shown ON shown.id = resumes.id
         SET resumes.data = ?, resumes.updated_at = ?",
        Json(resume),
        Timestamp::now()
    )
    .execute(&database)
    .await?;
    done_if_found(updated.rows_affected())
}

fn done_if_found(rows: u64) -> Result<Success<Done>> {
    if rows == 0 {
        return Err(AppError::ResumeNotFound);
    }
    Ok(Success(Done { success: true }))
}
