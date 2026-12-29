//! Small things around pages: notes in a hurry, visits, and folders that become smart.

use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Memo,
    access::Role,
    document::{NewWrittenPage, is_tag},
    filter::{Condition, Filter, Rule, SetTest},
    mutation::split,
    notification::Notify,
    page::{NewPage, Page, PageKind, SystemName, select_pages},
    source::ValueChanges,
    space::Space,
    tree::Editor,
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::{Patch, Reason},
    like,
    time::Timestamp,
};

/// Clients show the name in their own language.
const FOLDER: &str = "빠른 메모";
const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_ADDRESS_BYTES: usize = 2048;
const MAX_TITLE_CHARS: usize = 300;
const MAX_FOUND: u32 = 20;

/// Something that was written down in a hurry, or a page of the web that somebody wants to keep.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewQuickNote {
    /// Names the request, so that sending it again adds nothing twice.
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// Markdown.
    #[serde(default)]
    #[garde(length(bytes, max = MAX_TEXT_BYTES))]
    text: String,
    #[garde(inner(length(bytes, min = 1, max = MAX_ADDRESS_BYTES), custom(is_website)))]
    url: Option<String>,
    /// What the page of the web is called.
    #[garde(inner(length(chars, max = MAX_TITLE_CHARS)))]
    title: Option<String>,
    /// Goes on with the last quick note, or not. Otherwise it is as in the settings.
    is_continued: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickNote {
    page: Page,
    is_new: bool,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct Visit {
    /// The place among the favorites. `null` takes the page away from them.
    #[serde(default, rename = "favoritePosition")]
    #[garde(inner(custom(super::page::is_place)))]
    favorite_position: Patch<String>,
    /// Notes that the user has opened the page now.
    #[serde(default, rename = "isVisited")]
    is_visited: bool,
    /// What of the page the user wants to hear of. `null` leaves it to the hub.
    #[serde(default)]
    notify: Patch<Notify>,
}

/// What becomes of a folder.
#[derive(Debug, Deserialize, Validate)]
#[serde(untagged)]
pub enum FolderConversion {
    /// It shows the pages with a tag from now on.
    Smart {
        #[garde(length(chars, min = 1, max = 100), custom(is_tag_name))]
        tag: String,
    },
    /// Its pages become the rows of a database.
    Database {
        #[garde(skip)]
        #[serde(rename = "kind")]
        _kind: DatabaseKind,
    },
}

#[derive(Debug, Deserialize)]
pub enum DatabaseKind {
    #[serde(rename = "database")]
    Database,
}

fn is_tag_name(name: &str, (): &()) -> garde::Result {
    if is_tag(name) { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

fn is_website(address: &str, (): &()) -> garde::Result {
    let url = url::Url::parse(address).ok();
    if url.is_some_and(|url| matches!(url.scheme(), "http" | "https")) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

impl NewQuickNote {
    fn markdown(&self) -> String {
        let link = self.url.as_deref().map(|url| {
            let title = self.title.as_deref().map_or("", str::trim);
            let title = if title.is_empty() { url } else { title };
            format!("[{}](<{url}>)", title.replace(['[', ']', '\\', '\n'], " "))
        });
        let parts = [link.as_deref(), Some(self.text.trim())];
        let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join("\n\n")
    }
}

impl Memo {
    /// Writes something down in the folder for quick notes.
    pub async fn write_quick_note(&self, user_id: &str, note: NewQuickNote) -> Result<QuickNote> {
        let markdown = note.markdown();
        if markdown.is_empty() {
            return Err(AppError::invalid_field("text", Reason::Required));
        }
        let is_continued = match note.is_continued {
            Some(is_continued) => is_continued,
            None => self.settings(user_id).await?.continues_quick_note,
        };
        let last = if is_continued {
            self.quick_notes(user_id, None).await?.into_iter().find(|page| !page.is_read_only)
        } else {
            None
        };
        if let Some(page) = last {
            let page_id = Uuid::parse_str(&page.id).unwrap_or_default();
            self.append(user_id, page_id, note.id, &markdown).await?;
            return Ok(QuickNote {
                page: self.found(user_id, &page.id).await?,
                is_new: false,
            });
        }
        let folder_id = retry_locked(|| self.try_find_quick_notes(user_id)).await??;
        let page = NewPage {
            id: note.id,
            kind: PageKind::Page,
            parent_id: Patch::Set(Uuid::parse_str(&folder_id).unwrap_or_default()),
            position: None,
            title: note.title.unwrap_or_default(),
            icon: None,
            cover: None,
            style: None,
            filter: None,
            source_id: None,
            values: ValueChanges::new(),
            is_template: false,
            is_copy: false,
        };
        let page = self.create(user_id, NewWrittenPage::new(page, markdown)).await?;
        Ok(QuickNote { page, is_new: true })
    }

    /// Finds the quick notes that name an address, the latest first.
    pub async fn quick_notes_about(&self, user_id: &str, address: &str) -> Result<Vec<Page>> {
        self.quick_notes(user_id, Some(address)).await
    }

    async fn quick_notes(&self, user_id: &str, address: Option<&str>) -> Result<Vec<Page>> {
        let space = self.space(user_id).await?;
        let pattern = address.map(like::containing);
        let pages = select_pages!(
            "page.kind = 'page' AND page.trashed_at IS NULL
             AND page.parent_id = (SELECT folder.id FROM memo_page AS folder WHERE folder.space_id = page.space_id AND folder.system_name = 'quick_notes')
             AND (? IS NULL OR EXISTS (SELECT 1 FROM memo_search WHERE memo_search.page_id = page.id AND memo_search.body LIKE ?))
             ORDER BY page.updated_at DESC, page.id DESC LIMIT ?",
            space.id,
            pattern,
            pattern,
            MAX_FOUND
        );
        Ok(pages.fetch_all(&self.database).await?)
    }

    async fn try_find_quick_notes(&self, user_id: &str) -> sqlx::Result<Result<String>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        let id = match split(editor.system_folder(SystemName::QuickNotes, FOLDER).await)? {
            Ok(id) => id,
            Err(refusal) => return Ok(Err(refusal)),
        };
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        Ok(Ok(id))
    }

    /// Finds a page of the user, and not one that others have let them see.
    pub(super) async fn found(&self, user_id: &str, id: &str) -> Result<Page> {
        let space = self.space(user_id).await?;
        Page::find(&mut *self.database.acquire().await?, &space.id, id).await
    }

    /// Notes what a page is for this user alone. Nobody else sees it, and the page itself stays as it is.
    pub async fn note_visit(&self, user_id: &str, page_id: Uuid, visit: Visit) -> Result<Page> {
        let mut page = match visit.favorite_position {
            Patch::Keep => self.open_page(user_id, &page_id.to_string(), Role::Viewer).await?.0,
            Patch::Clear => self.change(user_id, super::Operation::Favorite { page_id, position: None }).await?,
            Patch::Set(position) => {
                let position = Some(position);
                self.change(user_id, super::Operation::Favorite { page_id, position }).await?
            }
        };
        if visit.is_visited {
            sqlx::query!(
                "INSERT INTO memo_page_state (user_id, page_id, visited_at) VALUES (?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE visited_at = new.visited_at",
                user_id,
                page.id,
                Timestamp::now()
            )
            .execute(&self.database)
            .await?;
        }
        let notify = match visit.notify {
            Patch::Keep => return Ok(page),
            Patch::Clear => None,
            Patch::Set(notify) => Some(notify),
        };
        sqlx::query!(
            "INSERT INTO memo_page_state (user_id, page_id, notify) VALUES (?, ?, ?) AS new ON DUPLICATE KEY UPDATE notify = new.notify",
            user_id,
            page.id,
            notify
        )
        .execute(&self.database)
        .await?;
        page.notify = notify;
        Ok(page)
    }

    /// Turns a folder into something else.
    pub async fn convert_folder(&self, user_id: &str, id: Uuid, conversion: FolderConversion) -> Result<Page> {
        match conversion {
            FolderConversion::Smart { tag } => self.make_smart_folder(user_id, id, tag).await,
            FolderConversion::Database { .. } => {
                self.space(user_id).await?;
                retry_locked(|| self.try_make_folder(user_id, id, None)).await?
            }
        }
    }

    /// Turns a folder into a smart one. The pages in it get the tag, and go to the default folder.
    async fn make_smart_folder(&self, user_id: &str, id: Uuid, tag: String) -> Result<Page> {
        let filter = Filter {
            conditions: vec![Rule::Condition(Condition::Tag(SetTest::AnyOf(vec![tag.clone()])))],
            ..Filter::default()
        };
        let space = self.space(user_id).await?;
        let pages = select_pages!(
            "page.parent_id = ? AND page.kind = 'page' AND page.trashed_at IS NULL",
            space.id,
            id.to_string()
        );
        let pages = pages.fetch_all(&self.database).await?;
        let folder = retry_locked(|| self.try_make_folder(user_id, id, Some(&filter))).await??;
        for page in pages {
            let is_tagged = page.tags.iter().any(|known| known.to_lowercase() == tag.to_lowercase());
            if !is_tagged {
                let page_id = Uuid::parse_str(&page.id).unwrap_or_default();
                self.append(user_id, page_id, Uuid::new_v4(), &format!("#{tag}")).await?;
            }
        }
        Ok(folder)
    }

    /// Makes a smart folder with these conditions, or a database without any.
    async fn try_make_folder(&self, user_id: &str, id: Uuid, filter: Option<&Filter>) -> sqlx::Result<Result<Page>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        let made = match filter {
            Some(filter) => editor.make_smart(id, filter).await,
            None => editor.make_database(id).await,
        };
        let folder = match split(made)? {
            Ok(folder) => folder,
            Err(refusal) => return Ok(Err(refusal)),
        };
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(Ok(folder))
    }
}
