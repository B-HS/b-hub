mod admin;
mod content;
mod revision;
mod web;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, MySqlPool, types::Json};

use crate::{
    error::{AppError, Result},
    listing::{Conditions, Listing, Paging, default_limit, first_page},
    response::Page,
    time::Timestamp,
};
use content::{Content, ResumeType};

pub use admin::{UserResume, UserResumeFilter, UserResumeWithContent};
pub use content::WebResume;
pub use revision::{BasedOn, Revision};
pub use web::PublicWebResume;

/// The resumes that users write.
#[derive(Clone)]
pub struct Resumes {
    database: MySqlPool,
}

#[derive(FromRow, Serialize)]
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

impl Resume {
    pub fn revision(&self) -> Revision {
        Revision {
            id: self.id,
            updated_at: self.updated_at,
        }
    }
}

/// A resume of the user without its content.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeSummary {
    id: i32,
    user_id: String,
    r#type: String,
    title: String,
    is_public: bool,
    #[sqlx(default)]
    is_shown_on_site: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum View {
    #[default]
    Full,
    Summary,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ResumeFilter {
    #[serde(default)]
    view: View,
    q: Option<String>,
    r#type: Option<ResumeType>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 50))]
    pub limit: u32,
}

impl ResumeFilter {
    pub fn wants_summaries(&self) -> bool {
        self.view == View::Summary
    }

    fn paging(&self) -> Paging {
        Paging::new(self.page, self.limit)
    }

    fn apply(&self, user_id: &str, resumes: &mut Conditions<'_>) {
        resumes.equals("user_id", Some(user_id.to_owned()));
        resumes.equals("type", self.r#type);
        resumes.contains(&["title"], self.q.as_deref());
    }
}

/// Lists the resumes of a user, the last updated one first.
fn list_own(columns: &str) -> Listing<'_> {
    Listing {
        columns,
        from: "resumes",
        order: "updated_at DESC, id DESC",
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct NewResume {
    #[garde(length(chars, min = 1, max = 255))]
    title: String,
    #[serde(default)]
    is_public: bool,
    r#type: ResumeType,
    /// Its type depends on that of the resume.
    data: Value,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct ResumeChanges {
    #[garde(length(chars, min = 1, max = 255))]
    title: Option<String>,
    /// Its type depends on that of the stored resume.
    data: Option<Value>,
    is_public: Option<bool>,
}

impl Resumes {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    /// Returns one page of the resumes of a user and how many there are in total.
    pub async fn list(&self, user_id: &str, filter: &ResumeFilter) -> sqlx::Result<(Vec<Resume>, i64)> {
        list_own("id, user_id, type, title, data, is_public, created_at, updated_at")
            .fetch(&self.database, filter.paging(), |resumes| filter.apply(user_id, resumes))
            .await
    }

    /// Returns one page of the resumes of a user without reading their contents.
    pub async fn list_summaries(&self, user_id: &str, filter: &ResumeFilter) -> sqlx::Result<Page<ResumeSummary>> {
        let listing = list_own("id, user_id, type, title, is_public, created_at, updated_at");
        let page = listing.page(&self.database, filter.paging(), |resumes| filter.apply(user_id, resumes));
        let (mut page, shown): (Page<ResumeSummary>, _) = tokio::try_join!(page, web::shown_id(&self.database))?;
        for resume in &mut page.items {
            resume.is_shown_on_site = shown == Some(resume.id);
        }
        Ok(page)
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
        let content = Content::read(resume.r#type, resume.data)?;
        let inserted = sqlx::query!(
            "INSERT INTO resumes (user_id, type, title, data, is_public) VALUES (?, ?, ?, ?, ?)",
            user_id,
            resume.r#type.as_ref(),
            resume.title,
            Json(content),
            resume.is_public
        )
        .execute(&self.database)
        .await?;
        Ok(inserted.last_insert_id())
    }

    /// Changes a resume. Only new content counts as an update, because the site shows the web resume that was updated last.
    pub async fn update(&self, id: i32, user_id: &str, changes: ResumeChanges, based_on: &BasedOn) -> Result<Revision> {
        let mut transaction = self.database.begin().await?;
        let stored = sqlx::query!(
            r#"SELECT type AS "kind: ResumeType", updated_at FROM resumes WHERE id = ? AND user_id = ? FOR UPDATE"#,
            id,
            user_id
        )
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::ResumeNotFound)?;
        let content = changes.data.map(|data| Content::read_changed(stored.kind, data)).transpose()?;
        let current = Revision {
            id,
            updated_at: stored.updated_at,
        };
        based_on.check(current)?;
        let revision = if content.is_some() { current.next() } else { current };
        sqlx::query!(
            "UPDATE resumes
             SET title = COALESCE(?, title), data = COALESCE(?, data), is_public = COALESCE(?, is_public), updated_at = ?
             WHERE id = ?",
            changes.title,
            content.map(Json),
            changes.is_public,
            revision.updated_at,
            id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(revision)
    }

    pub async fn delete(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM resumes WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        require_one(deleted.rows_affected())
    }
}

fn require_one(rows: u64) -> Result<()> {
    if rows == 0 {
        return Err(AppError::ResumeNotFound);
    }
    Ok(())
}
