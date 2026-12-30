//! Creates pages that have a text from the beginning: written by a program, or copied from others.

use std::collections::HashMap;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::MySqlConnection;
use uuid::Uuid;

use super::{
    MAX_UPDATE_BYTES, PAGE_ADDRESS,
    block::{Titles, mentioned_pages},
    content::{Document, check_update},
    node::{Node, version_for},
    parse::{TooDeep, find_mentions, parse},
    public::drop_files,
    store::EMPTY,
    writing::PageUpdate,
};
use crate::{
    domain::Domain,
    error::{AppError, Result, retry_locked},
    extract::Patch,
    heavy::{self, Lane},
    memo::{
        MAX_DEPTH, Memo, Operation,
        access::{Role, roles},
        filter::Calendar,
        formula::Clock,
        mutation::split,
        page::{Cover, NewPage, Page, PageKind, select_pages},
        publication::ForeignPage,
        source::{TemplateFilling, ValueChanges},
        space::Space,
        tree::Editor,
    },
};

/// How many pages are copied at once.
const MAX_COPIED: usize = 200;

#[derive(Debug, Deserialize, Validate)]
pub struct NewWrittenPage {
    #[serde(flatten)]
    #[garde(dive)]
    page: NewPage,
    #[garde(inner(length(bytes, max = MAX_UPDATE_BYTES)))]
    markdown: Option<String>,
    /// Begins with what a template has. What the request says itself counts more.
    #[garde(skip)]
    #[serde(rename = "templateId")]
    template_id: Option<Uuid>,
}

/// What somebody has copied from the publication of another user.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenPages {
    page: Page,
    page_count: usize,
    /// How many files are missing in the copy, because they belong to the other user.
    missing_file_count: usize,
}

/// A page that is about to be created, with everything that is written on it.
pub(super) struct WrittenPage {
    page: NewPage,
    text: Option<PageUpdate>,
    original: Option<Original>,
}

/// What a copy was made from. Everything has the same name in the copy as [`copy_of`] gives it.
struct Original {
    page_id: String,
    first: Uuid,
    first_copy: Uuid,
    /// The original is a template, and the copy a row that is made of it.
    filling: Option<TemplateFilling>,
}

impl NewWrittenPage {
    pub fn new(page: NewPage, markdown: String) -> Self {
        Self {
            page,
            markdown: Some(markdown),
            template_id: None,
        }
    }

    pub(super) fn id(&self) -> Uuid {
        self.page.id
    }

    /// The name of the page and its title, for links to it.
    pub(super) fn title(&self) -> (String, String) {
        (self.page.id.to_string(), self.page.title.clone())
    }

    /// What a template makes on its own.
    pub fn from_template(id: Uuid, template_id: Uuid) -> Self {
        Self {
            page: NewPage::plain(id, String::new()),
            markdown: None,
            template_id: Some(template_id),
        }
    }
}

impl WrittenPage {
    pub(super) fn id(&self) -> Uuid {
        self.page.id
    }

    pub(super) fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// Creates the page. If it is there already with a text, the request was sent before.
    pub(super) async fn create(&self, connection: &mut MySqlConnection, space: &mut Space, user_id: &str) -> Result<Page> {
        let mut editor = Editor {
            connection: &mut *connection,
            space: &mut *space,
            user_id,
        };
        let page = editor.create(self.page.clone()).await?;
        if let Some(original) = &self.original {
            let name = |id: &str| copy_of(id, original.first, original.first_copy);
            if page.kind == PageKind::Database {
                editor.copy_sources(&original.page_id, &page.id, &name).await?;
            }
        }
        let Some(text) = self.text.as_ref().filter(|_| page.document_revision.is_none()) else {
            return Ok(page);
        };
        text.write(connection, space, user_id, Uuid::new_v4()).await?;
        Page::find(connection, &space.id, &page.id).await
    }

    /// Gives the copy what leads to other pages and sources, or is in properties that do. Databases have to come first.
    async fn copy_references(&self, connection: &mut MySqlConnection, space: &mut Space, user_id: &str) -> Result<()> {
        let Some(original) = &self.original else { return Ok(()) };
        let mut editor = Editor {
            connection,
            space,
            user_id,
        };
        let name = |id: &str| copy_of(id, original.first, original.first_copy);
        let id = self.page.id.to_string();
        if self.page.kind == PageKind::Database {
            return editor.copy_references(&original.page_id, &id, &name).await;
        }
        if let Some(filling) = &original.filling {
            editor.fill_from(&id, filling, &name).await?;
        } else {
            editor.copy_values(&original.page_id, &id, &name).await?;
        }
        editor.copy_embedded_views(&original.page_id, &id, &name).await
    }
}

impl Memo {
    pub async fn create(&self, user_id: &str, new: NewWrittenPage) -> Result<Page> {
        if let Some(template_id) = new.template_id {
            return self.create_from(user_id, template_id, new).await;
        }
        let page = self.written(user_id, new, &Titles::new()).await?;
        self.create_all(user_id, &[page]).await
    }

    /// Reads what somebody has written for a page. It may lead to others that are created together with it.
    pub(super) async fn written(&self, user_id: &str, new: NewWrittenPage, others: &Titles) -> Result<WrittenPage> {
        if new.template_id.is_some() {
            return Err(AppError::MemoNoTemplate);
        }
        let text = match new.markdown {
            Some(_) if new.page.kind != PageKind::Page => return Err(AppError::MemoPageHasNoText),
            Some(markdown) => {
                let mut nodes = parse(&markdown).map_err(|TooDeep| AppError::MemoDocumentTooLarge)?;
                let mut titles = self.titles(user_id, &mentioned_pages(&nodes)).await?;
                titles.extend(others.iter().map(|(id, title)| (id.clone(), title.clone())));
                find_mentions(&mut nodes, &titles);
                compose(new.page.id, nodes).await?
            }
            None => None,
        };
        Ok(WrittenPage {
            page: new.page,
            text,
            original: None,
        })
    }

    /// Copies a page with everything below it. The copy goes to the end of the same place. Links among the copied pages lead to the
    /// copies, and everything else stays as it is.
    pub async fn duplicate(&self, user_id: &str, page_id: Uuid, copy_id: Uuid) -> Result<Page> {
        let pages = self.pages_to_copy(user_id, page_id).await?;
        let written = self.copies(user_id, pages, page_id, copy_id, None).await?;
        self.create_all(user_id, &written).await
    }

    /// Makes a page of a template, with everything that is below it. A template of a source makes a row, and any other makes a page that
    /// goes where the request says.
    async fn create_from(&self, user_id: &str, template_id: Uuid, new: NewWrittenPage) -> Result<Page> {
        let pages = self.pages_to_copy(user_id, template_id).await?;
        let template = &pages[0];
        if !template.is_template || new.markdown.is_some() || new.page.kind != PageKind::Page || new.page.is_template {
            return Err(AppError::MemoNoTemplate);
        }
        let source_id = template.source_id.as_deref().map(uuid).transpose()?;
        if new.page.source_id.is_some_and(|id| Some(id) != source_id) {
            return Err(AppError::MemoNoTemplate);
        }
        let calendar = self.calendar(user_id, None).await?;
        let copy_id = new.page.id;
        let mut written = self.copies(user_id, pages, template_id, copy_id, Some(calendar)).await?;
        let row = &mut written[0];
        if !new.page.title.is_empty() {
            row.page.title = new.page.title;
        }
        row.page.icon = new.page.icon.or(row.page.icon.take());
        row.page.cover = new.page.cover.or(row.page.cover.take());
        row.page.position = new.page.position;
        row.page.is_template = false;
        if source_id.is_none() {
            row.page.parent_id = new.page.parent_id;
            // Its files would stay behind.
            let template = self.open(user_id, &template_id.to_string(), Role::Viewer).await?;
            let copy = Operation::Create { page: row.page.clone() };
            if self.owner_for(user_id, &copy).await? != template.space.user_id {
                return Err(AppError::MemoOtherSpace);
            }
        }
        if let Some(original) = &mut row.original {
            original.filling = Some(TemplateFilling {
                template_id,
                values: new.page.values,
                calendar,
            });
        }
        self.create_all(user_id, &written).await
    }

    /// Prepares copies of pages, of which the first one has all others below it. With a calendar, texts that say `today` name the day.
    async fn copies(
        &self,
        user_id: &str,
        pages: Vec<Page>,
        page_id: Uuid,
        copy_id: Uuid,
        calendar: Option<Calendar>,
    ) -> Result<Vec<WrittenPage>> {
        let copies: HashMap<_, _> = pages
            .iter()
            .map(|page| (page.id.clone(), copy_of(&page.id, page_id, copy_id)))
            .collect();
        let mut written = Vec::with_capacity(pages.len());
        for page in pages {
            let is_first = page.id == page_id.to_string();
            // The first copy stands next to the original, and the others are below it.
            let parent_id = match page.parent_id {
                Some(id) if is_first => Patch::Set(uuid(&id)?),
                Some(id) => Patch::Set(copies[&id]),
                None => Patch::Clear,
            };
            let id = copies[&page.id];
            let original = Original {
                page_id: page.id.clone(),
                first: page_id,
                first_copy: copy_id,
                filling: None,
            };
            // A row of a copied database stands in the copy of its source, and any other in the same one.
            let source_id = page.source_id.as_deref().map(|source_id| {
                if is_first {
                    uuid(source_id)
                } else {
                    Ok(copy_of(source_id, page_id, copy_id))
                }
            });
            let text = if page.document_revision.is_some() {
                let stored = self.stored(user_id, uuid(&page.id)?).await?;
                let copies = copies.clone();
                let nodes = stored.with(move |state, updates| {
                    let mut nodes = Document::load(state, updates)?.nodes();
                    redirect(&mut nodes, &copies);
                    if let Some(calendar) = calendar {
                        name_days(&mut nodes, calendar);
                    }
                    Ok(nodes)
                });
                compose(id, nodes.await?).await?
            } else {
                None
            };
            let page = NewPage {
                id,
                kind: page.kind,
                parent_id,
                position: (!is_first).then_some(page.position),
                title: page.title,
                icon: page.icon.map(|icon| icon.0),
                cover: page.cover.map(|cover| cover.0),
                style: page.style.map(|style| style.0),
                filter: page.filter.map(|filter| filter.0),
                source_id: source_id.transpose()?,
                values: ValueChanges::new(),
                is_template: page.is_template,
                is_copy: true,
            };
            written.push(WrittenPage {
                page,
                text,
                original: Some(original),
            });
        }
        Ok(written)
    }

    /// Copies the publication of another user to the default folder, as far as visitors can see it.
    pub async fn take(&self, user_id: &str, slug: &str, copy_id: Uuid) -> Result<TakenPages> {
        let pages = self.pages_to_take(slug).await?;
        if pages.len() > MAX_COPIED {
            return Err(AppError::MemoLimitReached);
        }
        let first = pages.first().map(|page| page.page.id.clone()).ok_or(AppError::MemoPageNotFound)?;
        let first = uuid(&first)?;
        let copies: HashMap<_, _> = pages
            .iter()
            .map(|page| (page.page.id.clone(), copy_of(&page.page.id, first, copy_id)))
            .collect();
        let mut missing_file_count = 0;
        let mut written = Vec::with_capacity(pages.len());
        for ForeignPage {
            page,
            parent_id,
            mut nodes,
        } in pages
        {
            missing_file_count += drop_files(&mut nodes);
            redirect(&mut nodes, &copies);
            let id = copies[&page.id];
            let cover = page.cover.map(|cover| cover.0);
            missing_file_count += usize::from(matches!(cover, Some(Cover::File { .. })));
            let copy = NewPage {
                id,
                kind: page.kind,
                parent_id: parent_id.map_or(Patch::Keep, |id| Patch::Set(copies[&id])),
                position: (id != copy_id).then_some(page.position),
                title: page.title,
                icon: page.icon.map(|icon| icon.0),
                cover: cover.filter(|cover| !matches!(cover, Cover::File { .. })),
                style: page.style.map(|style| style.0),
                filter: None,
                source_id: None,
                values: ValueChanges::new(),
                is_template: false,
                is_copy: false,
            };
            let text = compose(id, nodes).await?;
            written.push(WrittenPage {
                page: copy,
                text,
                original: None,
            });
        }
        Ok(TakenPages {
            page: self.create_all(user_id, &written).await?,
            page_count: written.len(),
            missing_file_count,
        })
    }

    /// Lists a page and what is below it. Each of them comes after the one that it is in.
    async fn pages_to_copy(&self, user_id: &str, page_id: Uuid) -> Result<Vec<Page>> {
        let opened = self.open(user_id, &page_id.to_string(), Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        let first = Page::find(&mut connection, &opened.space.id, &page_id.to_string()).await?;
        first.refuse_if_system()?;
        if first.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        let below = select_pages!(
            "page.id IN (
                WITH RECURSIVE below (id, depth) AS (
                    SELECT id, 1 FROM memo_page WHERE parent_id = ? AND trashed_at IS NULL
                    UNION ALL
                    SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                    WHERE child.trashed_at IS NULL AND below.depth < ?
                )
                SELECT id FROM below
             ) LIMIT ?",
            opened.space.id,
            first.id,
            MAX_DEPTH as u64,
            MAX_COPIED as u64
        );
        let mut below = below.fetch_all(&mut *connection).await?;
        if below.len() >= MAX_COPIED {
            return Err(AppError::MemoLimitReached);
        }
        if !opened.is_own() {
            let ids: Vec<_> = below.iter().map(|page| &*page.id).collect();
            let visible = roles(&mut connection, user_id, &ids).await?;
            below.retain(|page| visible.contains_key(&page.id));
        }
        let mut pages = vec![first];
        let mut index = 0;
        while index < pages.len() {
            let parent_id = Some(pages[index].id.clone());
            pages.extend(below.extract_if(.., |page| page.parent_id == parent_id));
            index += 1;
        }
        Ok(pages)
    }

    /// Creates pages, or none of them, and returns the first one.
    async fn create_all(&self, user_id: &str, pages: &[WrittenPage]) -> Result<Page> {
        self.space(user_id).await?;
        let first = pages.first().ok_or(AppError::MemoPageNotFound)?.page.clone();
        let owner_id = self.owner_for(user_id, &Operation::Create { page: first }).await?;
        let page = retry_locked(|| self.try_create_all(user_id, &owner_id, pages)).await??;
        for text in pages.iter().filter_map(|page| page.text.as_ref()) {
            self.projector.schedule(self.clone(), text.page_id);
        }
        if owner_id == user_id {
            return Ok(page);
        }
        let (page, _) = self.open_page(user_id, &page.id, Role::Viewer).await?;
        Ok(page)
    }

    async fn try_create_all(&self, user_id: &str, owner_id: &str, pages: &[WrittenPage]) -> sqlx::Result<Result<Page>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut first = None;
        for page in pages {
            match split(page.create(&mut transaction, &mut space, user_id).await)? {
                Ok(page) => first = first.or(Some(page)),
                Err(refusal) => return Ok(Err(refusal)),
            }
        }
        // What the copies lead to may be among them, so all of them have to be there.
        let (databases, others): (Vec<_>, Vec<_>) = pages.iter().partition(|page| page.page.kind == PageKind::Database);
        for page in databases.into_iter().chain(others) {
            if let Err(refusal) = split(page.copy_references(&mut transaction, &mut space, user_id).await)? {
                return Ok(Err(refusal));
            }
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(first.ok_or(AppError::MemoPageNotFound))
    }
}

/// Makes a new document. A text without anything in it needs none.
pub(super) async fn compose(page_id: Uuid, nodes: Vec<Node>) -> Result<Option<PageUpdate>> {
    if nodes.is_empty() {
        return Ok(None);
    }
    let schema_version = version_for(&nodes);
    let work = move || {
        let document = Document::load(&EMPTY, &[])?;
        let ((), content) = document.change(&Titles::new(), |editor, body| editor.insert(body, 0, &nodes));
        check_update(&EMPTY, &[], &content)?;
        Ok(PageUpdate {
            page_id,
            schema_version,
            content,
        })
    };
    heavy::run(Domain::Memo, Lane::Shared, work).await?.map(Some)
}

/// Writes the day or the moment where a template says `today` or `now`.
fn name_days(nodes: &mut [Node], calendar: Calendar) {
    let clock = Clock {
        zone: calendar.zone,
        now: calendar.now,
    };
    for node in nodes {
        if &*node.kind == "dateMention" {
            let moment = match node.string("from") {
                Some("today") => Some(clock.today()),
                Some("now") => Some(clock.now()),
                _ => None,
            };
            if let Some(moment) = moment {
                node.attributes.insert("from".to_owned(), json!(moment));
            }
        }
        name_days(&mut node.children, calendar);
    }
}

fn uuid(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id).map_err(|error| AppError::InternalError(error.into()))
}

/// The name of a copy. It is always the same for the same request, so that sending it again copies nothing twice.
fn copy_of(id: &str, first: Uuid, first_copy: Uuid) -> Uuid {
    if id == first.to_string() {
        return first_copy;
    }
    let digest = Sha256::digest(format!("{first_copy}/{id}"));
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}

/// Lets everything that leads to a copied page lead to the copy.
fn redirect(nodes: &mut [Node], copies: &HashMap<String, Uuid>) {
    for node in nodes {
        for name in ["pageId", "sourcePageId"] {
            if let Some(copy) = node.string(name).and_then(|id| copies.get(id)).copied() {
                node.attributes.insert(name.to_owned(), json!(copy));
            }
        }
        for mark in &mut node.marks {
            let address = mark.string("href").and_then(|address| {
                let place = address.strip_prefix(PAGE_ADDRESS)?;
                let (id, rest) = place.split_at(place.find('#').unwrap_or(place.len()));
                Some(format!("{PAGE_ADDRESS}{}{rest}", copies.get(id)?))
            });
            if let Some(address) = address {
                mark.attributes.insert("href".to_owned(), json!(address));
            }
        }
        redirect(&mut node.children, copies);
    }
}
