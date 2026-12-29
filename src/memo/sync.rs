use std::{collections::HashMap, str::FromStr};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::Serialize;

use super::{
    Memo,
    page::{Page, select_pages},
    schedule::{self, Schedule},
    settings::Settings,
    source::{Source, Values, View, changed_sources, changed_views, values_of},
    space::Choice,
    tag::Tag,
};
use crate::error::{AppError, Result};

/// How far a client has read the changes. Clients keep it as it is and never look into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncCursor {
    /// The last change that the client has.
    seq: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    /// As they are now. A page that has changed twice is here once.
    pages: Vec<Page>,
    /// What the rows among them have in their properties, by the name of the page.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    values: HashMap<String, Values>,
    /// Sources that have changed, each with all of its properties.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sources: Vec<Source>,
    /// Views that have changed, each with what the user has chosen for themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    views: Vec<View>,
    /// Reminders that have changed, and templates that make rows from time to time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    schedules: Vec<Schedule>,
    /// What is gone for good. Pages in the trash are among the others.
    deleted: Vec<Deleted>,
    /// All of them, if the name or the color of one has changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<Tag>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Settings>,
    next_cursor: String,
    has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct Deleted {
    entity: String,
    id: String,
}

impl SyncCursor {
    fn encode(self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(self.seq.to_string())
    }
}

/// The client begins again when nobody can read its cursor.
impl FromStr for SyncCursor {
    type Err = AppError;

    fn from_str(cursor: &str) -> Result<Self> {
        let decoded = BASE64_URL_SAFE_NO_PAD.decode(cursor).ok();
        let seq = decoded.and_then(|bytes| String::from_utf8(bytes).ok()?.parse().ok());
        seq.map(|seq| Self { seq }).ok_or(AppError::MemoCursorExpired)
    }
}

impl Memo {
    /// Lists what has changed since a client last asked. Without a cursor it begins with the oldest, and ends up with everything.
    pub async fn changes(&self, user_id: &str, cursor: Option<SyncCursor>, limit: u32) -> Result<Changes> {
        let space = self.space(user_id).await?;
        let mut cursor = cursor.unwrap_or(SyncCursor { seq: 0 });
        // Numbers from the future come from a database that was put back to an earlier state.
        if cursor.seq > space.seq {
            return Err(AppError::MemoCursorExpired);
        }
        let mut changes = sqlx::query!(
            r#"SELECT entity, entity_id, seq, is_deleted AS "is_deleted: bool" FROM memo_change WHERE space_id = ? AND seq > ? ORDER BY seq LIMIT ?"#,
            space.id,
            cursor.seq,
            limit + 1
        )
        .fetch_all(&self.database)
        .await?;
        let has_more = changes.len() > limit as usize;
        changes.truncate(limit as usize);
        let first = cursor.seq;
        if let Some(last) = changes.last() {
            cursor.seq = last.seq;
        }
        // Those that have changed again in the meantime have a higher number now, and are among the next changes.
        let pages = select_pages!(
            "memo_change.seq > ? AND memo_change.seq <= ? ORDER BY memo_change.seq",
            space.id,
            first,
            cursor.seq
        )
        .fetch_all(&self.database)
        .await?;
        let mut connection = self.database.acquire().await?;
        let rows: Vec<_> = pages.iter().filter(|page| page.source_id.is_some()).map(|page| &*page.id).collect();
        let values = values_of(&mut connection, &rows).await?;
        let is_among = |entity: &str| changes.iter().any(|change| change.entity == entity && !change.is_deleted);
        let sources = if is_among("source") {
            changed_sources(&mut connection, &space.id, first, cursor.seq).await?
        } else {
            Vec::new()
        };
        let views = if is_among("view") {
            changed_views(&mut connection, user_id, &space.id, first, cursor.seq).await?
        } else {
            Vec::new()
        };
        let schedules = if is_among("schedule") {
            schedule::changed(&mut connection, &space.id, first, cursor.seq).await?
        } else {
            Vec::new()
        };
        drop(connection);
        let has = |choice: Choice| changes.iter().any(|change| change.entity == choice.name());
        let tags = if has(Choice::Tags) { Some(self.tags(user_id).await?) } else { None };
        let settings = if has(Choice::Settings) {
            Some(self.settings(user_id).await?)
        } else {
            None
        };
        Ok(Changes {
            pages,
            values,
            sources,
            views,
            schedules,
            tags,
            settings,
            deleted: changes
                .into_iter()
                .filter(|change| change.is_deleted)
                .map(|change| Deleted {
                    entity: change.entity,
                    id: change.entity_id,
                })
                .collect(),
            next_cursor: cursor.encode(),
            has_more,
        })
    }
}
