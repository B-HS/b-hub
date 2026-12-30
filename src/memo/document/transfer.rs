//! Bringing many pages in and out at once. Clients read the archives of other applications and write their own, because they have the
//! files and the time for it. The hub only takes and gives the pages, a pile at a time.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Acquire, MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    block::{Outline, Titles, mentioned_pages},
    content::Document,
    copy::{NewWrittenPage, WrittenPage},
    markdown,
    store::Stored,
};
use crate::{
    error::{AppError, Result, retry_locked},
    memo::{
        Memo,
        mutation::split,
        page::{Page, select_pages},
        source::{Values, values_of},
        space::Space,
        tree::Editor,
    },
    time::Timestamp,
};

/// How many pages are in one pile.
const MAX_PAGES: usize = 100;
/// From so much text on, what is left waits for the next request.
const ENOUGH_BYTES: usize = 4 * 1024 * 1024;

/// Pages from elsewhere. Those that have others below them come first.
#[derive(Debug, Deserialize, Validate)]
pub struct NewImport {
    #[garde(length(min = 1, max = MAX_PAGES), dive)]
    pages: Vec<ImportedPage>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
struct ImportedPage {
    #[serde(flatten)]
    #[garde(dive)]
    page: NewWrittenPage,
    /// When it was made where it comes from.
    #[garde(skip)]
    created_at: Option<Timestamp>,
    #[garde(skip)]
    updated_at: Option<Timestamp>,
}

/// What became of the pages, in the same order. One that is refused does not keep the others from coming.
#[derive(Debug, Serialize)]
pub struct Imported {
    /// The number of the last change in the space.
    seq: u64,
    results: Vec<ImportResult>,
}

#[derive(Clone, Debug, Serialize)]
struct ImportResult {
    id: Uuid,
    #[serde(flatten)]
    outcome: ImportOutcome,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
enum ImportOutcome {
    /// It is there, from this request or from the same one before.
    Created,
    Rejected {
        error: Value,
    },
}

/// A page that can be written, or why it cannot.
struct Prepared {
    id: Uuid,
    page: Result<WrittenPage, Value>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ExportSelection {
    #[garde(length(min = 1, max = MAX_PAGES))]
    ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    items: Vec<ExportedPage>,
    /// Those that did not fit. The client asks for them again.
    remaining_ids: Vec<Uuid>,
    /// Those that are not there anymore.
    missing_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportedPage {
    page: Page,
    /// Missing when the page has no text, or when only the devices of the user can read it.
    markdown: Option<String>,
    /// The files in the text. It names them with their address.
    file_ids: Vec<Uuid>,
    /// What a row has in its properties.
    values: Option<Values>,
}

impl Memo {
    pub async fn import(&self, user_id: &str, new: NewImport) -> Result<Imported> {
        self.space(user_id).await?;
        let own: Titles = new.pages.iter().map(|page| page.page.title()).collect();
        let mut prepared = Vec::with_capacity(new.pages.len());
        for ImportedPage {
            page,
            created_at,
            updated_at,
        } in new.pages
        {
            let id = page.id();
            let page = match self.written(user_id, page, &own).await {
                Err(error @ AppError::InternalError(_)) => return Err(error),
                page => page.map_err(|refusal| refusal.describe()),
            };
            prepared.push(Prepared {
                id,
                page,
                created_at,
                updated_at,
            });
        }
        let imported = retry_locked(|| self.try_import_pages(user_id, &prepared)).await?;
        for page in prepared.iter().filter_map(|prepared| prepared.page.as_ref().ok()) {
            if page.has_text() {
                self.projector.schedule(self.clone(), page.id());
            }
        }
        Ok(imported)
    }

    async fn try_import_pages(&self, user_id: &str, prepared: &[Prepared]) -> sqlx::Result<Imported> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let mut results = Vec::with_capacity(prepared.len());
        for one in prepared {
            let outcome = match &one.page {
                Ok(page) => one.create(page, &mut transaction, &mut space, user_id).await?,
                Err(error) => ImportOutcome::Rejected { error: error.clone() },
            };
            results.push(ImportResult { id: one.id, outcome });
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(Imported { seq: space.seq, results })
    }

    /// Reads many pages with their texts, for an archive that the client makes.
    pub async fn export(&self, user_id: &str, selection: &ExportSelection) -> Result<Exported> {
        let space = self.space(user_id).await?;
        let mut transaction = self.database.begin().await?;
        let pages = select_pages!(
            "page.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            space.id,
            Json(&selection.ids)
        );
        let mut pages = pages.fetch_all(&mut *transaction).await?;
        let rows: Vec<_> = pages.iter().filter(|page| page.source_id.is_some()).map(|page| &*page.id).collect();
        let mut values = values_of(&mut transaction, &rows).await?;
        transaction.commit().await?;
        let mut exported = Exported {
            items: Vec::with_capacity(pages.len()),
            remaining_ids: Vec::new(),
            missing_ids: Vec::new(),
        };
        let mut length = 0;
        for id in &selection.ids {
            let name = id.to_string();
            let Some(index) = pages.iter().position(|page| page.id == name) else {
                exported.missing_ids.push(*id);
                continue;
            };
            if length >= ENOUGH_BYTES {
                exported.remaining_ids.push(*id);
                continue;
            }
            let page = pages.swap_remove(index);
            let (markdown, file_ids) = if page.document_revision.is_some() && page.encryption.is_none() {
                let (markdown, files) = self.text_of(user_id, *id).await?;
                (Some(markdown), files)
            } else {
                (None, Vec::new())
            };
            length += markdown.as_ref().map_or(0, String::len);
            exported.items.push(ExportedPage {
                values: values.remove(&page.id),
                page,
                markdown,
                file_ids,
            });
        }
        Ok(exported)
    }

    async fn text_of(&self, user_id: &str, page_id: Uuid) -> Result<(String, Vec<Uuid>)> {
        let stored: Stored = self.stored(user_id, page_id).await?;
        let nodes = stored.with(|state, updates| Ok(Document::load(state, updates)?.nodes())).await?;
        let titles = self.titles(user_id, &mentioned_pages(&nodes)).await?;
        let files: HashSet<_> = Outline::read(&nodes, &titles).files;
        Ok((markdown::write(&nodes, &titles), files.into_iter().collect()))
    }
}

impl Prepared {
    /// Creates the page, and takes back what that has done if it is refused halfway.
    async fn create(
        &self,
        page: &WrittenPage,
        connection: &mut MySqlConnection,
        space: &mut Space,
        user_id: &str,
    ) -> sqlx::Result<ImportOutcome> {
        let mut savepoint = connection.begin().await?;
        let mut changed = space.clone();
        let mut editor = Editor {
            connection: &mut savepoint,
            space: &mut changed,
            user_id,
        };
        match split(page.create(&mut editor).await)? {
            Ok(page) => {
                sqlx::query!(
                    "UPDATE memo_page SET created_at = COALESCE(?, created_at), updated_at = COALESCE(?, ?, updated_at) WHERE id = ?",
                    self.created_at,
                    self.updated_at,
                    self.created_at,
                    page.id
                )
                .execute(&mut *savepoint)
                .await?;
                savepoint.commit().await?;
                *space = changed;
                Ok(ImportOutcome::Created)
            }
            Err(refusal) => {
                savepoint.rollback().await?;
                Ok(ImportOutcome::Rejected { error: refusal.describe() })
            }
        }
    }
}
