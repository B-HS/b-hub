//! Pages that everybody may read, under an address of their own.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    activity::ActivityKind,
    document::{Document, Node, Titles, keep_public, to_json},
    mutation::split,
    page::{Cover, Icon, Page, PageKind, Style},
    source::{Exhibition, PublicRow, PublicSource, PublicView, RowsFound, VisitorQuery, exhibit, exhibit_row, public_properties},
    space::Space,
    tree::Editor,
};
use crate::{
    error::{AppError, Result, is_duplicate, retry_locked},
    extract::Reason,
    time::Timestamp,
};

/// How many publications a user may have.
const MAX_PUBLICATIONS: i64 = 100;
/// How many pages one of them may have.
const MAX_PAGES: usize = 2000;
/// How many of them search engines are told about.
const MAX_LISTED: u32 = 10_000;
const MIN_SLUG_CHARS: usize = 3;
const MAX_SLUG_CHARS: usize = 80;
/// How much of the title goes into an address that nobody has chosen.
const MAX_TITLE_IN_SLUG: usize = 40;
/// Nobody can guess the address of a page that is only meant for those who have it.
const RANDOM_CHARS: usize = 8;
/// Without those that look like others. A power of two, so that all of them are as likely.
const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
/// Addresses that the application may need itself.
const RESERVED: [&str; 8] = ["app", "api", "admin", "public", "sitemap", "robots", "login", "new"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Audience {
    #[default]
    Anyone,
    /// Everybody who has an account on this hub.
    SignedIn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Theme {
    /// As the device of the visitor has it.
    #[default]
    Auto,
    Light,
    Dark,
}

/// What a publication is like, apart from where it is and who may see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct Options {
    /// Whether the pages below it are part of it.
    includes_children: bool,
    /// Whether search engines may show it.
    is_indexed: bool,
    /// Whether others may copy it to their own memos.
    allows_duplicate: bool,
    /// Whether the way to a page is shown above it.
    shows_path: bool,
    theme: Theme,
    /// What others see when they get the address in a message. The page itself has them otherwise.
    #[garde(inner(length(chars, min = 1, max = 200)))]
    title: Option<String>,
    #[garde(inner(length(chars, min = 1, max = 500)))]
    description: Option<String>,
    image_file_id: Option<Uuid>,
}

/// How a page is published. What is left out is as usual, except for the address, which stays.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewPublication {
    #[garde(inner(custom(is_slug)))]
    slug: Option<String>,
    #[serde(default)]
    audience: Audience,
    /// From then on nobody finds it anymore.
    expires_at: Option<Timestamp>,
    #[serde(flatten)]
    #[garde(dive)]
    options: Options,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Publication {
    page_id: String,
    slug: String,
    audience: Audience,
    expires_at: Option<Timestamp>,
    #[serde(flatten)]
    options: Options,
    created_at: Timestamp,
}

/// A publication in the list of the user.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedPage {
    #[serde(flatten)]
    publication: Publication,
    page_title: String,
    page_icon: Option<Json<Icon>>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct SlugQuery {
    #[garde(skip)]
    slug: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlugCheck {
    is_available: bool,
}

/// A publication that search engines may know.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedSite {
    slug: String,
    updated_at: Timestamp,
}

/// A page among others of the same publication.
#[derive(Clone, Debug, Serialize)]
pub struct PublicLink {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
}

/// A page as visitors see it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicPage {
    site: Site,
    id: String,
    kind: PageKind,
    title: String,
    icon: Option<Json<Icon>>,
    cover: Option<Json<Cover>>,
    style: Option<Json<Style>>,
    updated_at: Timestamp,
    /// The text, as the editor writes it.
    content: Value,
    /// The views of the database, or those that stand in the text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    views: Vec<PublicView>,
    /// What the rows in these views are like.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sources: Vec<PublicSource>,
    /// What the page has in the properties of its source, if it is a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    row: Option<PublicRow>,
    /// The pages above it, beginning with the published one. Empty when that is not shown.
    path: Vec<PublicLink>,
    /// The pages directly below it.
    children: Vec<PublicLink>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Site {
    slug: String,
    root_id: String,
    is_indexed: bool,
    allows_duplicate: bool,
    theme: Theme,
    title: String,
    description: Option<String>,
    image_file_id: Option<Uuid>,
}

/// A page that visitors may see, without its text.
#[derive(Clone)]
struct Shown {
    id: String,
    parent_id: Option<String>,
    kind: PageKind,
    title: String,
    icon: Option<Json<Icon>>,
}

/// A publication with whose it is.
struct Found {
    space_id: String,
    user_id: String,
    publication: Publication,
}

/// A page of somebody else, ready to be copied.
pub(super) struct ForeignPage {
    pub page: Page,
    pub parent_id: Option<String>,
    pub nodes: Vec<Node>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            includes_children: true,
            is_indexed: false,
            allows_duplicate: false,
            shows_path: true,
            theme: Theme::default(),
            title: None,
            description: None,
            image_file_id: None,
        }
    }
}

/// A rule for addresses. They are the same however somebody types them, so there are no capital letters.
fn is_slug(slug: &str, (): &()) -> garde::Result {
    let is_word = |word: &str| !word.is_empty() && word.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9'));
    if (MIN_SLUG_CHARS..=MAX_SLUG_CHARS).contains(&slug.len()) && slug.split('-').all(is_word) && !RESERVED.contains(&slug) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

/// Makes an address from a title. Only letters without accents can be in it.
fn new_slug(title: &str) -> String {
    let mut random = [0; RANDOM_CHARS];
    getrandom::fill(&mut random).expect("the operating system provides randomness");
    let random: String = random
        .iter()
        .map(|byte| char::from(LETTERS[usize::from(*byte) % LETTERS.len()]))
        .collect();
    let words = title
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    let mut slug = String::new();
    for word in words {
        if slug.len() + word.len() >= MAX_TITLE_IN_SLUG {
            break;
        }
        slug.push_str(&word.to_ascii_lowercase());
        slug.push('-');
    }
    slug + &random
}

/// Looks for publications of pages that are not in the trash.
macro_rules! select_publications {
    ($condition:literal $(, $argument:expr)* $(,)?) => {
        sqlx::query!(
            r#"SELECT publication.page_id, publication.slug, publication.audience AS "audience: Audience", publication.expires_at,
                      publication.options AS "options: Json<Options>", publication.created_at, page.space_id, space.user_id,
                      page.title AS page_title, page.icon AS "page_icon: Json<Icon>"
               FROM memo_publication AS publication JOIN memo_page AS page ON page.id = publication.page_id AND page.trashed_at IS NULL
               JOIN memo_space AS space ON space.id = page.space_id
               WHERE "# + $condition
            $(, $argument)*
        )
    };
}

macro_rules! to_publication {
    ($row:expr) => {
        Publication {
            page_id: $row.page_id,
            slug: $row.slug,
            audience: $row.audience,
            expires_at: $row.expires_at,
            options: $row.options.0,
            created_at: $row.created_at,
        }
    };
}

impl Memo {
    pub async fn publications(&self, user_id: &str) -> Result<Vec<PublishedPage>> {
        let rows = select_publications!(
            "space.user_id = ? ORDER BY publication.created_at DESC, publication.page_id",
            user_id
        );
        let rows = rows.fetch_all(&self.database).await?.into_iter().map(|row| PublishedPage {
            publication: to_publication!(row),
            page_title: row.page_title,
            page_icon: row.page_icon,
        });
        Ok(rows.collect())
    }

    pub(super) async fn publication(&self, user_id: &str, page_id: &str) -> Result<Option<Publication>> {
        let row = select_publications!("space.user_id = ? AND publication.page_id = ?", user_id, page_id);
        Ok(row.fetch_optional(&self.database).await?.map(|row| to_publication!(row)))
    }

    /// Whether somebody can still take an address.
    pub async fn check_slug(&self, query: &SlugQuery) -> Result<SlugCheck> {
        let is_taken = sqlx::query_scalar!("SELECT 1 FROM memo_publication WHERE slug = ?", query.slug);
        Ok(SlugCheck {
            is_available: is_slug(&query.slug, &()).is_ok() && is_taken.fetch_optional(&self.database).await?.is_none(),
        })
    }

    /// Publishes a page, or changes how it is published.
    pub async fn publish(&self, user_id: &str, page_id: Uuid, new: NewPublication) -> Result<Publication> {
        self.space(user_id).await?;
        if let Some(id) = new.options.image_file_id {
            self.file(user_id, id).await?;
        }
        let id = page_id.to_string();
        match retry_locked(|| self.try_publish(user_id, &id, &new)).await {
            Err(error) if is_duplicate(&error) => return Err(AppError::MemoSlugTaken),
            outcome => outcome??,
        }
        self.publication(user_id, &id).await?.ok_or(AppError::MemoPageNotFound)
    }

    async fn try_publish(&self, user_id: &str, page_id: &str, new: &NewPublication) -> sqlx::Result<Result<()>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let page = match split(Page::find(&mut transaction, &space.id, page_id).await)? {
            Ok(page) => page,
            Err(refusal) => return Ok(Err(refusal)),
        };
        if page.is_in_trash() {
            return Ok(Err(AppError::MemoPageInTrash));
        }
        if page.encryption.is_some() {
            return Ok(Err(AppError::MemoPageLocked));
        }
        if page.system_name.is_some() || page.kind == PageKind::SmartFolder || page.is_template {
            return Ok(Err(AppError::MemoCannotPublish));
        }
        if page.is_published {
            sqlx::query!(
                "UPDATE memo_publication SET slug = COALESCE(?, slug), audience = ?, options = ?, expires_at = ? WHERE page_id = ?",
                new.slug,
                new.audience,
                Json(&new.options),
                new.expires_at,
                page_id
            )
            .execute(&mut *transaction)
            .await?;
        } else {
            let count = sqlx::query_scalar!(
                "SELECT COUNT(*) FROM memo_publication JOIN memo_page ON memo_page.id = memo_publication.page_id WHERE memo_page.space_id = ?",
                space.id
            );
            if count.fetch_one(&mut *transaction).await? >= MAX_PUBLICATIONS {
                return Ok(Err(AppError::MemoLimitReached));
            }
            sqlx::query!(
                "INSERT INTO memo_publication (page_id, slug, audience, options, expires_at) VALUES (?, ?, ?, ?, ?)",
                page_id,
                new.slug.clone().unwrap_or_else(|| new_slug(&page.title)),
                new.audience,
                Json(&new.options),
                new.expires_at
            )
            .execute(&mut *transaction)
            .await?;
        }
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        if !page.is_published {
            editor.note(page_id, ActivityKind::Published, None).await?;
        }
        if let Err(refusal) = split(editor.record(page_id).await)? {
            return Ok(Err(refusal));
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(Ok(()))
    }

    /// Closes a page again. Its address is free for others from then on.
    pub async fn unpublish(&self, user_id: &str, page_id: Uuid) -> Result<()> {
        self.space(user_id).await?;
        let page_id = page_id.to_string();
        retry_locked(|| self.try_unpublish(user_id, &page_id)).await?
    }

    async fn try_unpublish(&self, user_id: &str, page_id: &str) -> sqlx::Result<Result<()>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        if let Err(refusal) = split(Page::find(&mut transaction, &space.id, page_id).await)? {
            return Ok(Err(refusal));
        }
        let deleted = sqlx::query!("DELETE FROM memo_publication WHERE page_id = ?", page_id);
        if deleted.execute(&mut *transaction).await?.rows_affected() == 0 {
            return Ok(Ok(()));
        }
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        editor.note(page_id, ActivityKind::Unpublished, None).await?;
        if let Err(refusal) = split(editor.record(page_id).await)? {
            return Ok(Err(refusal));
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(Ok(()))
    }

    /// Lists what search engines may show, for the map of the site.
    pub async fn listed_sites(&self) -> Result<Vec<ListedSite>> {
        let sites = sqlx::query_as!(
            ListedSite,
            "SELECT publication.slug, page.updated_at
             FROM memo_publication AS publication JOIN memo_page AS page ON page.id = publication.page_id AND page.trashed_at IS NULL
             WHERE publication.audience = 'anyone' AND publication.options->'$.isIndexed' = TRUE
                   AND (publication.expires_at IS NULL OR publication.expires_at > ?)
             ORDER BY publication.created_at DESC LIMIT ?",
            Timestamp::now(),
            MAX_LISTED
        );
        Ok(sites.fetch_all(&self.database).await?)
    }

    /// Finds a publication that somebody may see. Those that are over are gone for everybody.
    async fn visible(&self, slug: &str, is_signed_in: bool) -> Result<Found> {
        let row = select_publications!("publication.slug = ?", slug)
            .fetch_optional(&self.database)
            .await?;
        let row = row.filter(|row| row.expires_at.is_none_or(|end| end > Timestamp::now()));
        let row = row.ok_or(AppError::MemoPageNotFound)?;
        if row.audience == Audience::SignedIn && !is_signed_in {
            return Err(AppError::Unauthorized);
        }
        Ok(Found {
            space_id: row.space_id,
            user_id: row.user_id,
            publication: to_publication!(row),
        })
    }

    /// Lists the pages of a publication. The published one comes first. Rows of databases are not among them, because there may be many.
    async fn shown_pages(&self, found: &Found) -> sqlx::Result<Vec<Shown>> {
        let root_id = &found.publication.page_id;
        sqlx::query_as!(
            Shown,
            r#"WITH RECURSIVE below (id, depth) AS (
                   SELECT id, 1 FROM memo_page WHERE id = ?
                   UNION ALL
                   SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                   WHERE ? AND child.trashed_at IS NULL AND child.encryption IS NULL AND child.kind <> 'smart_folder' AND child.source_id IS NULL AND NOT child.is_template
                         AND below.depth < ?
               )
               SELECT page.id AS "id!", page.parent_id, page.kind AS "kind!: PageKind", page.title AS "title!", page.icon AS "icon: Json<Icon>"
               FROM memo_page AS page JOIN below ON below.id = page.id
               ORDER BY below.depth, page.position, page.id LIMIT ?"#,
            root_id,
            found.publication.options.includes_children,
            MAX_DEPTH as u64,
            MAX_PAGES as u64
        )
        .fetch_all(&self.database)
        .await
    }

    /// Finds a page of a publication, and whose it is. Without the name of one, that is the published page itself.
    pub(super) async fn shown_page(&self, slug: &str, page_id: Option<Uuid>, is_signed_in: bool) -> Result<Option<(String, String)>> {
        let found = match self.visible(slug, is_signed_in).await {
            Ok(found) => found,
            Err(AppError::MemoPageNotFound | AppError::Unauthorized) => return Ok(None),
            Err(error) => return Err(error),
        };
        let root_id = found.publication.page_id.clone();
        let Some(page_id) = page_id.map(|id| id.to_string()).filter(|id| *id != root_id) else {
            return Ok(Some((root_id, found.user_id)));
        };
        let mut shown = self.shown_pages(&found).await?;
        self.add_shown(&found, &mut shown, std::iter::once(page_id.clone())).await?;
        let is_shown = shown.iter().any(|page| page.id == page_id);
        Ok(is_shown.then_some((page_id, found.user_id)))
    }

    /// Adds those of some pages that are below a row of the publication, with everything between.
    async fn add_shown(&self, found: &Found, shown: &mut Vec<Shown>, ids: impl Iterator<Item = String>) -> sqlx::Result<()> {
        let mut known: HashSet<String> = shown.iter().map(|page| page.id.clone()).collect();
        let wanted: Vec<_> = ids.filter(|id| !known.contains(id)).collect();
        if wanted.is_empty() || !found.publication.options.includes_children {
            return Ok(());
        }
        let above = sqlx::query_as!(
            Shown,
            r#"WITH RECURSIVE way (id, parent_id, depth) AS (
                   SELECT id, parent_id, 1 FROM memo_page
                   WHERE space_id = ? AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
                   UNION DISTINCT
                   SELECT parent.id, parent.parent_id, way.depth + 1 FROM memo_page AS parent JOIN way ON parent.id = way.parent_id
                   WHERE way.depth < ?
               )
               SELECT page.id AS "id!", page.parent_id, page.kind AS "kind!: PageKind", page.title AS "title!", page.icon AS "icon: Json<Icon>"
               FROM memo_page AS page
               WHERE page.id IN (SELECT id FROM way) AND page.trashed_at IS NULL AND page.encryption IS NULL AND page.kind <> 'smart_folder'
                     AND NOT page.is_template"#,
            found.space_id,
            Json(&wanted),
            MAX_DEPTH as u64
        );
        let above = above.fetch_all(&self.database).await?;
        let above: HashMap<_, _> = above.into_iter().map(|page| (page.id.clone(), page)).collect();
        for id in wanted {
            let mut way = Vec::new();
            let mut next = Some(&id);
            // It ends at a page that is known to be shown, or somewhere outside of the publication.
            let is_shown = loop {
                match next {
                    Some(id) if known.contains(id) => break true,
                    Some(id) => match above.get(id) {
                        Some(page) if way.len() < MAX_DEPTH => {
                            way.push(page.clone());
                            next = page.parent_id.as_ref();
                        }
                        _ => break false,
                    },
                    None => break false,
                }
            };
            if is_shown {
                known.extend(way.iter().map(|page| page.id.clone()));
                shown.extend(way);
            }
        }
        Ok(())
    }

    /// The pages directly below one, for the list on it. Rows are in the views instead.
    async fn shown_below(&self, found: &Found, id: &str) -> sqlx::Result<Vec<PublicLink>> {
        if !found.publication.options.includes_children {
            return Ok(Vec::new());
        }
        sqlx::query_as!(
            PublicLink,
            r#"SELECT id, title, icon AS "icon: Json<Icon>" FROM memo_page
               WHERE parent_id = ? AND trashed_at IS NULL AND kind <> 'smart_folder' AND source_id IS NULL AND NOT is_template
               ORDER BY position, id LIMIT ?"#,
            id,
            MAX_PAGES as u64
        )
        .fetch_all(&self.database)
        .await
    }

    /// Shows a page of a publication to a visitor. Without the name of one, that is the published page itself.
    pub async fn public_page(&self, slug: &str, page_id: Option<Uuid>, is_signed_in: bool) -> Result<PublicPage> {
        let found = self.visible(slug, is_signed_in).await?;
        let mut shown = self.shown_pages(&found).await?;
        let root_id = found.publication.page_id.clone();
        let id = page_id.map_or_else(|| root_id.clone(), |id| id.to_string());
        self.add_shown(&found, &mut shown, std::iter::once(id.clone())).await?;
        if !shown.iter().any(|page| page.id == id) {
            return Err(AppError::MemoPageNotFound);
        }
        let page = self.found(&found.user_id, &id).await?;
        let content = if page.document_revision.is_some() {
            let stored = self.stored(&found.user_id, uuid(&id)?).await?;
            let mentioned = self.pages_in(&stored).await?;
            self.add_shown(&found, &mut shown, mentioned.iter().map(Uuid::to_string)).await?;
            let titles: Titles = shown.iter().map(|page| (page.id.clone(), page.title.clone())).collect();
            let write = move |state: &[u8], updates: &[Vec<u8>]| {
                let mut nodes = Document::load(state, updates)?.nodes();
                keep_public(&mut nodes, &titles);
                Ok(to_json(&nodes, &titles))
            };
            stored.with(write).await?
        } else {
            Value::Array(Vec::new())
        };
        let places: HashMap<&str, &Shown> = shown.iter().map(|page| (&*page.id, page)).collect();
        let owner = (&*found.user_id, &*found.space_id);
        let calendar = self.calendar(&found.user_id, None).await?;
        let mut connection = self.database.acquire().await?;
        let Exhibition { views, mut sources } = exhibit(&mut connection, owner, &id, |id| places.contains_key(id)).await?;
        let mut row = None;
        // Nobody has published the database of a row that is published alone.
        if id != root_id
            && let Some((source, own)) = exhibit_row(&mut connection, owner, &page, calendar).await?
        {
            if !sources.iter().any(|known| known.is(&source)) {
                sources.push(source);
            }
            row = Some(own);
        }
        drop(connection);
        let children = self.shown_below(&found, &id).await?;
        let options = found.publication.options.clone();
        let mut path = Vec::new();
        let mut above = Some(&*id).filter(|id| options.shows_path && *id != root_id);
        while let Some(parent) = above.and_then(|id| places[id].parent_id.as_deref()).and_then(|id| places.get(id)) {
            path.push(PublicLink::of(parent));
            above = Some(&*parent.id).filter(|id| *id != root_id);
        }
        path.reverse();
        if let Some(row) = &mut row {
            self.name_related(&found, &shown, vec![row]).await?;
        }
        Ok(PublicPage {
            children,
            path,
            views,
            sources,
            row,
            site: Site {
                slug: found.publication.slug,
                is_indexed: options.is_indexed,
                allows_duplicate: options.allows_duplicate,
                theme: options.theme,
                title: options.title.unwrap_or_else(|| places[&*root_id].title.clone()),
                description: options.description,
                image_file_id: options.image_file_id,
                root_id,
            },
            id: page.id,
            kind: page.kind,
            title: page.title,
            icon: page.icon,
            cover: page.cover,
            style: page.style,
            updated_at: page.updated_at,
            content,
        })
    }

    /// Finds the rows of a view that is on some page of a publication.
    pub async fn public_rows(&self, slug: &str, view_id: Uuid, is_signed_in: bool, query: VisitorQuery) -> Result<RowsFound<PublicRow>> {
        let found = self.visible(slug, is_signed_in).await?;
        let (view, database_id) = self.view_with_database(&found.user_id, &found.space_id, view_id).await?;
        let mut shown = self.shown_pages(&found).await?;
        let places = [view.page_id.clone(), database_id];
        self.add_shown(&found, &mut shown, places.iter().cloned()).await?;
        if !places.iter().all(|id| shown.iter().any(|page| page.id == *id)) {
            return Err(AppError::MemoViewNotFound);
        }
        let mut rows = self.rows_for_visitors((&found.user_id, &found.space_id), &view, query).await?;
        self.name_related(&found, &shown, rows.rows_mut()).await?;
        Ok(rows)
    }

    /// Names the pages that rows lead to, as far as they are a part of the publication.
    async fn name_related(&self, found: &Found, shown: &[Shown], rows: Vec<&mut PublicRow>) -> Result<()> {
        let ids: HashSet<_> = rows.iter().flat_map(|row| row.related()).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let mut shown = shown.to_vec();
        self.add_shown(found, &mut shown, ids.into_iter()).await?;
        let titles = shown.iter().map(|page| (page.id.clone(), page.title.clone())).collect();
        for row in rows {
            row.keep_related(&titles);
        }
        Ok(())
    }

    /// Where a visitor finds the content of a file for a few minutes. It has to be on a page that they may see.
    pub async fn public_file(&self, slug: &str, file_id: Uuid, is_signed_in: bool) -> Result<String> {
        let found = self.visible(slug, is_signed_in).await?;
        let id = file_id.to_string();
        let file = sqlx::query!("SELECT asset_id FROM memo_file WHERE id = ? AND space_id = ?", id, found.space_id);
        let file = file.fetch_optional(&self.database).await?.ok_or(AppError::MemoFileNotFound)?;
        if found.publication.options.image_file_id != Some(file_id) && !self.is_file_shown(&found, &id).await? {
            return Err(AppError::MemoFileNotFound);
        }
        self.drive.shown_address(file.asset_id, &found.user_id).await
    }

    /// Whether a file is on a page that visitors may see: in the text, as its cover, or in a property that is shown.
    async fn is_file_shown(&self, found: &Found, file_id: &str) -> Result<bool> {
        let uses = sqlx::query!(
            r#"SELECT page_id AS "page_id!", NULL AS "property_id: String", NULL AS "database_id: String" FROM memo_file_page WHERE file_id = ?
               UNION ALL
               SELECT id, NULL, NULL FROM memo_page WHERE space_id = ? AND cover->>'$.fileId' = ?
               UNION ALL
               SELECT value.page_id, value.property_id, source.database_id FROM memo_value AS value
               JOIN memo_property AS property ON property.id = value.property_id AND property.deleted_at IS NULL
               JOIN memo_page AS page ON page.id = value.page_id AND page.source_id = property.source_id
               JOIN memo_source AS source ON source.id = property.source_id
               WHERE value.file_id = ?"#,
            file_id,
            found.space_id,
            file_id,
            file_id
        );
        let uses = uses.fetch_all(&self.database).await?;
        let mut shown = self.shown_pages(found).await?;
        self.add_shown(found, &mut shown, uses.iter().map(|used| used.page_id.clone()))
            .await?;
        let shown: HashSet<_> = shown.into_iter().map(|page| page.id).collect();
        for used in uses.into_iter().filter(|used| shown.contains(&used.page_id)) {
            let (Some(property_id), Some(database_id)) = (used.property_id, used.database_id) else {
                return Ok(true);
            };
            if !shown.contains(&database_id) {
                continue;
            }
            let mut connection = self.database.acquire().await?;
            let owner = (&*found.user_id, &*found.space_id);
            let visible = public_properties(&mut connection, owner, &database_id).await?;
            if visible.contains(&uuid(&property_id)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Reads a publication for a copy, without what only its owner has.
    pub(super) async fn pages_to_take(&self, slug: &str) -> Result<Vec<ForeignPage>> {
        let found = self.visible(slug, true).await?;
        if !found.publication.options.allows_duplicate {
            return Err(AppError::MemoCannotCopy);
        }
        let mut shown = self.shown_pages(&found).await?;
        // The rows would have to come with their source, and with everything that only its owner knows.
        shown.retain(|page| page.kind != PageKind::Database);
        if shown.is_empty() {
            return Err(AppError::MemoCannotCopy);
        }
        let titles: Titles = shown.iter().map(|page| (page.id.clone(), page.title.clone())).collect();
        let mut pages = Vec::with_capacity(shown.len());
        for one in shown {
            let page = self.found(&found.user_id, &one.id).await?;
            let nodes = if page.document_revision.is_some() {
                let stored = self.stored(&found.user_id, uuid(&one.id)?).await?;
                let titles = titles.clone();
                let read = move |state: &[u8], updates: &[Vec<u8>]| {
                    let mut nodes = Document::load(state, updates)?.nodes();
                    keep_public(&mut nodes, &titles);
                    Ok(nodes)
                };
                stored.with(read).await?
            } else {
                Vec::new()
            };
            let parent_id = one.parent_id.filter(|_| one.id != found.publication.page_id);
            pages.push(ForeignPage { page, parent_id, nodes });
        }
        Ok(pages)
    }
}

impl PublicPage {
    pub fn is_indexed(&self) -> bool {
        self.site.is_indexed
    }
}

impl PublicLink {
    fn of(page: &Shown) -> Self {
        Self {
            id: page.id.clone(),
            title: page.title.clone(),
            icon: page.icon.clone(),
        }
    }
}

fn uuid(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id).map_err(|error| AppError::InternalError(error.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_addresses_that_it_takes() {
        for (title, start) in [
            ("Osaka Trip 2026", "osaka-trip-2026-"),
            ("여행 준비", ""),
            (&"a".repeat(100), ""),
            ("C++ / Rust!", "c-rust-"),
        ] {
            let slug = new_slug(title);
            assert!(is_slug(&slug, &()).is_ok(), "{slug}");
            assert!(slug.starts_with(start) && slug.len() == start.len() + RANDOM_CHARS, "{slug}");
        }
        for slug in ["ab", "Osaka", "-osaka", "osaka-", "osa--ka", "오사카", "admin", &"a".repeat(81)] {
            assert!(is_slug(slug, &()).is_err(), "{slug}");
        }
    }
}
