use std::collections::HashMap;

use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    access::{Opened, Person, Role, Share, roles, show_to},
    page::{Icon, Page, PageKind, select_pages},
    publication::Publication,
    settings::Settings,
    source::Values,
    space::Space,
    tag::Tag,
};
use crate::{error::Result, time::Timestamp};

/// How many of the pages that were edited last a client gets first.
const RECENT_PAGES: u32 = 200;
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
/// How long the trash shows something. Clients are told when that ends.
const TRASH_SHOWN: TimeDelta = TimeDelta::days(30);

/// What a client shows before it has read all changes.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    space_id: String,
    /// The number of the last change.
    seq: u64,
    /// Folders, smart ones and databases.
    folders: Vec<Page>,
    recent_pages: Vec<Page>,
    counts: Counts,
    tags: Vec<Tag>,
    settings: Settings,
}

#[derive(Debug, Serialize)]
struct Counts {
    /// Without folders, rows and what is in the trash.
    pages: i64,
    trash: i64,
    /// What the trash does not show anymore. Its files take space until the user empties the trash.
    expired: i64,
}

/// Which pages a list is about. Those below a page are asked for with `parentId` instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// All pages that are not in the trash, those edited last first. Rows of databases are not among them.
    #[default]
    All,
    /// Those that the user has chosen, in the order that they have given them.
    Favorite,
    /// Those that the user has opened, the last one first.
    Recent,
    /// What was put away, without what went there together with it.
    Archived,
    /// Pages that others are made of, those edited last first. Those of databases are with their source.
    Templates,
    /// What others were invited to, and what the user was invited to by others.
    Shared,
    /// What was put into the trash, without what went there together with it.
    Trash,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PageQuery {
    /// Lists what is directly below a page, in its order.
    parent_id: Option<Uuid>,
    #[serde(default)]
    view: View,
    cursor: Option<Cursor>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageList {
    items: Vec<Page>,
    next_cursor: Option<Cursor>,
    /// Whose pages they are and what the user may do with them, for those of others.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    shares: HashMap<String, Share>,
}

/// The last page of a list that a client has. What the list is sorted by comes first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cursor {
    key: String,
    id: Uuid,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageDetail {
    #[serde(flatten)]
    page: Page,
    /// The pages above it, beginning at the top.
    path: Vec<Ancestor>,
    /// How many pages are directly below it.
    child_count: i64,
    publication: Option<Publication>,
    /// Those whom the page names: who has made it, last changed it, looks after it, or has said that it is right.
    people: Vec<Person>,
    /// What it has in the properties of its source, if it is a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Values>,
    /// Whose page it is and what the user may do with it, if it is not their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    share: Option<Share>,
}

#[derive(Debug, Serialize)]
pub struct Ancestor {
    id: String,
    kind: PageKind,
    title: String,
    icon: Option<Json<Icon>>,
}

impl From<Cursor> for String {
    fn from(cursor: Cursor) -> Self {
        format!("{}_{}", cursor.key, cursor.id)
    }
}

impl TryFrom<String> for Cursor {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let (key, id) = text.split_once('_').ok_or("cursors have two parts")?;
        Ok(Self {
            key: key.to_owned(),
            id: id.parse().map_err(|_| "cursors end with a page")?,
        })
    }
}

impl Cursor {
    pub fn at(time: Timestamp, id: &str) -> Option<Self> {
        Some(Self {
            key: time.millis().to_string(),
            id: id.parse().ok()?,
        })
    }

    pub fn id(&self) -> String {
        self.id.to_string()
    }

    /// The place of something in a list that is sorted by a time.
    pub fn time(&self) -> Option<Timestamp> {
        Timestamp::from_millis(self.key.parse().ok()?)
    }
}

impl PageList {
    /// Takes one page more than was asked for, which tells whether the list goes on.
    fn new(mut items: Vec<Page>, limit: u32, key: impl Fn(&Page) -> String) -> Self {
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        let next_cursor = items.last().filter(|_| has_more).and_then(|last| {
            Some(Cursor {
                key: key(last),
                id: last.id.parse().ok()?,
            })
        });
        Self {
            items,
            next_cursor,
            shares: HashMap::new(),
        }
    }
}

impl Memo {
    /// What a client shows first. It gets everything else, and what changes later, from [`Self::changes`].
    pub async fn overview(&self, user_id: &str) -> Result<Overview> {
        let space = self.space(user_id).await?;
        let folders = select_pages!(
            "page.kind IN ('folder', 'smart_folder', 'database') AND page.trashed_at IS NULL AND page.archived_at IS NULL ORDER BY page.position, page.id",
            space.id
        );
        let recent_pages = select_pages!(
            "page.kind = 'page' AND page.source_id IS NULL AND page.is_template = FALSE AND page.trashed_at IS NULL AND page.archived_at IS NULL
             ORDER BY page.updated_at DESC, page.id DESC LIMIT ?",
            space.id,
            RECENT_PAGES
        );
        let expired = Timestamp::now() - TRASH_SHOWN;
        let counts = sqlx::query_as!(
            Counts,
            r#"SELECT COUNT(IF(trashed_at IS NULL AND archived_at IS NULL AND kind = 'page' AND source_id IS NULL AND NOT is_template, 1, NULL)) AS "pages!",
                      COUNT(IF(trash_root_id = id AND trashed_at > ?, 1, NULL)) AS "trash!", COUNT(IF(trash_root_id = id AND trashed_at <= ?, 1, NULL)) AS "expired!"
               FROM memo_page WHERE space_id = ?"#,
            expired,
            expired,
            space.id
        );
        let (folders, recent_pages, counts) = tokio::try_join!(
            folders.fetch_all(&self.database),
            recent_pages.fetch_all(&self.database),
            counts.fetch_one(&self.database)
        )?;
        Ok(Overview {
            space_id: space.id,
            seq: space.seq,
            folders,
            recent_pages,
            counts,
            tags: self.tags(user_id).await?,
            settings: self.settings(user_id).await?,
        })
    }

    pub async fn list(&self, user_id: &str, query: PageQuery) -> Result<PageList> {
        let space = self.space(user_id).await?;
        let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
        if let Some(parent_id) = query.parent_id {
            return self.children(user_id, parent_id, query.cursor, limit).await;
        }
        if query.view == View::Shared {
            return self.shared_pages(user_id, &space).await;
        }
        if query.view == View::Favorite {
            let (position, id) = query
                .cursor
                .map_or((None, None), |cursor| (Some(cursor.key), Some(cursor.id.to_string())));
            let pages = select_pages!(
                "memo_page_state.favorite_position IS NOT NULL AND page.trashed_at IS NULL
                 AND (? IS NULL OR (memo_page_state.favorite_position, page.id) > (?, ?))
                 ORDER BY memo_page_state.favorite_position, page.id LIMIT ?",
                space.id,
                position,
                position,
                id,
                limit + 1
            );
            let pages = pages.fetch_all(&self.database).await?;
            return Ok(PageList::new(pages, limit, |page| {
                page.favorite_position.clone().unwrap_or_default()
            }));
        }
        let (time, id) = query
            .cursor
            .map_or((None, None), |cursor| (cursor.time(), Some(cursor.id.to_string())));
        let (pages, key): (_, fn(&Page) -> Timestamp) = match query.view {
            View::All | View::Templates => (
                select_pages!(
                    "page.kind = 'page' AND page.source_id IS NULL AND page.is_template = ? AND page.trashed_at IS NULL AND page.archived_at IS NULL
                     AND (? IS NULL OR (page.updated_at, page.id) < (?, ?))
                     ORDER BY page.updated_at DESC, page.id DESC LIMIT ?",
                    space.id,
                    query.view == View::Templates,
                    time,
                    time,
                    id,
                    limit + 1
                )
                .fetch_all(&self.database)
                .await?,
                |page| page.updated_at,
            ),
            View::Favorite | View::Shared | View::Recent => (
                select_pages!(
                    "memo_page_state.visited_at IS NOT NULL AND page.is_template = FALSE AND page.trashed_at IS NULL
                     AND (? IS NULL OR (memo_page_state.visited_at, page.id) < (?, ?))
                     ORDER BY memo_page_state.visited_at DESC, page.id DESC LIMIT ?",
                    space.id,
                    time,
                    time,
                    id,
                    limit + 1
                )
                .fetch_all(&self.database)
                .await?,
                |page| page.visited_at.unwrap_or(page.updated_at),
            ),
            View::Archived => (
                select_pages!(
                    "page.archived_at IS NOT NULL AND page.trashed_at IS NULL AND NOT EXISTS (
                         SELECT 1 FROM memo_page AS above WHERE above.id = page.parent_id AND above.archived_at = page.archived_at
                     ) AND (? IS NULL OR (page.archived_at, page.id) < (?, ?))
                     ORDER BY page.archived_at DESC, page.id DESC LIMIT ?",
                    space.id,
                    time,
                    time,
                    id,
                    limit + 1
                )
                .fetch_all(&self.database)
                .await?,
                |page| page.archived_at.unwrap_or(page.updated_at),
            ),
            View::Trash => (
                select_pages!(
                    "page.trash_root_id = page.id AND page.trashed_at > ? AND (? IS NULL OR (page.trashed_at, page.id) < (?, ?))
                     ORDER BY page.trashed_at DESC, page.id DESC LIMIT ?",
                    space.id,
                    Timestamp::now() - TRASH_SHOWN,
                    time,
                    time,
                    id,
                    limit + 1
                )
                .fetch_all(&self.database)
                .await?,
                |page| page.trashed_at.unwrap_or(page.updated_at),
            ),
        };
        Ok(PageList::new(pages, limit, |page| key(page).millis().to_string()))
    }

    /// Lists what is directly below a page. In the trash that is what went there together with it.
    async fn children(&self, user_id: &str, parent_id: Uuid, cursor: Option<Cursor>, limit: u32) -> Result<PageList> {
        let opened = self.open(user_id, &parent_id.to_string(), Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        let parent = Page::find(&mut connection, &opened.space.id, &parent_id.to_string()).await?;
        if parent.kind == PageKind::SmartFolder {
            drop(connection);
            let place = cursor.map_or(0, |cursor| cursor.key.parse().unwrap_or(0));
            let found = self.pages_of_smart_folder(user_id, &parent, limit, place).await?;
            let next_place = found.next_place();
            let items = found.into_pages();
            let next_cursor = next_place.zip(items.last()).and_then(|(place, last)| {
                Some(Cursor {
                    key: place.to_string(),
                    id: last.id.parse().ok()?,
                })
            });
            return Ok(PageList {
                items,
                next_cursor,
                shares: HashMap::new(),
            });
        }
        let (position, id) = cursor.map_or((None, None), |cursor| (Some(cursor.key), Some(cursor.id.to_string())));
        let pages = select_pages!(
            "page.parent_id = ? AND page.trash_root_id <=> ? AND (? OR page.archived_at IS NULL) AND (? IS NULL OR (page.position, page.id) > (?, ?))
             ORDER BY page.position, page.id LIMIT ?",
            opened.space.id,
            parent.id,
            parent.trash_root_id,
            parent.archived_at.is_some() || parent.is_in_trash(),
            position,
            position,
            id,
            limit + 1
        )
        .fetch_all(&mut *connection)
        .await?;
        drop(connection);
        let mut list = PageList::new(pages, limit, |page| page.position.clone());
        if !opened.is_own() {
            self.show_list_to(user_id, &opened.space, &mut list).await?;
        }
        Ok(list)
    }

    /// Leaves out what somebody else may not see. The list goes on where it would have, so it may be shorter than what was asked for.
    async fn show_list_to(&self, user_id: &str, space: &Space, list: &mut PageList) -> Result<()> {
        let ids: Vec<_> = list.items.iter().map(|page| &*page.id).collect();
        let shares = self.shares(user_id, space, &ids).await?;
        list.items.retain(|page| shares.contains_key(&page.id));
        show_to(&mut *self.database.acquire().await?, user_id, &mut list.items).await?;
        list.shares.extend(shares);
        Ok(())
    }

    /// Lists what the user shares with others, and what others share with the user. There are never many of them.
    async fn shared_pages(&self, user_id: &str, space: &Space) -> Result<PageList> {
        let own = select_pages!(
            "page.trashed_at IS NULL AND EXISTS (SELECT 1 FROM memo_grant AS shared WHERE shared.page_id = page.id AND shared.role <> 'none')
             ORDER BY page.updated_at DESC, page.id DESC",
            space.id
        );
        let mut all = PageList {
            items: own.fetch_all(&self.database).await?,
            next_cursor: None,
            shares: HashMap::new(),
        };
        for space in self.owners_for(user_id).await? {
            let received = select_pages!(
                "page.trashed_at IS NULL AND EXISTS (SELECT 1 FROM memo_grant AS shared WHERE shared.page_id = page.id AND shared.user_id = ? AND shared.role <> 'none')
                 ORDER BY page.updated_at DESC, page.id DESC",
                space.id,
                user_id
            );
            let mut list = PageList {
                items: received.fetch_all(&self.database).await?,
                next_cursor: None,
                shares: HashMap::new(),
            };
            self.show_list_to(user_id, &space, &mut list).await?;
            all.items.append(&mut list.items);
            all.shares.extend(list.shares);
        }
        all.items.sort_by_key(|page| std::cmp::Reverse(page.updated_at.millis()));
        Ok(all)
    }

    pub async fn page(&self, user_id: &str, id: Uuid) -> Result<PageDetail> {
        let (page, opened) = self.open_page(user_id, &id.to_string(), Role::Viewer).await?;
        if !opened.is_own() {
            return self.page_of_another(user_id, page, &opened).await;
        }
        let mut connection = self.database.acquire().await?;
        let child_count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_page WHERE space_id = ? AND parent_id = ? AND trash_root_id <=> ?",
            opened.space.id,
            page.id,
            page.trash_root_id
        )
        .fetch_one(&mut *connection)
        .await?;
        let path = ancestors(&mut connection, page.parent_id.as_deref()).await?;
        drop(connection);
        let values = if page.source_id.is_some() {
            Some(self.row(user_id, page.clone()).await?.into_values())
        } else {
            None
        };
        Ok(PageDetail {
            publication: self.publication(user_id, &page.id).await?,
            people: self.people_of(&page).await?,
            values,
            path,
            page,
            child_count,
            share: None,
        })
    }

    async fn people_of(&self, page: &Page) -> sqlx::Result<Vec<Person>> {
        let verified_by = page.verification.as_ref().and_then(|verification| verification.by.as_ref());
        let ids = [&page.created_by, &page.updated_by, &page.owner_id].into_iter().flatten();
        let ids: Vec<_> = ids.chain(verified_by).collect();
        let people = sqlx::query_as!(
            Person,
            "SELECT id, name, image FROM user WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            Json(ids)
        );
        people.fetch_all(&self.database).await
    }

    /// The same for somebody who was let in. They see neither what is above that nor what was kept from them.
    async fn page_of_another(&self, user_id: &str, page: Page, opened: &Opened) -> Result<PageDetail> {
        let mut connection = self.database.acquire().await?;
        let children = sqlx::query_scalar!(
            "SELECT id FROM memo_page WHERE space_id = ? AND parent_id = ? AND trash_root_id <=> ?",
            opened.space.id,
            page.id,
            page.trash_root_id
        );
        let children = children.fetch_all(&mut *connection).await?;
        let children: Vec<_> = children.iter().map(|id| &**id).collect();
        let child_count = roles(&mut connection, user_id, &children).await?.len();
        let mut path = ancestors(&mut connection, page.parent_id.as_deref()).await?;
        let above: Vec<_> = path.iter().map(|page| &*page.id).collect();
        let visible = roles(&mut connection, user_id, &above).await?;
        path.retain(|page| visible.contains_key(&page.id));
        drop(connection);
        let values = if page.source_id.is_some() {
            Some(self.row(user_id, page.clone()).await?.into_values())
        } else {
            None
        };
        Ok(PageDetail {
            publication: None,
            people: self.people_of(&page).await?,
            values,
            path,
            page,
            child_count: i64::try_from(child_count).unwrap_or(i64::MAX),
            share: Some(Share {
                role: opened.role,
                owner: self.owner_of(&opened.space).await?,
            }),
        })
    }
}

/// The pages above a page, beginning at the top.
async fn ancestors(connection: &mut MySqlConnection, parent_id: Option<&str>) -> sqlx::Result<Vec<Ancestor>> {
    let Some(parent_id) = parent_id else {
        return Ok(Vec::new());
    };
    sqlx::query_as!(
        Ancestor,
        r#"
        WITH RECURSIVE way (id, parent_id, depth) AS (
            SELECT id, parent_id, 1 FROM memo_page WHERE id = ?
            UNION ALL
            SELECT parent.id, parent.parent_id, way.depth + 1 FROM memo_page AS parent JOIN way ON parent.id = way.parent_id
            WHERE way.depth < ?
        )
        SELECT page.id, page.kind AS "kind: PageKind", page.title, page.icon AS "icon: Json<Icon>"
        FROM way JOIN memo_page AS page ON page.id = way.id ORDER BY way.depth DESC
        "#,
        parent_id,
        MAX_DEPTH as u64
    )
    .fetch_all(connection)
    .await
}
