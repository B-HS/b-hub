//! Finds pages by what is written on them.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySql, MySqlConnection, QueryBuilder, types::Json};

use super::{
    Memo, chunk,
    filter::{Calendar, Filter},
    page::{Page, select_pages},
    settings::TimeZone,
};
use crate::{error::Result, like};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
/// Nobody reads further than this. Those who need everything have it from the changes.
pub(super) const MAX_OFFSET: u32 = 10_000;
const MAX_TEXT_CHARS: usize = 200;
const MAX_SORTS: usize = 10;
/// How much of a text is shown with a page that was found, and how much of that comes before the words.
const EXCERPT_CHARS: i32 = 160;
const EXCERPT_LEAD: i32 = 40;
/// The index consists of two letters each.
const INDEXED_CHARS: usize = 2;

/// What the user is looking for. Without anything, that is every page.
#[derive(Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct Search {
    /// All of these words have to be on the page, or in what devices have read in its files.
    #[garde(inner(length(chars, max = MAX_TEXT_CHARS)))]
    text: Option<String>,
    #[garde(dive)]
    filter: Option<Filter>,
    /// Without an order, those come first whose title fits, and then those that were edited last.
    #[garde(length(max = MAX_SORTS))]
    sorts: Vec<Sort>,
    /// Where days begin and end for the conditions. Otherwise it is where the settings say.
    time_zone: Option<TimeZone>,
    cursor: Option<Offset>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

/// The same for an address, where conditions have no place.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct TextSearch {
    #[garde(length(chars, min = 1, max = MAX_TEXT_CHARS))]
    q: String,
    cursor: Option<Offset>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    field: SortField,
    #[serde(default)]
    direction: Direction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SortField {
    EditedAt,
    CreatedAt,
    Title,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Asc,
    Desc,
}

/// How many pages the client has already.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Offset(pub u32);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Findings {
    items: Vec<Finding>,
    next_cursor: Option<Offset>,
}

#[derive(Debug, Serialize)]
struct Finding {
    #[serde(flatten)]
    page: Page,
    /// The text around the first of the words. Missing when they are only in the title, or nobody has asked for any.
    #[serde(skip_serializing_if = "Option::is_none")]
    excerpt: Option<String>,
}

impl TryFrom<String> for Offset {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        match text.parse() {
            Ok(offset) if offset <= MAX_OFFSET => Ok(Self(offset)),
            _ => Err("cursors are numbers"),
        }
    }
}

impl From<Offset> for String {
    fn from(Offset(offset): Offset) -> Self {
        offset.to_string()
    }
}

impl From<TextSearch> for Search {
    fn from(search: TextSearch) -> Self {
        Self {
            text: Some(search.q),
            cursor: search.cursor,
            limit: search.limit,
            ..Self::default()
        }
    }
}

impl Sort {
    pub fn push_to(self, query: &mut QueryBuilder<MySql>) {
        query.push(match self.field {
            SortField::EditedAt => "page.updated_at",
            SortField::CreatedAt => "page.created_at",
            SortField::Title => "page.title",
        });
        query.push(match self.direction {
            Direction::Asc => " ASC, ",
            Direction::Desc => " DESC, ",
        });
    }
}

/// Asks the index first, which knows quickly where a word may be. It leaves out pairs of letters with short English words in them, so it
/// is only asked for words without any.
fn push_word(query: &mut QueryBuilder<MySql>, word: &str) {
    let is_indexed = word.chars().count() >= INDEXED_CHARS && word.chars().all(|letter| letter.is_alphabetic() && !letter.is_ascii());
    if is_indexed {
        query
            .push(" AND MATCH(search.title, search.body, search.file_text) AGAINST(")
            .push_bind(format!("+\"{word}\""))
            .push(" IN BOOLEAN MODE)");
    }
    let pattern = like::containing(word);
    query
        .push(" AND (page.title LIKE ")
        .push_bind(pattern.clone())
        .push(" OR search.body LIKE ")
        .push_bind(pattern.clone())
        .push(" OR search.file_text LIKE ")
        .push_bind(pattern)
        .push(")");
}

impl Findings {
    /// How many pages come before those that were not among these anymore.
    pub fn next_place(&self) -> Option<u32> {
        self.next_cursor.map(|Offset(place)| place)
    }

    pub fn into_pages(self) -> Vec<Page> {
        self.items.into_iter().map(|finding| finding.page).collect()
    }
}

impl Memo {
    /// Finds pages with text. Folders and what is in the trash are not among them.
    pub async fn search(&self, user_id: &str, search: Search) -> Result<Findings> {
        let space = self.space(user_id).await?;
        let limit = search.limit.unwrap_or(DEFAULT_LIMIT);
        let Offset(offset) = search.cursor.unwrap_or_default();
        let words: Vec<_> = search.text.as_deref().unwrap_or_default().split_whitespace().collect();
        let settings = self.settings(user_id).await?;
        let calendar = Calendar::new(search.time_zone.unwrap_or(settings.time_zone), settings.week_starts_on);

        let mut query = QueryBuilder::new(
            "SELECT page.id FROM memo_page AS page LEFT JOIN memo_search AS search ON search.page_id = page.id WHERE page.space_id = ",
        );
        query
            .push_bind(space.id.clone())
            .push(" AND page.kind = 'page' AND page.trashed_at IS NULL AND page.archived_at IS NULL AND page.is_template = FALSE");
        for word in &words {
            push_word(&mut query, word);
        }
        if let Some(filter) = &search.filter {
            query.push(" AND ");
            filter.push_to(&mut query, user_id, calendar);
        }
        query.push(" ORDER BY ");
        for sort in &search.sorts {
            sort.push_to(&mut query);
        }
        if search.sorts.is_empty()
            && let Some(first) = words.first()
        {
            query.push("page.title LIKE ").push_bind(like::containing(first)).push(" DESC, ");
        }
        query
            .push("page.updated_at DESC, page.id DESC LIMIT ")
            .push_bind(limit + 1)
            .push(" OFFSET ")
            .push_bind(offset);
        let mut ids: Vec<String> = query.build_query_scalar().fetch_all(&self.database).await?;
        let has_more = ids.len() > limit as usize && offset + limit <= MAX_OFFSET;
        ids.truncate(limit as usize);
        let mut excerpts = match words.first() {
            Some(word) => self.excerpts(&ids, word).await?,
            None => HashMap::new(),
        };
        let items = self.pages_in_order(&space.id, &ids).await?.into_iter().map(|page| Finding {
            excerpt: excerpts.remove(&page.id),
            page,
        });
        Ok(Findings {
            items: items.collect(),
            next_cursor: has_more.then_some(Offset(offset + limit)),
        })
    }

    /// The pages of a smart folder, as they are now.
    pub(super) async fn pages_of_smart_folder(&self, user_id: &str, folder: &Page, limit: u32, place: u32) -> Result<Findings> {
        let search = Search {
            filter: folder.filter.as_ref().map(|filter| filter.0.clone()),
            sorts: folder.sorts(),
            cursor: Some(Offset(place.min(MAX_OFFSET))),
            limit: Some(limit),
            ..Search::default()
        };
        self.search(user_id, search).await
    }

    pub(super) async fn pages_in_order(&self, space_id: &str, ids: &[String]) -> sqlx::Result<Vec<Page>> {
        let pages = select_pages!(
            "page.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS found)",
            space_id,
            Json(ids)
        );
        let pages = pages.fetch_all(&self.database).await?;
        let mut pages: HashMap<_, _> = pages.into_iter().map(|page| (page.id.clone(), page)).collect();
        Ok(ids.iter().filter_map(|id| pages.remove(id)).collect())
    }

    async fn excerpts(&self, ids: &[String], word: &str) -> sqlx::Result<HashMap<String, String>> {
        let rows = sqlx::query!(
            r#"SELECT page_id, IF(place > 0, SUBSTRING(body, GREATEST(1, place - ?), ?), SUBSTRING(file_text, GREATEST(1, file_place - ?), ?))
                          AS "excerpt!: String"
               FROM (
                   SELECT page_id, body, file_text, LOCATE(?, body) AS place, LOCATE(?, file_text) AS file_place FROM memo_search
                   WHERE page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS found)
               ) AS found
               WHERE place > 0 OR file_place > 0"#,
            EXCERPT_LEAD,
            EXCERPT_CHARS,
            EXCERPT_LEAD,
            EXCERPT_CHARS,
            word,
            word,
            Json(ids)
        );
        let rows = rows.fetch_all(&self.database).await?;
        let one_line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(rows.into_iter().map(|row| (row.page_id, one_line(row.excerpt))).collect())
    }
}

/// Notes the title of a page for the search.
pub(super) async fn write_title(connection: &mut MySqlConnection, page_id: &str, title: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO memo_search (page_id, title, body, file_text) VALUES (?, ?, '', '') AS new ON DUPLICATE KEY UPDATE title = new.title",
        page_id,
        title
    )
    .execute(&mut *connection)
    .await?;
    chunk::write_title(connection, page_id, title).await
}

/// Notes what is written on a page.
pub(super) async fn write_body(connection: &mut MySqlConnection, page_id: &str, body: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO memo_search (page_id, title, body, file_text) SELECT id, title, ?, '' FROM memo_page WHERE id = ?
         ON DUPLICATE KEY UPDATE body = ?",
        body,
        page_id,
        body
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Notes what devices have read in the files of some pages, and what the files are called.
pub(super) async fn write_file_texts(connection: &mut MySqlConnection, page_ids: &HashSet<String>) -> sqlx::Result<()> {
    for page_id in page_ids {
        let files = sqlx::query!(
            r#"SELECT file.name AS "name!", file.text AS "text?", (
                   SELECT GROUP_CONCAT(said.text SEPARATOR ' ') FROM JSON_TABLE(file.transcript, '$[*]' COLUMNS (text text PATH '$.text')) AS said
               ) AS "said: String"
               FROM memo_file_page AS used
               JOIN memo_page AS page ON page.id = used.page_id
               JOIN memo_file AS file ON file.id = used.file_id AND file.space_id = page.space_id
               WHERE used.page_id = ? ORDER BY file.id"#,
            page_id
        );
        let files = files.fetch_all(&mut *connection).await?;
        let texts = files.into_iter().flat_map(|file| [Some(file.name), file.text, file.said]);
        let text = texts.flatten().collect::<Vec<_>>().join("\n");
        sqlx::query!(
            "UPDATE memo_search SET file_text = ? WHERE page_id = ? AND file_text <> ?",
            text,
            page_id,
            text
        )
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}
