use std::{
    collections::{BTreeMap, HashMap},
    str::FromStr,
};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::Serialize;

use super::{
    Memo,
    page::{Page, select_pages},
    received::{AllReceived, Received},
    schedule::{self, Schedule},
    settings::Settings,
    source::{Source, Values, View, changed_sources, changed_views, values_of},
    space::Choice,
    tag::Tag,
};
use crate::error::{AppError, Result};

/// How far a client has read the changes. Clients keep it as it is and never look into it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncCursor {
    /// The last change that the client has.
    seq: u64,
    /// The same for the spaces of others, by their id.
    pub(super) spaces: BTreeMap<String, Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub seq: u64,
    /// What the user may see there had last changed with this number. When it does again, the client needs everything again.
    pub access: u64,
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
    /// What has changed on the pages that others share with the user. It comes when everything of the user is there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    received: Vec<Received>,
    /// Spaces of others where the user may not see anything anymore.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    left_space_ids: Vec<String>,
    next_cursor: String,
    has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct Deleted {
    entity: String,
    id: String,
}

impl SyncCursor {
    fn encode(&self) -> String {
        let spaces = self
            .spaces
            .iter()
            .map(|(id, place)| format!(";{id}={}.{}", place.seq, place.access));
        BASE64_URL_SAFE_NO_PAD.encode(format!("{}{}", self.seq, spaces.collect::<String>()))
    }

    fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(';');
        let seq = parts.next()?.parse().ok()?;
        let spaces = parts.map(|part| {
            let (id, place) = part.split_once('=')?;
            let (seq, access) = place.split_once('.')?;
            let place = Place {
                seq: seq.parse().ok()?,
                access: access.parse().ok()?,
            };
            Some((id.to_owned(), place))
        });
        Some(Self {
            seq,
            spaces: spaces.collect::<Option<_>>()?,
        })
    }
}

/// The client begins again when nobody can read its cursor.
impl FromStr for SyncCursor {
    type Err = AppError;

    fn from_str(cursor: &str) -> Result<Self> {
        let decoded = BASE64_URL_SAFE_NO_PAD.decode(cursor).ok();
        let cursor = decoded.and_then(|bytes| Self::decode(&String::from_utf8(bytes).ok()?));
        cursor.ok_or(AppError::MemoCursorExpired)
    }
}

impl Memo {
    /// Lists what has changed since a client last asked. Without a cursor it begins with the oldest, and ends up with everything.
    pub async fn changes(&self, user_id: &str, cursor: Option<SyncCursor>, limit: u32) -> Result<Changes> {
        let space = self.space(user_id).await?;
        let mut cursor = cursor.unwrap_or_default();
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
        let count = u32::try_from(changes.len()).unwrap_or(limit);
        let received = if has_more {
            AllReceived::default()
        } else {
            self.received(user_id, &mut cursor, limit.saturating_sub(count)).await?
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
            has_more: has_more || received.has_more,
            received: received.spaces,
            left_space_ids: received.left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_every_space() {
        let place = Place { seq: 9, access: 4 };
        let cursor = SyncCursor {
            seq: 12,
            spaces: BTreeMap::from([("a".to_owned(), place)]),
        };
        assert_eq!(cursor.encode().parse::<SyncCursor>().unwrap(), cursor);
        // What an earlier version has written.
        let old = BASE64_URL_SAFE_NO_PAD.encode("12");
        assert_eq!(
            old.parse::<SyncCursor>().unwrap(),
            SyncCursor {
                seq: 12,
                ..SyncCursor::default()
            }
        );
        for broken in ["", "x", "12;a", "12;a=1"] {
            assert!(BASE64_URL_SAFE_NO_PAD.encode(broken).parse::<SyncCursor>().is_err(), "{broken}");
        }
    }
}
