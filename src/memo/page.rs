use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::position::is_position;
use crate::{
    error::{AppError, Result},
    extract::{Patch, Reason},
    time::Timestamp,
};

const MAX_TITLE_CHARS: usize = 1000;
/// Families and flags are made of many characters that show as one.
const MAX_EMOJI_BYTES: usize = 64;
const MAX_ICON_NAME_BYTES: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum PageKind {
    /// Has text of its own, and may have pages below it as well.
    #[default]
    Page,
    /// Only holds pages and other folders.
    Folder,
}

/// Folders that the hub makes itself. They cannot be renamed, moved or deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum SystemName {
    Notes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Icon {
    Emoji {
        #[garde(length(bytes, min = 1, max = MAX_EMOJI_BYTES))]
        value: String,
    },
    /// One of those that clients bring along.
    Symbol {
        #[garde(length(bytes, min = 1, max = MAX_ICON_NAME_BYTES))]
        name: String,
        #[garde(skip)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<Color>,
    },
}

/// The names of colors. Clients decide what they look like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Gray,
    Brown,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Red,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub kind: PageKind,
    pub system_name: Option<SystemName>,
    pub parent_id: Option<String>,
    pub position: String,
    pub title: String,
    pub icon: Option<Json<Icon>>,
    pub is_pinned: bool,
    /// Keeps the title, the icon and the text as they are until somebody takes this back.
    pub is_read_only: bool,
    pub trashed_at: Option<Timestamp>,
    /// What was deleted together with this. Restoring that brings this back as well.
    pub trash_root_id: Option<String>,
    pub revision: u32,
    /// How often the text has changed. A client that has another number reads the text again when it needs it.
    pub document_revision: Option<u32>,
    /// The beginning of the text, for lists.
    pub snippet: Option<String>,
    /// The number of the last change. Clients that have a newer one ignore an answer that was late.
    pub seq: u64,
    pub created_at: Timestamp,
    /// When the title, the icon or the text last changed. Moving a page does not count.
    pub updated_at: Timestamp,
}

/// Looks for pages in one space. The number of the space is always the first argument, so that no query forgets it.
macro_rules! select_pages {
    ($condition:literal, $space_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            $crate::memo::page::Page,
            r#"SELECT page.id, page.kind AS "kind: crate::memo::page::PageKind",
                      page.system_name AS "system_name: crate::memo::page::SystemName", page.parent_id, page.position, page.title,
                      page.icon AS "icon: sqlx::types::Json<crate::memo::page::Icon>", page.is_pinned AS "is_pinned: bool", page.is_read_only AS "is_read_only: bool",
                      page.trashed_at, page.trash_root_id, page.revision,
                      memo_document.revision AS "document_revision?", memo_document.snippet AS "snippet?", memo_change.seq,
                      page.created_at, page.updated_at
               FROM memo_page AS page
               JOIN memo_change ON memo_change.space_id = page.space_id AND memo_change.entity = 'page' AND memo_change.entity_id = page.id
               LEFT JOIN memo_document ON memo_document.page_id = page.id
               WHERE page.space_id = ? AND "# + $condition,
            $space_id
            $(, $argument)*
        )
    };
}
pub(super) use select_pages;

/// Clients name what they create, so that they can go on with it before the answer is there, and send it again without making another.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewPage {
    #[serde(default = "Uuid::new_v4")]
    pub(super) id: Uuid,
    #[serde(default)]
    pub(super) kind: PageKind,
    /// Pages that name no place go to the default folder, and folders to the top.
    #[serde(default)]
    pub(super) parent_id: Patch<Uuid>,
    #[garde(inner(custom(is_place)))]
    pub(super) position: Option<String>,
    #[serde(default)]
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    pub(super) title: String,
    #[garde(dive)]
    pub(super) icon: Option<Icon>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PageChanges {
    #[garde(inner(length(chars, max = MAX_TITLE_CHARS)))]
    title: Option<String>,
    #[serde(default)]
    #[garde(dive)]
    icon: Patch<Icon>,
    is_pinned: Option<bool>,
    is_read_only: Option<bool>,
}

/// A rule for positions.
pub(super) fn is_place(position: &str, (): &()) -> garde::Result {
    if is_position(position) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl Page {
    /// Finds a page that the owner of a space may see. Those of others are missing as well.
    pub async fn find(connection: &mut MySqlConnection, space_id: &str, id: &str) -> Result<Self> {
        select_pages!("page.id = ?", space_id, id)
            .fetch_optional(connection)
            .await?
            .ok_or(AppError::MemoPageNotFound)
    }

    pub fn is_in_trash(&self) -> bool {
        self.trashed_at.is_some()
    }

    pub fn refuse_if_system(&self) -> Result<()> {
        if self.system_name.is_some() {
            Err(AppError::MemoSystemFolder)
        } else {
            Ok(())
        }
    }

    /// What a page looks like after some changes, or `None` when they change nothing.
    pub(super) fn changed(&self, changes: PageChanges) -> Result<Option<Self>> {
        let icon = changes.icon.or_keep(self.icon.clone().map(|Json(icon)| icon)).map(Json);
        let title = changes.title.unwrap_or_else(|| self.title.clone());
        let is_edited = title != self.title || icon != self.icon;
        let changed = Self {
            title,
            icon,
            is_pinned: changes.is_pinned.unwrap_or(self.is_pinned),
            is_read_only: changes.is_read_only.unwrap_or(self.is_read_only),
            updated_at: if is_edited { Timestamp::now() } else { self.updated_at },
            ..self.clone()
        };
        if is_edited {
            self.refuse_if_system()?;
            if self.is_read_only && changed.is_read_only {
                return Err(AppError::MemoPageReadOnly);
            }
        }
        let is_same = !is_edited && changed.is_pinned == self.is_pinned && changed.is_read_only == self.is_read_only;
        Ok((!is_same).then_some(changed))
    }
}
