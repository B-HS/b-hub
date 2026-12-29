use garde::Validate;
use serde::Deserialize;
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, MAX_PAGES,
    page::{NewPage, Page, PageChanges, PageKind, is_place, select_pages},
    position,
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
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

/// Changes the tree of one space. Nobody else changes it in the meantime, so what was checked stays true.
pub struct Editor<'a> {
    pub connection: &'a mut MySqlConnection,
    pub space: &'a mut Space,
    pub user_id: &'a str,
}

impl Editor<'_> {
    /// Creates a page. If it is there already, the request was sent before and the page stays as it is.
    pub async fn create(&mut self, new: NewPage) -> Result<Page> {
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

        let parent_id = match (new.parent_id, new.kind) {
            (Patch::Set(parent_id), _) => {
                let parent = self.find(&parent_id.to_string()).await?;
                // The folder may have been deleted on another device while this one was offline. What was written must not get lost.
                Some(if parent.is_in_trash() {
                    self.default_folder().await?
                } else {
                    parent.id
                })
            }
            (Patch::Keep, PageKind::Page) => Some(self.default_folder().await?),
            (Patch::Keep, PageKind::Folder) | (Patch::Clear, _) => None,
        };
        if self.way_up(parent_id.as_deref()).await?.len() >= MAX_DEPTH {
            return Err(AppError::MemoTreeTooDeep);
        }
        let position = match new.position {
            Some(position) => position,
            None => self.end_of(parent_id.as_deref()).await?,
        };
        sqlx::query!(
            "INSERT INTO memo_page (id, space_id, parent_id, kind, position, title, icon, created_by, updated_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            self.space.id,
            parent_id,
            new.kind,
            position,
            new.title,
            new.icon.map(Json),
            self.user_id,
            self.user_id
        )
        .execute(&mut *self.connection)
        .await?;
        self.record(&id).await
    }

    pub async fn update(&mut self, id: Uuid, changes: PageChanges) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        let Some(changed) = page.changed(changes)? else {
            return Ok(page);
        };
        sqlx::query!(
            "UPDATE memo_page SET title = ?, icon = ?, is_pinned = ?, is_read_only = ?, updated_at = ?, updated_by = ?, revision = revision + 1
             WHERE id = ?",
            changed.title,
            changed.icon,
            changed.is_pinned,
            changed.is_read_only,
            changed.updated_at,
            self.user_id,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        self.record(&page.id).await
    }

    /// Moves a page with everything below it, or only changes its place among its neighbors.
    pub async fn relocate(&mut self, id: Uuid, destination: Destination) -> Result<Page> {
        let page = self.find(&id.to_string()).await?;
        page.refuse_if_system()?;
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        let parent_id = match destination.parent_id {
            Patch::Keep => page.parent_id.clone(),
            Patch::Clear => None,
            Patch::Set(parent_id) => Some(self.check_parent(&page, parent_id).await?),
        };
        let position = match destination.position {
            Some(position) => position,
            None if parent_id == page.parent_id => return Ok(page),
            None => self.end_of(parent_id.as_deref()).await?,
        };
        sqlx::query!(
            "UPDATE memo_page SET parent_id = ?, position = ?, revision = revision + 1 WHERE id = ?",
            parent_id,
            position,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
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
        self.record_deleted_with(&page.id, &page.id).await?;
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
                Ok(parent) => !parent.is_in_trash(),
                Err(AppError::MemoPageNotFound) => false,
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
        }
        // These are found by what the next statement takes away.
        self.record_deleted_with(&page.id, root_id).await?;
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
        self.find(&page.id).await
    }

    async fn find(&mut self, id: &str) -> Result<Page> {
        Page::find(self.connection, &self.space.id, id).await
    }

    async fn record(&mut self, id: &str) -> Result<Page> {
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
        let way = self.way_up(Some(&parent.id)).await?;
        if way.contains(&page.id) {
            return Err(AppError::MemoTreeCycle);
        }
        if way.len() + self.height(&page.id).await? > MAX_DEPTH {
            return Err(AppError::MemoTreeTooDeep);
        }
        Ok(parent.id)
    }

    /// The pages from one of them to the top, beginning with itself.
    async fn way_up(&mut self, id: Option<&str>) -> sqlx::Result<Vec<String>> {
        let Some(id) = id else {
            return Ok(Vec::new());
        };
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
        .fetch_all(&mut *self.connection)
        .await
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
