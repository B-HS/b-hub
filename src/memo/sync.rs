use std::str::FromStr;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::Serialize;

use super::{
    Memo,
    page::{Page, select_pages},
    settings::Settings,
    space::Choice,
    tag::Tag,
};
use crate::error::{AppError, Result};

/// How far a client has read the changes. Clients keep it as it is and never look into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncCursor {
    /// The last change that the client has.
    seq: u64,
    /// The client knows of everything that was deleted up to here, or never had it.
    base: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    /// As they are now. A page that has changed twice is here once.
    pages: Vec<Page>,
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
        BASE64_URL_SAFE_NO_PAD.encode(format!("{}.{}", self.seq, self.base))
    }
}

/// A cursor that nobody can read is as good as one that is too old. The client begins again either way.
impl FromStr for SyncCursor {
    type Err = AppError;

    fn from_str(cursor: &str) -> Result<Self> {
        let decoded = BASE64_URL_SAFE_NO_PAD.decode(cursor).ok();
        let text = decoded.and_then(|bytes| String::from_utf8(bytes).ok());
        text.as_deref()
            .and_then(|text| text.split_once('.'))
            .and_then(|(seq, base)| {
                Some(Self {
                    seq: seq.parse().ok()?,
                    base: base.parse().ok()?,
                })
            })
            .ok_or(AppError::MemoCursorExpired)
    }
}

impl Memo {
    /// Lists what has changed since a client last asked. Without a cursor it begins with the oldest, and ends up with everything.
    pub async fn changes(&self, user_id: &str, cursor: Option<SyncCursor>, limit: u32) -> Result<Changes> {
        let space = self.space(user_id).await?;
        // Whatever is deleted from now on has a higher number.
        let mut cursor = cursor.unwrap_or(SyncCursor { seq: 0, base: space.seq });
        // Numbers from the future come from a database that was put back to an earlier state.
        if cursor.base < space.forgotten_seq || cursor.seq > space.seq {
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
        if !has_more {
            cursor.base = cursor.base.max(cursor.seq);
        }
        let has = |choice: Choice| changes.iter().any(|change| change.entity == choice.name());
        let tags = if has(Choice::Tags) { Some(self.tags(user_id).await?) } else { None };
        let settings = if has(Choice::Settings) {
            Some(self.settings(user_id).await?)
        } else {
            None
        };
        Ok(Changes {
            pages,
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
