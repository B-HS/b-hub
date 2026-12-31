use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use image::ImageFormat;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    document::{Encryption, TextDigest},
    filter::Filter,
    notification::Notify,
    origin::Origin,
    position::is_position,
    search::Sort,
    source::{ValueChanges, Verification},
};
use crate::{
    error::{AppError, Result},
    extract::{Patch, Reason},
    picture,
    time::Timestamp,
};

pub(super) const MAX_TITLE_CHARS: usize = 1000;
/// Families and flags are made of many characters that show as one.
const MAX_EMOJI_BYTES: usize = 64;
const MAX_ICON_NAME_BYTES: usize = 50;
/// Pictures of icons come along with every page of a list, so they have to be small.
const MAX_ICON_BYTES: usize = 8 * 1024;
const MAX_ICON_SIDE: u32 = 128;
const MAX_ADDRESS_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum PageKind {
    /// Has text of its own, and may have pages below it as well.
    #[default]
    Page,
    /// Only holds pages and other folders.
    Folder,
    /// Shows the pages that fit its conditions, wherever they are.
    SmartFolder,
    /// Holds sources, whose rows are the pages below it.
    Database,
}

/// Folders that the hub makes itself. They cannot be renamed, moved or deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum SystemName {
    Notes,
    /// What was written in a hurry, from anywhere. It is made when it is first needed.
    QuickNotes,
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
    /// One of the user's own. It is in the icon itself, so everybody who sees the page sees it too, and no list has to fetch any.
    Picture {
        /// As an address that has the content in it.
        #[garde(custom(is_small_picture))]
        data: String,
    },
}

fn is_small_picture(data: &str, (): &()) -> garde::Result {
    let (mime_type, content) = data
        .strip_prefix("data:")
        .and_then(|rest| rest.split_once(";base64,"))
        .ok_or(Reason::InvalidFormat)?;
    if content.len() > MAX_ICON_BYTES.div_ceil(3) * 4 {
        return Err(Reason::TooLong.into());
    }
    let content = BASE64_STANDARD.decode(content).map_err(|_| Reason::InvalidFormat)?;
    let format = image::guess_format(&content).map_err(|_| Reason::InvalidFormat)?;
    let is_allowed = matches!(format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP);
    if !is_allowed || format.to_mime_type() != mime_type {
        return Err(Reason::InvalidFormat.into());
    }
    let (width, height) = picture::size(&content).ok_or(Reason::InvalidFormat)?;
    if width.max(height) > MAX_ICON_SIDE {
        return Err(Reason::OutOfRange.into());
    }
    Ok(())
}

/// What a page has at its top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum Cover {
    Color {
        color: Color,
    },
    File {
        file_id: Uuid,
        /// Which part of a high picture is shown, from its top at 0 to its bottom at 1.
        #[garde(range(min = 0.0, max = 1.0))]
        #[serde(default)]
        offset: f64,
    },
    Url {
        #[garde(length(bytes, min = 1, max = MAX_ADDRESS_BYTES), prefix("https://"))]
        url: String,
        #[garde(range(min = 0.0, max = 1.0))]
        #[serde(default)]
        offset: f64,
    },
}

/// How a page looks, and how the pages in it are sorted. Whatever is missing is as in the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<Font>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_small: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_wide: Option<bool>,
    /// What the background looks like, as for writing by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<Sort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups_by_date: Option<bool>,
    /// Whether the pages in it show as pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_gallery: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Font {
    Default,
    Serif,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Paper {
    None,
    Lines,
    WideLines,
    Grid,
    WideGrid,
}

/// The names of colors. Clients decide what they look like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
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
    /// The source whose row it is.
    pub source_id: Option<String>,
    /// Counts the rows of the source, also those that are gone.
    pub item_number: Option<u32>,
    pub position: String,
    pub title: String,
    pub icon: Option<Json<Icon>>,
    pub cover: Option<Json<Cover>>,
    pub style: Option<Json<Style>>,
    /// What a smart folder shows.
    pub filter: Option<Json<Filter>>,
    /// The names of the tags in the text.
    pub tags: Json<Vec<String>>,
    /// The place among the favorites of the user, if it is one of them.
    pub favorite_position: Option<String>,
    /// When the user has last opened it.
    pub visited_at: Option<Timestamp>,
    /// What of it the user wants to hear of, if they have chosen something.
    pub notify: Option<Notify>,
    pub is_pinned: bool,
    /// Pages are made of it. In a source it is no row itself, though it has the properties of one.
    pub is_template: bool,
    /// Whether others can open it without an account. What is below a published page has this only when it has an address of its own.
    pub is_published: bool,
    /// Whether others were invited to this very page, and not only to something above it.
    pub is_shared: bool,
    /// Keeps the title, the icon and the text as they are until somebody takes this back.
    pub is_read_only: bool,
    /// Who looks after it. That may be somebody else than the user whose space it is in.
    pub owner_id: Option<String>,
    /// Who has said that what it says is right, when, and until when.
    pub verification: Option<Json<Verification>>,
    /// With what the text is encrypted, if the page is locked. Only the devices of the user can read it then.
    pub encryption: Option<Json<Encryption>>,
    /// Pages in the archive are only missing in lists and in the search.
    pub archived_at: Option<Timestamp>,
    /// Where it was written and in what weather. It is missing for everybody but the user whose space it is in.
    pub origin: Option<Json<Origin>>,
    pub trashed_at: Option<Timestamp>,
    /// From then on the trash does not show it anymore. Only the user deletes it for good.
    pub expires_at: Option<Timestamp>,
    /// What was deleted together with this. Restoring that brings this back as well.
    pub trash_root_id: Option<String>,
    pub revision: u32,
    /// How often the text has changed. A client that has another number reads the text again when it needs it.
    pub document_revision: Option<u32>,
    /// The beginning of the text, for lists.
    pub snippet: Option<String>,
    /// How many tasks and files the text has, if it has any, and its first picture.
    pub digest: Option<Json<TextDigest>>,
    /// Who has made it, and who has last changed it. They are missing when the account is gone.
    pub created_by: Option<String>,
    pub updated_by: Option<String>,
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
            r#"SELECT page.id AS "id!", page.kind AS "kind!: crate::memo::page::PageKind",
                      page.system_name AS "system_name: crate::memo::page::SystemName", page.parent_id, page.source_id,
                      page.item_number, page.position AS "position!", page.title AS "title!",
                      page.icon AS "icon: sqlx::types::Json<crate::memo::page::Icon>",
                      page.cover AS "cover: sqlx::types::Json<crate::memo::page::Cover>",
                      page.style AS "style: sqlx::types::Json<crate::memo::page::Style>",
                      page.filter AS "filter: sqlx::types::Json<crate::memo::filter::Filter>",
                      (SELECT COALESCE(JSON_ARRAYAGG(memo_tag.name), JSON_ARRAY()) FROM memo_page_tag
                       JOIN memo_tag ON memo_tag.id = memo_page_tag.tag_id WHERE memo_page_tag.page_id = page.id)
                          AS "tags!: sqlx::types::Json<Vec<String>>",
                      memo_page_state.favorite_position AS "favorite_position?",
                      memo_page_state.visited_at AS "visited_at?", memo_page_state.notify AS "notify: crate::memo::notification::Notify", page.is_pinned AS "is_pinned!: bool",
                      page.is_template AS "is_template!: bool",
                      EXISTS (SELECT 1 FROM memo_publication WHERE memo_publication.page_id = page.id) AS "is_published!: bool",
                      EXISTS (SELECT 1 FROM memo_grant WHERE memo_grant.page_id = page.id AND memo_grant.role <> 'none') AS "is_shared!: bool",
                      page.is_read_only AS "is_read_only!: bool", page.owner_id,
                      page.verification AS "verification: sqlx::types::Json<crate::memo::source::Verification>",
                      page.encryption AS "encryption: sqlx::types::Json<crate::memo::document::Encryption>",
                      page.archived_at, page.origin AS "origin: sqlx::types::Json<crate::memo::origin::Origin>", page.trashed_at, page.trashed_at + INTERVAL 30 DAY AS "expires_at: crate::time::Timestamp", page.trash_root_id, page.revision AS "revision!",
                      memo_document.revision AS "document_revision?", memo_document.snippet AS "snippet?",
                      memo_document.digest AS "digest: sqlx::types::Json<crate::memo::document::TextDigest>", memo_change.seq AS "seq!", page.created_by, page.updated_by,
                      page.created_at AS "created_at!", page.updated_at AS "updated_at!"
               FROM memo_page AS page
               JOIN memo_change ON memo_change.space_id = page.space_id AND memo_change.entity = 'page' AND memo_change.entity_id = page.id
               JOIN memo_space ON memo_space.id = page.space_id
               LEFT JOIN memo_page_state ON memo_page_state.page_id = page.id AND memo_page_state.user_id = memo_space.user_id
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
    #[garde(dive)]
    pub(super) cover: Option<Cover>,
    pub(super) style: Option<Style>,
    /// What a smart folder shows. Others have none.
    #[garde(dive)]
    pub(super) filter: Option<Filter>,
    /// Makes the page a row of a source. A page below a database without this goes to the first one.
    pub(super) source_id: Option<Uuid>,
    /// What the row has in the properties. Those that are missing get their default.
    #[garde(length(max = 200))]
    #[serde(default)]
    pub(super) values: ValueChanges,
    /// Makes it a template, which is one of the source if it names one.
    #[serde(default)]
    pub(super) is_template: bool,
    #[garde(dive)]
    pub(super) origin: Option<Origin>,
    /// Whether it gets its values and sources from another page, and not from here.
    #[serde(skip)]
    pub(super) is_copy: bool,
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
    #[serde(default)]
    #[garde(dive)]
    cover: Patch<Cover>,
    #[serde(default)]
    style: Patch<Style>,
    #[garde(dive)]
    filter: Option<Filter>,
    is_pinned: Option<bool>,
    is_read_only: Option<bool>,
    /// Lets a page be a template from now on, or a page again. Those of a source stay what they are.
    is_template: Option<bool>,
    #[serde(default)]
    owner_id: Patch<String>,
    /// Only says until when. The hub knows the rest.
    #[serde(default)]
    verification: Patch<Verification>,
    #[serde(default)]
    #[garde(dive)]
    pub(super) origin: Patch<Origin>,
}

impl NewPage {
    pub(super) fn id(&self) -> Uuid {
        self.id
    }

    pub(super) fn plain(id: Uuid, title: String) -> Self {
        Self {
            id,
            kind: PageKind::Page,
            parent_id: Patch::Keep,
            position: None,
            title,
            icon: None,
            cover: None,
            style: None,
            filter: None,
            source_id: None,
            values: ValueChanges::new(),
            is_template: false,
            origin: None,
            is_copy: false,
        }
    }

    /// A row that has only what somebody has written for it.
    pub(super) fn row(id: Uuid, source_id: Uuid, title: String, values: ValueChanges) -> Self {
        Self {
            source_id: Some(source_id),
            values,
            ..Self::plain(id, title)
        }
    }

    /// A database that gets its sources from elsewhere.
    pub(super) fn database(id: Uuid, parent_id: Uuid, title: String) -> Self {
        Self {
            kind: PageKind::Database,
            parent_id: Patch::Set(parent_id),
            is_copy: true,
            ..Self::plain(id, title)
        }
    }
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

    /// How the pages in it are sorted, if it has an order of its own.
    pub fn sorts(&self) -> Vec<Sort> {
        self.style.and_then(|Json(style)| style.sort).into_iter().collect()
    }

    pub fn refuse_if_locked(&self) -> Result<()> {
        if self.encryption.is_some() {
            Err(AppError::MemoPageLocked)
        } else {
            Ok(())
        }
    }

    pub fn refuse_if_system(&self) -> Result<()> {
        if self.system_name.is_some() {
            Err(AppError::MemoSystemFolder)
        } else {
            Ok(())
        }
    }

    /// Others would lose a page that they were given. Rows count something that templates do not have.
    fn refuse_to_change_template(&self) -> Result<()> {
        let is_seen = self.is_shared || self.is_published || self.encryption.is_some();
        if self.kind != PageKind::Page || self.source_id.is_some() || is_seen {
            Err(AppError::MemoNoTemplate)
        } else {
            Ok(())
        }
    }

    /// What a page looks like after some changes, or `None` when they change nothing.
    pub(super) fn changed(&self, changes: PageChanges, user_id: &str) -> Result<Option<Self>> {
        let icon = changes.icon.or_keep(self.icon.clone().map(|Json(icon)| icon)).map(Json);
        let title = changes.title.unwrap_or_else(|| self.title.clone());
        let cover = changes.cover.or_keep(self.cover.clone().map(|Json(cover)| cover)).map(Json);
        let style = changes.style.or_keep(self.style.map(|Json(style)| style)).map(Json);
        let filter = changes.filter.map(Json).or_else(|| self.filter.clone());
        if self.kind != PageKind::SmartFolder && filter.is_some() {
            return Err(AppError::MemoNoSmartFolder);
        }
        let verification = match changes.verification {
            Patch::Keep => self.verification.clone(),
            Patch::Clear => None,
            // Nobody can say it for somebody else.
            Patch::Set(verification) => Some(Json(Verification {
                by: Some(user_id.to_owned()),
                at: Some(Timestamp::now()),
                ..verification
            })),
        };
        if self.encryption.is_some() && changes.origin.value().is_some() {
            return Err(AppError::MemoPageLocked);
        }
        let origin = changes.origin.or_keep(self.origin.clone().map(|Json(origin)| origin));
        let is_edited = title != self.title || icon != self.icon || cover != self.cover || filter != self.filter;
        let changed = Self {
            title,
            icon,
            cover,
            style,
            filter,
            is_pinned: changes.is_pinned.unwrap_or(self.is_pinned),
            is_read_only: changes.is_read_only.unwrap_or(self.is_read_only),
            is_template: changes.is_template.unwrap_or(self.is_template),
            owner_id: changes.owner_id.or_keep(self.owner_id.clone()),
            verification,
            origin: origin.filter(|origin| !origin.is_empty()).map(Json),
            updated_at: if is_edited { Timestamp::now() } else { self.updated_at },
            ..self.clone()
        };
        if is_edited {
            self.refuse_if_system()?;
            if self.is_read_only && changed.is_read_only {
                return Err(AppError::MemoPageReadOnly);
            }
        }
        if changed.is_template != self.is_template {
            self.refuse_to_change_template()?;
        }
        let looks_same = !is_edited && changed.style == self.style && changed.is_pinned == self.is_pinned;
        let is_same = looks_same
            && changed.is_read_only == self.is_read_only
            && changed.is_template == self.is_template
            && changed.owner_id == self.owner_id
            && changed.verification == self.verification
            && changed.origin == self.origin;
        Ok((!is_same).then_some(changed))
    }
}
