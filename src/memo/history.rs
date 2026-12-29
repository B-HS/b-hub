//! What pages were like before, and how they became what they are.

use std::collections::HashSet;

use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Memo, Operation,
    access::Role,
    activity::{self, Activity, ActivityKind, Source},
    document::{Stored, Written},
    page::Page,
    source::{Values, files_of},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// While somebody keeps writing, one version stays from this time.
const VERSION_INTERVAL: TimeDelta = TimeDelta::minutes(10);
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
const MAX_NAME_CHARS: usize = 100;
/// Versions with a name stay forever, so there cannot be any number of them.
const MAX_NAMED: i64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Reason {
    /// Somebody was writing, or has just stopped.
    Auto,
    /// The user wanted to keep it.
    Manual,
    /// Something else was about to take its place.
    Restore,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub reason: Reason,
    pub name: Option<String>,
    /// What the page was called then.
    pub title: String,
    /// The number that the text had then.
    pub revision: u32,
    pub user_name: Option<String>,
    pub created_at: Timestamp,
}

/// Either something that was done, or what the page was like.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Entry {
    Activity(Activity),
    Version(Version),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    items: Vec<Entry>,
    next_cursor: Option<Timestamp>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct HistoryQuery {
    /// Lists what is older than this.
    cursor: Option<Timestamp>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct VersionName {
    /// `null` lets the version go when its time has come. Clients leave it out for the version that they keep when the writing stops.
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Restoration {
    #[serde(default = "Uuid::new_v4")]
    pub(super) id: Uuid,
    /// Only brings back this block, and leaves everything else as it is.
    #[garde(inner(length(bytes, min = 1, max = 200)))]
    pub(super) block_id: Option<String>,
}

/// A version with its text, for an editor that compares it with another.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionDetail {
    #[serde(flatten)]
    version: Version,
    schema_version: u16,
    /// The whole document in base64.
    update: String,
    /// What the row had in the properties, if the page was one.
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Values>,
}

/// What a version keeps besides its title.
struct Kept {
    schema_version: u16,
    state: Vec<u8>,
    values: Option<Values>,
}

impl Entry {
    fn time(&self) -> Timestamp {
        match self {
            Self::Activity(activity) => activity.ended_at,
            Self::Version(version) => version.created_at,
        }
    }
}

impl Memo {
    /// Lists what was done with a page and the versions of it, the latest first.
    pub async fn history(&self, user_id: &str, page_id: Uuid, query: HistoryQuery) -> Result<History> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Viewer).await?;
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let activities = sqlx::query_as!(
            Activity,
            r#"SELECT activity.kind AS "kind: ActivityKind", activity.source AS "source: Source", activity.token_name,
                      user.name AS "user_name?", activity.details AS "details: Json<Value>", activity.started_at, activity.ended_at
               FROM memo_activity AS activity LEFT JOIN user ON user.id = activity.user_id
               WHERE activity.page_id = ? AND (? IS NULL OR activity.ended_at < ?)
               ORDER BY activity.ended_at DESC, activity.id DESC LIMIT ?"#,
            page.id,
            query.cursor,
            query.cursor,
            limit + 1
        );
        let (activities, versions) = tokio::try_join!(
            activities.fetch_all(&self.database),
            self.versions_before(&page.id, query.cursor, limit + 1)
        )?;
        let mut items: Vec<_> = activities
            .into_iter()
            .map(Entry::Activity)
            .chain(versions.into_iter().map(Entry::Version))
            .collect();
        items.sort_by_key(|entry| std::cmp::Reverse(entry.time().millis()));
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        Ok(History {
            next_cursor: items.last().filter(|_| has_more).map(Entry::time),
            items,
        })
    }

    pub async fn versions(&self, user_id: &str, page_id: Uuid, query: HistoryQuery) -> Result<History> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        let mut versions = self.versions_before(&page.id, query.cursor, limit + 1).await?;
        let has_more = versions.len() > limit as usize;
        versions.truncate(limit as usize);
        Ok(History {
            next_cursor: versions.last().filter(|_| has_more).map(|version| version.created_at),
            items: versions.into_iter().map(Entry::Version).collect(),
        })
    }

    async fn versions_before(&self, page_id: &str, time: Option<Timestamp>, limit: u32) -> sqlx::Result<Vec<Version>> {
        sqlx::query_as!(
            Version,
            r#"SELECT version.id, version.reason AS "reason: Reason", version.name, version.title, version.revision,
                      user.name AS "user_name?", version.created_at
               FROM memo_version AS version LEFT JOIN user ON user.id = version.created_by
               WHERE version.page_id = ? AND (? IS NULL OR version.created_at < ?)
               ORDER BY version.created_at DESC, version.id DESC LIMIT ?"#,
            page_id,
            time,
            time,
            limit
        )
        .fetch_all(&self.database)
        .await
    }

    /// Keeps what a page is like now.
    pub async fn add_version(&self, user_id: &str, page_id: Uuid, name: VersionName) -> Result<Version> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let reason = if name.name.is_some() {
            self.check_named(&page.id).await?;
            Reason::Manual
        } else {
            Reason::Auto
        };
        let stored = self.stored(user_id, page_id).await?;
        let id = self
            .keep_version(&page, stored, reason, name.name.as_deref(), Some(user_id))
            .await?;
        self.version(&page.id, &id).await
    }

    async fn check_named(&self, page_id: &str) -> Result<()> {
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_version WHERE page_id = ? AND name IS NOT NULL", page_id);
        if count.fetch_one(&self.database).await? >= MAX_NAMED {
            return Err(AppError::MemoLimitReached);
        }
        Ok(())
    }

    async fn version(&self, page_id: &str, id: &str) -> Result<Version> {
        let version = sqlx::query_as!(
            Version,
            r#"SELECT version.id, version.reason AS "reason: Reason", version.name, version.title, version.revision,
                      user.name AS "user_name?", version.created_at
               FROM memo_version AS version LEFT JOIN user ON user.id = version.created_by
               WHERE version.page_id = ? AND version.id = ?"#,
            page_id,
            id
        );
        version.fetch_optional(&self.database).await?.ok_or(AppError::MemoVersionNotFound)
    }

    /// Stores a document as a version of its page, and returns the name of that. If the text has not changed since the last one, that one
    /// gets the name instead.
    pub(super) async fn keep_version(
        &self,
        page: &Page,
        stored: Stored,
        reason: Reason,
        name: Option<&str>,
        user_id: Option<&str>,
    ) -> Result<String> {
        let values = self.values_of_page(page).await?;
        let last = sqlx::query!(
            r#"SELECT id, revision, name, title, property_values AS "values: Json<Values>" FROM memo_version WHERE page_id = ? ORDER BY created_at DESC, id DESC LIMIT 1"#,
            page.id
        );
        if let Some(last) = last.fetch_optional(&self.database).await?
            && last.revision == stored.revision
            && last.title == page.title
            && last.values.map(|Json(values)| values) == values
            && (name.is_none() || last.name.is_none())
        {
            if let Some(name) = name {
                sqlx::query!("UPDATE memo_version SET name = ?, reason = ? WHERE id = ?", name, reason, last.id)
                    .execute(&self.database)
                    .await?;
            }
            return Ok(last.id);
        }
        let (revision, schema_version) = (stored.revision, stored.schema_version);
        let (state, files) = stored.whole().await?;
        let of_values = values.iter().flat_map(files_of).copied();
        let files = files.into_iter().chain(of_values);
        let id = Uuid::new_v4().to_string();
        sqlx::query!(
            "INSERT INTO memo_version (id, page_id, reason, name, title, state, schema_version, revision, file_ids, property_values, created_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            page.id,
            reason,
            name,
            page.title,
            state,
            schema_version,
            revision,
            Json(files.map(|id| id.to_string()).collect::<HashSet<_>>()),
            values.map(Json),
            user_id
        )
        .execute(&self.database)
        .await?;
        self.delete_old_history(&page.id).await?;
        Ok(id)
    }

    /// Keeps what a page is like before a program writes all of it again.
    pub(super) async fn keep_version_before(&self, user_id: &str, page_id: Uuid) -> Result<()> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        if page.document_revision.is_some() {
            let stored = self.stored(user_id, page_id).await?;
            self.keep_version(&page, stored, Reason::Auto, None, Some(user_id)).await?;
        }
        Ok(())
    }

    /// Keeps a version from time to time while somebody writes.
    pub(super) async fn keep_version_now_and_then(&self, page_id: Uuid) -> Result<()> {
        let since = Timestamp::now() - VERSION_INTERVAL;
        let page = sqlx::query!(
            "SELECT page.id FROM memo_page AS page WHERE page.id = ? AND NOT EXISTS (SELECT 1 FROM memo_version AS version WHERE version.page_id = page.id AND version.created_at > ?)",
            page_id.to_string(),
            since
        );
        if page.fetch_optional(&self.database).await?.is_some() {
            self.keep_version_now(page_id).await?;
        }
        Ok(())
    }

    /// Keeps what a page is like now, without anybody asking for it.
    async fn keep_version_now(&self, page_id: Uuid) -> Result<()> {
        let page = sqlx::query!(
            "SELECT space.user_id, page.updated_by FROM memo_page AS page JOIN memo_space AS space ON space.id = page.space_id WHERE page.id = ?",
            page_id.to_string()
        );
        let Some(found) = page.fetch_optional(&self.database).await? else {
            return Ok(());
        };
        let page = self.found(&found.user_id, &page_id.to_string()).await?;
        let stored = self.stored(&found.user_id, page_id).await?;
        self.keep_version(&page, stored, Reason::Auto, None, found.updated_by.as_deref())
            .await?;
        Ok(())
    }

    /// The document of a version, as an update that makes it from nothing, and the values.
    async fn kept(&self, page_id: &str, id: &str) -> Result<Kept> {
        let version = sqlx::query!(
            r#"SELECT schema_version, state, property_values AS "values: Json<Values>" FROM memo_version WHERE page_id = ? AND id = ?"#,
            page_id,
            id
        );
        let version = version.fetch_optional(&self.database).await?.ok_or(AppError::MemoVersionNotFound)?;
        Ok(Kept {
            schema_version: version.schema_version,
            state: version.state,
            values: version.values.map(|Json(values)| values),
        })
    }

    pub async fn version_detail(&self, user_id: &str, page_id: Uuid, id: Uuid) -> Result<VersionDetail> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let version = self.version(&page.id, &id.to_string()).await?;
        let kept = self.kept(&page.id, &version.id).await?;
        Ok(VersionDetail {
            version,
            schema_version: kept.schema_version,
            update: BASE64_STANDARD.encode(kept.state),
            values: kept.values,
        })
    }

    pub async fn version_markdown(&self, user_id: &str, page_id: Uuid, id: Uuid) -> Result<String> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let kept = self.kept(&page.id, &id.to_string()).await?;
        self.markdown_of(user_id, kept.state).await
    }

    pub async fn rename_version(&self, user_id: &str, page_id: Uuid, id: Uuid, name: VersionName) -> Result<Version> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let version = self.version(&page.id, &id.to_string()).await?;
        if name.name.is_some() && version.name.is_none() {
            self.check_named(&page.id).await?;
        }
        sqlx::query!("UPDATE memo_version SET name = ? WHERE id = ?", name.name, version.id)
            .execute(&self.database)
            .await?;
        self.version(&page.id, &version.id).await
    }

    pub async fn delete_version(&self, user_id: &str, page_id: Uuid, id: Uuid) -> Result<()> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let version = self.version(&page.id, &id.to_string()).await?;
        sqlx::query!("DELETE FROM memo_version WHERE id = ?", version.id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Lets a page be what it was before. That is another change, which can be taken back as well.
    pub async fn restore_version(&self, user_id: &str, page_id: Uuid, id: Uuid, wanted: Restoration) -> Result<Written> {
        let (page, _) = self.open_page(user_id, &page_id.to_string(), Role::Editor).await?;
        let version = self.version(&page.id, &id.to_string()).await?;
        let kept = self.kept(&page.id, &version.id).await?;
        // The same request again.
        if let Some(known) = self.known_writing(user_id, wanted.id).await? {
            return Ok(known);
        }
        let is_whole = wanted.block_id.is_none();
        let current = self.stored(user_id, page_id).await?;
        self.keep_version(&page, current, Reason::Restore, None, Some(user_id)).await?;
        let written = self.write_version(user_id, page_id, wanted.id, kept.state, wanted.block_id).await?;
        if is_whole && version.title != page.title {
            let changes =
                serde_json::from_value(json!({ "title": version.title })).map_err(|error| AppError::InternalError(error.into()))?;
            self.change(user_id, Operation::Update { page_id, changes }).await?;
        }
        if let Some(values) = kept.values.filter(|_| is_whole) {
            self.restore_values(user_id, page_id, &values).await?;
        }
        let details = json!({ "versionId": version.id, "createdAt": version.created_at });
        let mut connection = self.database.acquire().await?;
        activity::note(&mut connection, user_id, &page.id, ActivityKind::VersionRestored, Some(details)).await?;
        Ok(written)
    }
}
