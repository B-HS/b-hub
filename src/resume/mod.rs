mod content;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{MySqlPool, types::Json};

use crate::{
    error::{AppError, Result},
    time::Timestamp,
};
use content::{Content, TypedContent};

pub use content::WebResume;

const DEFAULT_LIMIT: u32 = 20;

/// The resumes that users write.
#[derive(Clone)]
pub struct Resumes {
    database: MySqlPool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    pub id: i32,
    pub user_id: String,
    pub r#type: String,
    pub title: String,
    pub data: Value,
    pub is_public: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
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
pub struct ResumeFilter {
    r#type: Option<ResumeType>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 50))]
    pub limit: u32,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct NewResume {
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
pub struct ResumeChanges {
    #[garde(length(chars, min = 1, max = 255))]
    title: Option<String>,
    data: Option<Content>,
    is_public: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicWebResume {
    web_resume: Value,
    updated_at: Timestamp,
}

impl Resumes {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    /// Returns one page of the resumes of a user and how many there are in total.
    pub async fn list(&self, user_id: &str, filter: &ResumeFilter) -> sqlx::Result<(Vec<Resume>, i64)> {
        let kind = filter.r#type.as_ref().map(AsRef::as_ref);
        let resumes = sqlx::query_as!(
            Resume,
            r#"SELECT id, user_id, type, title, data, is_public AS "is_public: bool", created_at, updated_at
               FROM resumes WHERE user_id = ? AND type = COALESCE(?, type)
               ORDER BY updated_at DESC, id DESC LIMIT ? OFFSET ?"#,
            user_id,
            kind,
            filter.limit,
            u64::from(filter.page - 1) * u64::from(filter.limit)
        )
        .fetch_all(&self.database);
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM resumes WHERE user_id = ? AND type = COALESCE(?, type)",
            user_id,
            kind
        )
        .fetch_one(&self.database);
        tokio::try_join!(resumes, total)
    }

    pub async fn find(&self, id: i32, user_id: &str) -> Result<Resume> {
        sqlx::query_as!(
            Resume,
            r#"SELECT id, user_id, type, title, data, is_public AS "is_public: bool", created_at, updated_at
               FROM resumes WHERE id = ? AND user_id = ?"#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::ResumeNotFound)
    }

    pub async fn create(&self, user_id: &str, resume: NewResume) -> Result<u64> {
        let (kind, content) = resume.content.into_parts();
        let inserted = sqlx::query!(
            "INSERT INTO resumes (user_id, type, title, data, is_public) VALUES (?, ?, ?, ?, ?)",
            user_id,
            kind,
            resume.title,
            Json(content),
            resume.is_public
        )
        .execute(&self.database)
        .await?;
        Ok(inserted.last_insert_id())
    }

    pub async fn update(&self, id: i32, user_id: &str, changes: ResumeChanges) -> Result<()> {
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
            user_id
        )
        .execute(&self.database)
        .await?;
        require_one(updated.rows_affected())
    }

    pub async fn delete(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM resumes WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        require_one(deleted.rows_affected())
    }

    /// The site shows the administrator's most recently updated web resume.
    pub async fn public_web(&self) -> Result<PublicWebResume> {
        sqlx::query_as!(
            PublicWebResume,
            "SELECT resumes.data AS web_resume, resumes.updated_at
             FROM resumes JOIN user ON user.id = resumes.user_id
             WHERE resumes.type = 'web'
             ORDER BY user.role <=> 'admin' DESC, resumes.updated_at DESC
             LIMIT 1"
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::ResumeNotFound)
    }

    /// Replaces the web resume that the site shows.
    pub async fn update_web(&self, resume: WebResume) -> Result<()> {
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
        .execute(&self.database)
        .await?;
        require_one(updated.rows_affected())
    }
}

fn require_one(rows: u64) -> Result<()> {
    if rows == 0 {
        return Err(AppError::ResumeNotFound);
    }
    Ok(())
}
