use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;

use super::{Trender, filter::push_ids};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::comma_separated,
};

const MAX_IDS: usize = 100;

/// The articles and reports on a screen, whose marks are looked up at once.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct MarkFilter {
    #[serde(default, deserialize_with = "comma_separated")]
    #[garde(length(max = MAX_IDS))]
    article_ids: Vec<i64>,
    #[serde(default, deserialize_with = "comma_separated")]
    #[garde(length(max = MAX_IDS))]
    report_ids: Vec<i64>,
}

/// Which of the requested articles and reports a user has opened or bookmarked.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Marks {
    viewed_article_ids: Vec<i64>,
    bookmarked_article_ids: Vec<i64>,
    bookmarked_report_ids: Vec<i64>,
}

/// Only what exists can be marked, which the foreign keys check.
fn missing(error: sqlx::Error, target: AppError) -> AppError {
    match &error {
        sqlx::Error::Database(cause) if cause.is_foreign_key_violation() => target,
        _ => error.into(),
    }
}

/// Marks are set and taken back at the same time, and MySQL ends one of two statements that wait for each other on the same index.
impl Trender {
    pub async fn marks(&self, user_id: &str, filter: &MarkFilter) -> sqlx::Result<Marks> {
        let (viewed_article_ids, bookmarked_article_ids, bookmarked_report_ids) = tokio::try_join!(
            self.marked("trender_article_views", "article_id", user_id, &filter.article_ids),
            self.marked("trender_article_bookmarks", "article_id", user_id, &filter.article_ids),
            self.marked("trender_report_bookmarks", "report_id", user_id, &filter.report_ids)
        )?;
        Ok(Marks {
            viewed_article_ids,
            bookmarked_article_ids,
            bookmarked_report_ids,
        })
    }

    async fn marked(&self, table: &'static str, target: &'static str, user_id: &str, ids: &[i64]) -> sqlx::Result<Vec<i64>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = QueryBuilder::new(format!("SELECT {target} FROM {table} WHERE user_id = "));
        query.push_bind(user_id).push(format!(" AND {target} IN "));
        push_ids(&mut query, ids);
        query.push(format!(" ORDER BY {target}"));
        query.build_query_scalar().fetch_all(&self.database).await
    }

    pub async fn bookmark_article(&self, user_id: &str, article_id: i64) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO trender_article_bookmarks (user_id, article_id) VALUES (?, ?)
                 ON DUPLICATE KEY UPDATE user_id = trender_article_bookmarks.user_id",
                user_id,
                article_id
            )
            .execute(&self.database)
            .await
        })
        .await
        .map_err(|error| missing(error, AppError::TrenderArticleNotFound))?;
        Ok(())
    }

    pub async fn remove_article_bookmark(&self, user_id: &str, article_id: i64) -> sqlx::Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "DELETE FROM trender_article_bookmarks WHERE user_id = ? AND article_id = ?",
                user_id,
                article_id
            )
            .execute(&self.database)
            .await
        })
        .await
        .map(drop)
    }

    pub async fn bookmark_report(&self, user_id: &str, report_id: i64) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO trender_report_bookmarks (user_id, report_id) VALUES (?, ?)
                 ON DUPLICATE KEY UPDATE user_id = trender_report_bookmarks.user_id",
                user_id,
                report_id
            )
            .execute(&self.database)
            .await
        })
        .await
        .map_err(|error| missing(error, AppError::TrenderReportNotFound))?;
        Ok(())
    }

    pub async fn remove_report_bookmark(&self, user_id: &str, report_id: i64) -> sqlx::Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "DELETE FROM trender_report_bookmarks WHERE user_id = ? AND report_id = ?",
                user_id,
                report_id
            )
            .execute(&self.database)
            .await
        })
        .await
        .map(drop)
    }

    /// Remembers that a user has opened an article.
    pub async fn view_article(&self, user_id: &str, article_id: i64) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO trender_article_views (user_id, article_id) VALUES (?, ?)
                 ON DUPLICATE KEY UPDATE user_id = trender_article_views.user_id",
                user_id,
                article_id
            )
            .execute(&self.database)
            .await
        })
        .await
        .map_err(|error| missing(error, AppError::TrenderArticleNotFound))?;
        Ok(())
    }
}
