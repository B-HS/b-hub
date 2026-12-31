use garde::Validate;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, MAX_PAGES, access,
    activity::{self, ActivityKind},
    filter::Filter,
    origin::refuse_unless_admin,
    page::{NewPage, Page, PageChanges, PageKind, SystemName, is_place, select_pages},
    position, search,
    sharing::members_of,
    source::{NewSource, Source},
    space::Space,
};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    time::Timestamp,
};

/// Where a page goes. What is left out stays as it is.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Destination {
    /// `null` stands for the top.
    #[serde(default)]
    parent_id: Patch<Uuid>,
    /// Makes the page a row of a source.
    source_id: Option<Uuid>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

impl Destination {
    pub fn parent_id(&self) -> Option<Uuid> {
        self.parent_id.value().copied()
    }

    pub fn source_id(&self) -> Option<Uuid> {
        self.source_id
    }

    pub fn is_to_top(&self) -> bool {
        matches!(self.parent_id, Patch::Clear)
    }
}

/// Changes the tree of one space. Nobody else changes it in the meantime, so what was checked stays true.
pub struct Editor<'a> {
    pub connection: &'a mut MySqlConnection,
    pub space: &'a mut Space,
    /// Who changes it. That may be somebody else than the user whose space it is.
    pub user_id: &'a str,
}

impl Editor<'_> {
    /// Creates a page. If it is there already, the request was sent before and the page stays as it is.
    pub async fn create(&mut self, mut new: NewPage) -> Result<Page> {
        let id = new.id.to_string();
        let owner = sqlx::query_scalar!("SELECT space_id FROM memo_page WHERE id = ?", id)
            .fetch_optional(&mut *self.connection)
            .await?;
        if let Some(space_id) = owner {
            return if space_id == self.space.id {
                self.find(&id).await
            } else {
                Err(AppError::MemoIdTaken)
            };
        }
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_page WHERE space_id = ?", self.space.id)
            .fetch_one(&mut *self.connection)
            .await?;
        if count >= MAX_PAGES {
            return Err(AppError::MemoLimitReached);
        }

        // Nobody else may see where somebody was, not even whose space it is.
        let origin = new.origin.take().filter(|_| self.user_id == self.space.user_id);
        if origin.is_some() {
            refuse_unless_admin(self.connection, self.user_id).await?;
        }
        if (new.kind == PageKind::SmartFolder) != new.filter.is_some() {
            return Err(AppError::MemoNoSmartFolder);
        }
        if new.is_template && new.kind != PageKind::Page {
            return Err(AppError::MemoNoTemplate);
        }
        let source = self.source_for(&new).await?;
        let parent_id = match (&source, new.parent_id, new.kind) {
            (Some(source), ..) => Some(source.database_id.clone()),
            (None, Patch::Set(parent_id), _) => {
                let parent = self.find(&parent_id.to_string()).await?;
                if parent.kind == PageKind::SmartFolder {
                    return Err(AppError::MemoSmartFolderIsNoPlace);
                }
                // The folder may have been deleted on another device while this one was offline. What was written must not get lost.
                Some(if parent.is_in_trash() || parent.kind == PageKind::Database {
                    self.default_folder().await?
                } else {
                    parent.id
                })
            }
            (None, Patch::Keep, PageKind::Page) => Some(self.default_folder().await?),
            (None, Patch::Keep, PageKind::Folder | PageKind::SmartFolder | PageKind::Database) | (None, Patch::Clear, _) => None,
        };
        if let Some(parent_id) = &parent_id
            && way_up(self.connection, parent_id).await?.len() >= MAX_DEPTH
        {
            return Err(AppError::MemoTreeTooDeep);
        }
        let position = match new.position {
            Some(position) => position,
            None => self.end_of(parent_id.as_deref()).await?,
        };
        sqlx::query!(
            "INSERT INTO memo_page (id, space_id, parent_id, kind, is_template, position, title, icon, cover, style, filter, origin, created_by, updated_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            self.space.id,
            parent_id,
            new.kind,
            new.is_template,
            position,
            new.title,
            new.icon.map(Json),
            new.cover.map(Json),
            new.style.map(Json),
            new.filter.map(Json),
            origin.map(Json),
            self.user_id,
            self.user_id
        )
        .execute(&mut *self.connection)
        .await?;
        search::write_title(self.connection, &id, &new.title).await?;
        if let Some(source) = source {
            self.enter(&id, &source, new.is_template).await?;
            if !new.is_copy {
                self.fill(&id, &source, new.values).await?;
            }
        }
        if new.kind == PageKind::Database && !new.is_copy {
            self.add_source(&id, NewSource::first()).await?;
        }
        self.note(&id, ActivityKind::Created, None).await?;
        self.record(&id).await
    }

    /// Finds the source that a new page is a row of. If it was deleted meanwhile, the page is none.
    async fn source_for(&mut self, new: &NewPage) -> Result<Option<Source>> {
        let source = match (new.source_id, &new.parent_id) {
            (Some(id), _) => self.open_source(&id.to_string()).await?,
            (None, Patch::Set(parent_id)) => {
                let parent = self.find(&parent_id.to_string()).await?;
                if parent.kind != PageKind::Database || parent.is_in_trash() {
                    return Ok(None);
                }
                self.first_source(&parent.id).await?
            }
            (None, Patch::Keep | Patch::Clear) => None,
        };
        if source.is_some() && new.kind != PageKind::Page {
            return Err(AppError::MemoRowsArePages);
        }
        Ok(source)
    }

    pub async fn update(&mut self, id: Uuid, changes: PageChanges) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        if !changes.origin.is_keep() && self.user_id != self.space.user_id {
            return Err(AppError::MemoNotAllowed);
        }
        if changes.origin.value().is_some() {
            refuse_unless_admin(self.connection, self.user_id).await?;
        }
        let Some(changed) = page.changed(changes, self.user_id)? else {
            return Ok(page);
        };
        if let Some(owner_id) = changed.owner_id.as_ref().filter(|_| changed.owner_id != page.owner_id) {
            let is_near = owner_id == self.user_id || *owner_id == self.space.user_id;
            if !is_near && !members_of(self.connection, &page.id).await?.contains(owner_id) {
                return Err(AppError::MemoMemberNotFound);
            }
        }
        sqlx::query!(
            "UPDATE memo_page SET title = ?, icon = ?, cover = ?, style = ?, filter = ?, is_pinned = ?, is_read_only = ?,
                                  is_template = ?, owner_id = ?, verification = ?, origin = ?, updated_at = ?, updated_by = ?, revision = revision + 1
             WHERE id = ?",
            changed.title,
            changed.icon,
            changed.cover,
            changed.style,
            changed.filter,
            changed.is_pinned,
            changed.is_read_only,
            changed.is_template,
            changed.owner_id,
            changed.verification,
            changed.origin,
            changed.updated_at,
            self.user_id,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        if changed.title != page.title {
            search::write_title(self.connection, &page.id, &changed.title).await?;
            let details = json!({ "from": page.title, "to": changed.title });
            self.note(&page.id, ActivityKind::Renamed, Some(details)).await?;
            if let Some(source_id) = page.source_id.as_deref().filter(|_| !page.is_template) {
                self.touch_title(&page.id, source_id, page.title.clone()).await?;
            }
        }
        self.record(&page.id).await
    }

    /// Lets a smart folder show something else.
    pub async fn change_filter(&mut self, id: &str, filter: &Filter) -> Result<()> {
        sqlx::query!(
            "UPDATE memo_page SET filter = ?, revision = revision + 1 WHERE id = ? AND space_id = ?",
            Json(filter),
            id,
            self.space.id
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(self.space.record(self.connection, id).await?)
    }

    /// Lets a folder show the pages with some tag from now on. What is in it goes to the default folder.
    pub async fn make_smart(&mut self, id: Uuid, filter: &Filter) -> Result<Page> {
        let folder = self.find(&id.to_string()).await?;
        folder.refuse_if_system()?;
        if folder.kind != PageKind::Folder {
            return Err(AppError::MemoNoFolder);
        }
        let below = select_pages!("page.parent_id = ? ORDER BY page.position, page.id", self.space.id, folder.id);
        let below = below.fetch_all(&mut *self.connection).await?;
        if below.iter().any(|page| page.kind != PageKind::Page) {
            return Err(AppError::MemoFolderHasFolders);
        }
        let notes = self.default_folder().await?;
        for page in below {
            let position = self.end_of(Some(&notes)).await?;
            sqlx::query!(
                "UPDATE memo_page SET parent_id = ?, position = ?, revision = revision + 1 WHERE id = ?",
                notes,
                position,
                page.id
            )
            .execute(&mut *self.connection)
            .await?;
            self.space.record(self.connection, &page.id).await?;
        }
        sqlx::query!("UPDATE memo_page SET kind = 'smart_folder' WHERE id = ?", folder.id)
            .execute(&mut *self.connection)
            .await?;
        self.change_filter(&folder.id, filter).await?;
        self.find(&folder.id).await
    }

    /// Puts a page among the favorites of the user, or takes it away from them.
    pub async fn set_favorite(&mut self, id: Uuid, position: Option<String>) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        // The page has what its owner has chosen.
        if page.favorite_position == position && self.user_id == self.space.user_id {
            return Ok(page);
        }
        sqlx::query!(
            "INSERT INTO memo_page_state (user_id, page_id, favorite_position) VALUES (?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE favorite_position = new.favorite_position",
            self.user_id,
            page.id,
            position
        )
        .execute(&mut *self.connection)
        .await?;
        self.record(&page.id).await
    }

    /// Finds a folder that the hub makes itself, or makes it.
    pub async fn system_folder(&mut self, name: SystemName, title: &str) -> Result<String> {
        let folder = select_pages!("page.system_name = ?", self.space.id, name);
        if let Some(folder) = folder.fetch_optional(&mut *self.connection).await? {
            return Ok(folder.id);
        }
        let id = Uuid::new_v4().to_string();
        let position = self.end_of(None).await?;
        sqlx::query!(
            "INSERT INTO memo_page (id, space_id, kind, system_name, position, title, created_by, updated_by)
             VALUES (?, ?, 'folder', ?, ?, ?, ?, ?)",
            id,
            self.space.id,
            name,
            position,
            title,
            self.user_id,
            self.user_id
        )
        .execute(&mut *self.connection)
        .await?;
        self.space.record(self.connection, &id).await?;
        Ok(id)
    }

    /// Moves a page with everything below it, or only changes its place among its neighbors.
    pub async fn relocate(&mut self, id: Uuid, destination: Destination) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        page.refuse_if_system()?;
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        let source = match (destination.source_id, destination.parent_id) {
            (Some(id), _) => {
                let source = self.open_source(&id.to_string()).await?;
                Some(source.ok_or(AppError::MemoSourceNotFound)?)
            }
            (None, Patch::Set(parent_id)) if page.parent_id != Some(parent_id.to_string()) => {
                self.first_source(&parent_id.to_string()).await?
            }
            (None, _) => None,
        };
        let parent_id = match (&source, destination.parent_id) {
            (Some(source), _) => {
                let database_id = Uuid::parse_str(&source.database_id).unwrap_or_default();
                Some(self.check_parent(&page, database_id).await?)
            }
            (None, Patch::Keep) => page.parent_id.clone(),
            (None, Patch::Clear) => None,
            (None, Patch::Set(parent_id)) => Some(self.check_parent(&page, parent_id).await?),
        };
        let changes_source = source.as_ref().is_some_and(|source| page.source_id.as_ref() != Some(&source.id));
        let leaves_source = source.is_none() && page.source_id.is_some() && parent_id != page.parent_id;
        let position = match destination.position {
            Some(position) => position,
            None if parent_id == page.parent_id && !changes_source => return Ok(page),
            None => self.end_of(parent_id.as_deref()).await?,
        };
        let changes_place = parent_id != page.parent_id;
        let seen_through = if changes_place {
            access::sources(self.connection, &page.id).await?
        } else {
            Vec::new()
        };
        sqlx::query!(
            "UPDATE memo_page SET parent_id = ?, position = ?, revision = revision + 1 WHERE id = ?",
            parent_id,
            position,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        if changes_place && access::sources(self.connection, &page.id).await? != seen_through {
            self.space.record_access(self.connection, &page.id).await?;
        }
        if let Some(source) = source.filter(|_| changes_source) {
            if page.kind != PageKind::Page {
                return Err(AppError::MemoRowsArePages);
            }
            self.change_source_of(&page, &source).await?;
        } else if leaves_source {
            self.leave(&page.id).await?;
        }
        if changes_place {
            let details = json!({ "from": page.parent_id, "to": parent_id });
            self.note(&page.id, ActivityKind::Moved, Some(details)).await?;
        }
        self.record(&page.id).await
    }

    /// Puts a page into the trash with everything below it that is not there yet.
    pub async fn trash(&mut self, id: Uuid) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        page.refuse_if_system()?;
        if page.is_in_trash() {
            return Ok(page);
        }
        let now = Timestamp::now();
        sqlx::query!(
            "
            WITH RECURSIVE below (id, depth) AS (
                SELECT id, 1 FROM memo_page WHERE id = ?
                UNION ALL
                SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                WHERE child.trashed_at IS NULL AND below.depth < ?
            )
            UPDATE memo_page JOIN below ON below.id = memo_page.id
            SET trashed_at = ?, trashed_by = ?, trash_root_id = ?, revision = revision + 1
            ",
            page.id,
            MAX_DEPTH as u64,
            now,
            self.user_id,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        // Whoever takes something out of the trash decides again whether others may see it.
        sqlx::query!(
            "DELETE publication FROM memo_publication AS publication JOIN memo_page AS page ON page.id = publication.page_id
             WHERE page.trash_root_id = ?",
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        self.record_deleted_with(&page.id, &page.id).await?;
        self.space.note_reminders_with(self.connection, &page.id).await?;
        self.note(&page.id, ActivityKind::Trashed, None).await?;
        self.find(&page.id).await
    }

    /// Takes a page out of the trash with what was deleted together with it. If its place is gone, it goes to the default folder.
    pub async fn restore(&mut self, id: Uuid) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        let Some(root_id) = page.trash_root_id.as_deref() else {
            return Ok(page);
        };
        let is_place_left = match page.parent_id.as_deref() {
            None => true,
            Some(parent_id) => match self.find(parent_id).await {
                Ok(parent) if !parent.is_in_trash() => match page.source_id.as_deref() {
                    Some(source_id) => self.open_source(source_id).await?.is_some(),
                    None => true,
                },
                Ok(_) | Err(AppError::MemoPageNotFound) => false,
                Err(error) => return Err(error),
            },
        };
        if !is_place_left {
            let folder_id = self.default_folder().await?;
            let position = self.end_of(Some(&folder_id)).await?;
            sqlx::query!(
                "UPDATE memo_page SET parent_id = ?, position = ? WHERE id = ?",
                folder_id,
                position,
                page.id
            )
            .execute(&mut *self.connection)
            .await?;
            self.leave(&page.id).await?;
        }
        // These are found by what the next statement takes away.
        self.record_deleted_with(&page.id, root_id).await?;
        self.space.note_reminders_with(self.connection, root_id).await?;
        sqlx::query!(
            "
            WITH RECURSIVE below (id, depth) AS (
                SELECT id, 1 FROM memo_page WHERE id = ?
                UNION ALL
                SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                WHERE child.trash_root_id = ? AND below.depth < ?
            )
            UPDATE memo_page JOIN below ON below.id = memo_page.id
            SET trashed_at = NULL, trashed_by = NULL, trash_root_id = NULL, revision = revision + 1
            ",
            page.id,
            root_id,
            MAX_DEPTH as u64
        )
        .execute(&mut *self.connection)
        .await?;
        self.note(&page.id, ActivityKind::Restored, None).await?;
        self.find(&page.id).await
    }

    /// Puts a page into the archive with everything below it, or takes out what went there together with it.
    pub async fn archive(&mut self, id: Uuid, is_archived: bool) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        page.refuse_if_system()?;
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if page.archived_at.is_some() == is_archived {
            return Ok(page);
        }
        let ids = sqlx::query_scalar!(
            r#"WITH RECURSIVE below (id, depth) AS (
                SELECT id, 1 FROM memo_page WHERE id = ?
                UNION ALL
                SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                WHERE child.trashed_at IS NULL AND child.archived_at <=> ? AND below.depth < ?
            )
            SELECT id AS "id!" FROM below"#,
            page.id,
            page.archived_at,
            MAX_DEPTH as u64
        )
        .fetch_all(&mut *self.connection)
        .await?;
        let time = is_archived.then(Timestamp::now);
        for id in &ids {
            sqlx::query!(
                "UPDATE memo_page SET archived_at = ?, revision = revision + 1 WHERE id = ?",
                time,
                id
            )
            .execute(&mut *self.connection)
            .await?;
            self.space.record(self.connection, id).await?;
        }
        let kind = if is_archived {
            ActivityKind::Archived
        } else {
            ActivityKind::Unarchived
        };
        self.note(&page.id, kind, None).await?;
        self.find(&page.id).await
    }

    pub(super) async fn note(&mut self, id: &str, kind: ActivityKind, details: Option<Value>) -> sqlx::Result<()> {
        activity::note(self.connection, self.user_id, id, kind, details).await
    }

    pub(super) async fn find(&mut self, id: &str) -> Result<Page> {
        Page::find(self.connection, &self.space.id, id).await
    }

    pub(super) async fn record(&mut self, id: &str) -> Result<Page> {
        self.space.record(self.connection, id).await?;
        self.find(id).await
    }

    /// Notes that a page has changed, and what is below it and was deleted together with something.
    async fn record_deleted_with(&mut self, id: &str, root_id: &str) -> sqlx::Result<()> {
        let now = Timestamp::now();
        sqlx::query!(
            "
            INSERT INTO memo_change (space_id, entity, entity_id, seq, page_id, changed_at)
            WITH RECURSIVE below (id, depth) AS (
                SELECT id, 1 FROM memo_page WHERE id = ?
                UNION ALL
                SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                WHERE child.trash_root_id = ? AND below.depth < ?
            )
            SELECT * FROM (
                SELECT ? AS space_id, 'page' AS entity, id AS entity_id, ? + ROW_NUMBER() OVER (ORDER BY depth, id) AS seq, id AS page_id,
                       ? AS changed_at
                FROM below
            ) AS new
            ON DUPLICATE KEY UPDATE seq = new.seq, is_deleted = FALSE, changed_at = new.changed_at
            ",
            id,
            root_id,
            MAX_DEPTH as u64,
            self.space.id,
            self.space.seq,
            now
        )
        .execute(&mut *self.connection)
        .await?;
        self.space.seq = sqlx::query_scalar!(
            r#"SELECT MAX(seq) AS "seq!: u64" FROM memo_change WHERE space_id = ?"#,
            self.space.id
        )
        .fetch_one(&mut *self.connection)
        .await?;
        Ok(())
    }

    /// Makes a page the row of another source than before.
    async fn change_source_of(&mut self, page: &Page, source: &Source) -> Result<()> {
        let old = match page.source_id.as_deref() {
            Some(id) => self.open_source(id).await?,
            None => None,
        };
        let values = self.values(&page.id).await?;
        self.enter(&page.id, source, page.is_template).await?;
        if let Some(old) = old {
            self.take_over(&page.id, &old, values, source).await?;
        }
        Ok(())
    }

    async fn default_folder(&mut self) -> Result<String> {
        let folder = select_pages!("page.system_name = 'notes'", self.space.id)
            .fetch_one(&mut *self.connection)
            .await?;
        Ok(folder.id)
    }

    /// Makes sure that a page may go below another one, and names that.
    async fn check_parent(&mut self, page: &Page, parent_id: Uuid) -> Result<String> {
        let parent = self.find(&parent_id.to_string()).await?;
        if parent.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if parent.kind == PageKind::SmartFolder {
            return Err(AppError::MemoSmartFolderIsNoPlace);
        }
        let way = way_up(self.connection, &parent.id).await?;
        if way.contains(&page.id) {
            return Err(AppError::MemoTreeCycle);
        }
        if way.len() + self.height(&page.id).await? > MAX_DEPTH {
            return Err(AppError::MemoTreeTooDeep);
        }
        Ok(parent.id)
    }

    /// How many levels a page takes up with everything below it, also what is in the trash.
    async fn height(&mut self, id: &str) -> sqlx::Result<usize> {
        let height = sqlx::query_scalar!(
            r#"
            WITH RECURSIVE below (id, depth) AS (
                SELECT id, 1 FROM memo_page WHERE id = ?
                UNION ALL
                SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id
                WHERE below.depth <= ?
            )
            SELECT COUNT(DISTINCT depth) FROM below
            "#,
            id,
            MAX_DEPTH as u64
        )
        .fetch_one(&mut *self.connection)
        .await?;
        Ok(usize::try_from(height).unwrap_or(usize::MAX))
    }

    /// The position after everything that is directly below a page.
    async fn end_of(&mut self, parent_id: Option<&str>) -> sqlx::Result<String> {
        let last = sqlx::query_scalar!(
            "SELECT position FROM memo_page WHERE space_id = ? AND parent_id <=> ? ORDER BY position DESC LIMIT 1",
            self.space.id,
            parent_id
        )
        .fetch_optional(&mut *self.connection)
        .await?;
        Ok(position::after(last.as_deref()))
    }
}

/// The pages from one of them to the top, beginning with itself.
pub(super) async fn way_up(connection: &mut MySqlConnection, id: &str) -> sqlx::Result<Vec<String>> {
    sqlx::query_scalar!(
        r#"
        WITH RECURSIVE way (id, parent_id, depth) AS (
            SELECT id, parent_id, 1 FROM memo_page WHERE id = ?
            UNION ALL
            SELECT parent.id, parent.parent_id, way.depth + 1 FROM memo_page AS parent JOIN way ON parent.id = way.parent_id
            WHERE way.depth <= ?
        )
        SELECT id AS "id!" FROM way ORDER BY depth
        "#,
        id,
        MAX_DEPTH as u64
    )
    .fetch_all(connection)
    .await
}
