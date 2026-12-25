//! What administrators do with the resumes of all users.

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;

use super::{ResumeType, Resumes, require_one, web::shown_id};
use crate::{
    error::{AppError, Result},
    listing::{Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
pub struct UserResumeFilter {
    q: Option<String>,
    r#type: Option<ResumeType>,
    is_public: Option<bool>,
    user_id: Option<String>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// The resume of any user, without its content.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserResume {
    id: i32,
    user_id: String,
    user_email: String,
    r#type: String,
    title: String,
    is_public: bool,
    #[sqlx(default)]
    is_shown_on_site: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Serialize)]
pub struct UserResumeWithContent {
    #[serde(flatten)]
    resume: UserResume,
    data: Value,
}

impl Resumes {
    /// Returns one page of the resumes of all users.
    pub async fn list_of_everyone(&self, filter: &UserResumeFilter) -> sqlx::Result<Page<UserResume>> {
        let listing = Listing {
            columns: "resumes.id, resumes.user_id, user.email AS user_email, resumes.type, resumes.title, resumes.is_public, \
                      resumes.created_at, resumes.updated_at",
            from: "resumes JOIN user ON user.id = resumes.user_id",
            order: &Order::Desc.by("resumes.created_at", "resumes.id"),
        };
        let page = listing.page(&self.database, Paging::new(filter.page, filter.limit), |resumes| {
            resumes.contains(&["resumes.title"], filter.q.as_deref());
            resumes.equals("resumes.type", filter.r#type);
            resumes.equals("resumes.is_public", filter.is_public);
            resumes.equals("resumes.user_id", filter.user_id.clone());
        });
        let (mut page, shown): (Page<UserResume>, _) = tokio::try_join!(page, shown_id(&self.database))?;
        for resume in &mut page.items {
            resume.is_shown_on_site = shown == Some(resume.id);
        }
        Ok(page)
    }

    async fn find_overview(&self, id: i32) -> Result<UserResume> {
        let shown = shown_id(&self.database).await?;
        sqlx::query_as!(
            UserResume,
            r#"
            SELECT resumes.id, resumes.user_id, user.email AS user_email, resumes.type, resumes.title,
                   resumes.is_public AS "is_public: bool", resumes.id <=> ? AS "is_shown_on_site!: bool",
                   resumes.created_at, resumes.updated_at
            FROM resumes
            JOIN user ON user.id = resumes.user_id
            WHERE resumes.id = ?
            "#,
            shown,
            id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::ResumeNotFound)
    }

    pub async fn find_of_anyone(&self, id: i32) -> Result<UserResumeWithContent> {
        let resume = self.find_overview(id).await?;
        let data = sqlx::query_scalar!("SELECT data FROM resumes WHERE id = ?", id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::ResumeNotFound)?;
        Ok(UserResumeWithContent { resume, data })
    }

    /// Publishes or hides a resume. This does not count as an update, so the site goes on showing the same resume.
    pub async fn set_visibility(&self, id: i32, is_public: bool) -> Result<UserResume> {
        let updated = sqlx::query!("UPDATE resumes SET is_public = ? WHERE id = ?", is_public, id)
            .execute(&self.database)
            .await?;
        require_one(updated.rows_affected())?;
        self.find_overview(id).await
    }

    /// Deletes the resume of any user. The one that the site shows is kept unless the deletion is forced.
    pub async fn delete_of_anyone(&self, id: i32, force: bool) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        // New content could otherwise make it the shown one between the check and the deletion.
        sqlx::query!("SELECT id FROM resumes WHERE id = ? FOR UPDATE", id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(AppError::ResumeNotFound)?;
        if !force && shown_id(&mut *transaction).await? == Some(id) {
            return Err(AppError::ResumeShownOnSite);
        }
        sqlx::query!("DELETE FROM resumes WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}
