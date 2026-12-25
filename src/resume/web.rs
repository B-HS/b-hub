//! The resume that the site shows.

use serde::Serialize;
use serde_json::Value;
use sqlx::{MySql, MySqlExecutor, Transaction};

use super::{BasedOn, Resumes, Revision, WebResume};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Selects columns of the resume that the site shows, which is the web resume that an administrator updated last.
macro_rules! select_shown {
    ($columns:literal) => {
        sqlx::query!(
            "SELECT "
                + $columns
                + " FROM resumes
             WHERE id = (SELECT resumes.id FROM resumes JOIN user ON user.id = resumes.user_id
                         WHERE resumes.type = 'web' AND FIND_IN_SET('admin', user.role)
                         ORDER BY resumes.updated_at DESC, resumes.id DESC
                         LIMIT 1)"
        )
    };
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicWebResume {
    web_resume: Value,
    updated_at: Timestamp,
    revision: Revision,
}

impl PublicWebResume {
    fn new(web_resume: Value, revision: Revision) -> Self {
        Self {
            web_resume,
            updated_at: revision.updated_at,
            revision,
        }
    }
}

/// Finds out which resume the site shows.
pub async fn shown_id(executor: impl MySqlExecutor<'_>) -> sqlx::Result<Option<i32>> {
    let shown = select_shown!("id").fetch_optional(executor).await?;
    Ok(shown.map(|shown| shown.id))
}

impl Resumes {
    pub async fn is_shown_on_site(&self, id: i32) -> sqlx::Result<bool> {
        Ok(shown_id(&self.database).await? == Some(id))
    }

    /// Locks the resume that the site shows. By the time it is locked the site may show another one, which is tried next.
    /// That takes a new transaction, because this one would keep seeing the resumes as they were.
    ///
    /// Only that row is locked, and by its id like everywhere else. Locking what is searched would lock its index first,
    /// which ends in a deadlock with those who have locked the row and are about to change the index.
    async fn lock_shown(&self) -> Result<(Transaction<'static, MySql>, Revision)> {
        loop {
            let id = shown_id(&self.database).await?.ok_or(AppError::ResumeNotFound)?;
            let mut transaction = self.database.begin().await?;
            let locked = sqlx::query!("SELECT updated_at FROM resumes WHERE id = ? FOR UPDATE", id)
                .fetch_optional(&mut *transaction)
                .await?;
            if let Some(locked) = locked
                && shown_id(&mut *transaction).await? == Some(id)
            {
                let updated_at = locked.updated_at;
                return Ok((transaction, Revision { id, updated_at }));
            }
            transaction.rollback().await?;
        }
    }

    pub async fn public_web(&self) -> Result<PublicWebResume> {
        let shown = select_shown!("id, data, updated_at")
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::ResumeNotFound)?;
        let revision = Revision {
            id: shown.id,
            updated_at: shown.updated_at,
        };
        Ok(PublicWebResume::new(shown.data, revision))
    }

    /// Replaces the web resume that the site shows.
    pub async fn update_web(&self, resume: WebResume, based_on: &BasedOn) -> Result<PublicWebResume> {
        let (mut transaction, shown) = self.lock_shown().await?;
        based_on.check(shown)?;
        let updated = PublicWebResume::new(serde_json::to_value(resume)?, shown.next());
        sqlx::query!(
            "UPDATE resumes SET data = ?, updated_at = ? WHERE id = ?",
            updated.web_resume,
            updated.updated_at,
            shown.id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(updated)
    }
}
