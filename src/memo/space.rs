use sqlx::MySqlConnection;
use uuid::Uuid;

use super::{Memo, activity::is_automated, automation::Touch, position};
use crate::{
    error::{is_duplicate, retry_locked},
    time::Timestamp,
};

/// The folder for pages that nobody has put anywhere. Clients show its name in their own language.
const DEFAULT_FOLDER: &str = "메모";

/// Everything that a user has. There is one for each, and it is made when it is first needed.
#[derive(Clone, Debug)]
pub struct Space {
    pub id: String,
    pub user_id: String,
    /// Counts the changes. Whoever changes something keeps this row locked until the end, so they become visible in this order.
    pub seq: u64,
    /// Whether others may see more or less than before this change.
    pub changes_access: bool,
    /// Whether a reminder is not as it was, so that applications have to set their own alarms again.
    pub changes_reminders: bool,
    /// Whom something of this change concerns, with what they get in their list.
    pub notifications: Vec<(String, u64)>,
    /// What has happened to rows, for those automations that wait for it.
    pub touches: Vec<Touch>,
}

/// What there is once in every space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Tags,
    Settings,
}

impl Choice {
    /// What the changes call it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tags => "tag",
            Self::Settings => "settings",
        }
    }
}

impl Space {
    pub fn new(id: String, user_id: String, seq: u64) -> Self {
        Self {
            id,
            user_id,
            seq,
            changes_access: false,
            changes_reminders: false,
            notifications: Vec::new(),
            touches: Vec::new(),
        }
    }

    /// Notes that a page has changed.
    pub async fn record(&mut self, connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<()> {
        self.record_entity(connection, "page", page_id, Some(page_id)).await
    }

    /// Notes that a source has changed, or something that belongs to it. Clients get all of it again.
    pub async fn record_source(&mut self, connection: &mut MySqlConnection, id: &str, database_id: &str) -> sqlx::Result<()> {
        self.record_entity(connection, "source", id, Some(database_id)).await
    }

    pub async fn record_view(&mut self, connection: &mut MySqlConnection, id: &str, page_id: &str) -> sqlx::Result<()> {
        self.record_entity(connection, "view", id, Some(page_id)).await
    }

    pub async fn record_schedule(&mut self, connection: &mut MySqlConnection, id: &str, page_id: &str) -> sqlx::Result<()> {
        self.changes_reminders = true;
        self.record_entity(connection, "schedule", id, Some(page_id)).await
    }

    /// Notes that something does not happen anymore. What was to happen to a page that is gone is not noted.
    pub async fn record_deleted_schedule(&mut self, connection: &mut MySqlConnection, id: &str) -> sqlx::Result<()> {
        self.changes_reminders = true;
        self.record_deleted(connection, "schedule", id).await
    }

    /// Notes that the reminders of what was deleted together with something ring no more, or ring again. They are still there as they were.
    pub async fn note_reminders_with(&mut self, connection: &mut MySqlConnection, root_id: &str) -> sqlx::Result<()> {
        let are_there = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM memo_schedule JOIN memo_page AS page ON page.id = memo_schedule.page_id WHERE page.trash_root_id = ?
               ) AS "are_there!: bool""#,
            root_id
        );
        self.changes_reminders |= are_there.fetch_one(connection).await?;
        Ok(())
    }

    /// Notes that a source is gone for good. Those of a database that is gone are not noted.
    pub async fn record_deleted_source(&mut self, connection: &mut MySqlConnection, id: &str) -> sqlx::Result<()> {
        self.record_deleted(connection, "source", id).await
    }

    /// Notes that a view is gone for good. Those of a page or a source that is gone are not noted.
    pub async fn record_deleted_view(&mut self, connection: &mut MySqlConnection, id: &str) -> sqlx::Result<()> {
        self.record_deleted(connection, "view", id).await
    }

    async fn record_deleted(&mut self, connection: &mut MySqlConnection, entity: &str, id: &str) -> sqlx::Result<()> {
        self.record_entity(connection, entity, id, None).await?;
        sqlx::query!(
            "UPDATE memo_change SET is_deleted = TRUE WHERE space_id = ? AND entity = ? AND entity_id = ?",
            self.id,
            entity,
            id
        )
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Notes that the tags or the settings have changed. Clients get all of them again.
    pub async fn record_choice(&mut self, connection: &mut MySqlConnection, choice: Choice) -> sqlx::Result<()> {
        let id = self.id.clone();
        self.record_entity(connection, choice.name(), &id, None).await
    }

    async fn record_entity(&mut self, connection: &mut MySqlConnection, entity: &str, id: &str, page_id: Option<&str>) -> sqlx::Result<()> {
        self.seq += 1;
        let now = Timestamp::now();
        sqlx::query!(
            "
            INSERT INTO memo_change (space_id, entity, entity_id, seq, page_id, changed_at) VALUES (?, ?, ?, ?, ?, ?) AS new
            ON DUPLICATE KEY UPDATE seq = new.seq, page_id = new.page_id, is_deleted = FALSE, changed_at = new.changed_at
            ",
            self.id,
            entity,
            id,
            self.seq,
            page_id,
            now
        )
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Notes that others may see more or less than before. They read everything again that they may see.
    pub async fn record_access(&mut self, connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<()> {
        self.record(connection, page_id).await?;
        sqlx::query!("UPDATE memo_space SET forgotten_seq = ? WHERE id = ?", self.seq, self.id)
            .execute(connection)
            .await?;
        self.changes_access = true;
        Ok(())
    }

    /// Stores how far the changes were counted.
    pub async fn save(&self, connection: &mut MySqlConnection) -> sqlx::Result<()> {
        sqlx::query!("UPDATE memo_space SET seq = ? WHERE id = ?", self.seq, self.id)
            .execute(connection)
            .await?;
        Ok(())
    }

    /// Like [`Self::lock`], for work that nobody has asked for. Finds nothing when the page is gone.
    pub async fn lock_of_page(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Option<Self>> {
        sqlx::query!(
            "SELECT id, user_id, seq FROM memo_space WHERE id = (SELECT space_id FROM memo_page WHERE id = ?) FOR UPDATE",
            page_id
        )
        .map(|row| Self::new(row.id, row.user_id, row.seq))
        .fetch_optional(connection)
        .await
    }

    /// Finds the space of a user for a change, and lets no other change begin before this one is over.
    pub async fn lock(connection: &mut MySqlConnection, user_id: &str) -> sqlx::Result<Self> {
        sqlx::query!("SELECT id, user_id, seq FROM memo_space WHERE user_id = ? FOR UPDATE", user_id)
            .map(|row| Self::new(row.id, row.user_id, row.seq))
            .fetch_one(connection)
            .await
    }
}

impl Memo {
    /// Tells the devices that a space has changed, those of its owner and those of everybody who may see something in it.
    pub(super) fn tell(&self, space: &Space) {
        self.live.changed(&space.user_id, space.seq);
        if space.changes_access {
            self.live.restart_guests(&space.user_id);
        }
        if space.changes_reminders {
            self.nudge(&space.user_id, space.seq);
        }
        self.tell_of(&space.notifications);
        if !is_automated() {
            self.watch.note(self, &space.touches);
        }
    }

    /// Finds the space of a user, or makes it with the folder that every space has.
    pub(super) async fn space(&self, user_id: &str) -> sqlx::Result<Space> {
        if let Some(space) = self.find_space(user_id).await? {
            return Ok(space);
        }
        match retry_locked(|| self.create_space(user_id)).await {
            // Another request of the same user was faster.
            Err(error) if !is_duplicate(&error) => return Err(error),
            _ => {}
        }
        self.find_space(user_id).await?.ok_or(sqlx::Error::RowNotFound)
    }

    async fn find_space(&self, user_id: &str) -> sqlx::Result<Option<Space>> {
        sqlx::query!("SELECT id, user_id, seq FROM memo_space WHERE user_id = ?", user_id)
            .map(|row| Space::new(row.id, row.user_id, row.seq))
            .fetch_optional(&self.database)
            .await
    }

    async fn create_space(&self, user_id: &str) -> sqlx::Result<()> {
        let mut space = Space::new(Uuid::new_v4().to_string(), user_id.to_owned(), 0);
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "INSERT INTO memo_space (id, user_id, settings) VALUES (?, ?, '{}')",
            space.id,
            user_id
        )
        .execute(&mut *transaction)
        .await?;
        let folder_id = Uuid::new_v4().to_string();
        sqlx::query!(
            "INSERT INTO memo_page (id, space_id, kind, system_name, position, title, created_by, updated_by)
             VALUES (?, ?, 'folder', 'notes', ?, ?, ?, ?)",
            folder_id,
            space.id,
            position::after(None),
            DEFAULT_FOLDER,
            user_id,
            user_id
        )
        .execute(&mut *transaction)
        .await?;
        space.record(&mut transaction, &folder_id).await?;
        space.save(&mut transaction).await?;
        transaction.commit().await
    }
}
