//! Databases. One is a page of its own kind that holds sources. A source has properties, and its rows are pages below the database.

mod calculate;
mod chart;
mod convert;
mod csv;
mod form;
mod property;
mod public;
mod query;
mod relation;
mod row;
mod settings;
mod table;
mod task;
mod value;
mod view;

use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    access::Role,
    mutation::split,
    page::{Icon, Page, PageKind, is_place},
    position,
    space::Space,
    tree::Editor,
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::Patch,
    time::Timestamp,
};

pub use calculate::{FormulaCheck, FormulaDraft};
pub use convert::{Conversion, NewType};
pub use csv::{CsvImport, CsvReceipt};
pub use form::{NewAnswers, OpenForm, Thanks};
pub use property::{Held, NewOption, NewProperty, OptionChanges, Property, PropertyChanges, PropertyType, StatusGroup};
pub use public::{Exhibition, PublicRow, PublicSource, PublicView, exhibit, exhibit_row, public_properties};
pub use query::{RowQuery, RowsFound, VisitorQuery};
pub use relation::{RelatedPages, RelationChange};
pub use row::{Row, RowChanges, TemplateFilling};
pub use settings::SourceSettings;
pub use table::NewTable;
pub use task::TaskList;
pub use value::{DateValue, Made, Moment, Value, ValueChanges, Values, Verification, files_of, values_of};
pub use view::{NewView, View, ViewChange, ViewChanges, ViewPreference, changed_views};

const MAX_SOURCES: usize = 20;
/// How many rows a source has, without those in the trash.
const MAX_ROWS: i64 = 20_000;
const MAX_TITLE_CHARS: usize = 255;
const MAX_DESCRIPTION_CHARS: usize = 2000;
/// How long a deleted property can be brought back.
const DELETED_KEPT: TimeDelta = TimeDelta::days(90);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    pub database_id: String,
    pub title: String,
    pub icon: Option<Json<Icon>>,
    pub description: Option<String>,
    pub position: String,
    pub settings: Json<SourceSettings>,
    /// Its rows are in the trash as well, and come back with it.
    pub trashed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// In their order, with those that can still be brought back.
    pub properties: Vec<property::Property>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewSource {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    #[serde(default)]
    title: String,
    #[garde(dive)]
    icon: Option<Icon>,
    #[garde(inner(length(chars, max = MAX_DESCRIPTION_CHARS)))]
    description: Option<String>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

impl NewSource {
    /// The one that every database begins with.
    pub fn first() -> Self {
        Self::named(Uuid::new_v4())
    }

    pub fn named(id: Uuid) -> Self {
        Self {
            id,
            title: String::new(),
            icon: None,
            description: None,
            position: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SourceChanges {
    #[garde(inner(length(chars, max = MAX_TITLE_CHARS)))]
    title: Option<String>,
    #[garde(dive)]
    #[serde(default)]
    icon: Patch<Icon>,
    #[garde(inner(length(chars, max = MAX_DESCRIPTION_CHARS)))]
    #[serde(default)]
    description: Patch<String>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
    #[garde(dive)]
    settings: Option<SourceSettings>,
}

/// Another database for a source.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SourceMove {
    database_id: Uuid,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

/// Everything about a database at once.
#[derive(Debug, Serialize)]
pub struct Database {
    page: Page,
    /// Those in the trash are at the end.
    sources: Vec<Source>,
    views: Vec<View>,
}

/// A change to how a database is made. Only its lock keeps users from these, and never from writing into the rows.
#[derive(Clone, Debug)]
pub enum StructureChange {
    AddSource(Uuid, NewSource),
    ChangeSource(Uuid, SourceChanges),
    MoveSource(Uuid, SourceMove),
    TrashSource(Uuid),
    RestoreSource(Uuid),
    AddProperty(Uuid, NewProperty),
    ChangeProperty(Uuid, PropertyChanges),
    /// Reads what the rows have as another type.
    ConvertProperty(Uuid, NewType),
    DeleteProperty(Uuid),
    RestoreProperty(Uuid),
    DuplicateProperty(Uuid, Uuid),
    AddOption(Uuid, NewOption),
    ChangeOption(Uuid, OptionChanges),
    DeleteOption(Uuid),
}

impl StructureChange {
    /// What it changes.
    fn id(&self) -> Uuid {
        match self {
            Self::AddSource(id, _)
            | Self::ChangeSource(id, _)
            | Self::MoveSource(id, _)
            | Self::TrashSource(id)
            | Self::RestoreSource(id)
            | Self::AddProperty(id, _)
            | Self::ChangeProperty(id, _)
            | Self::ConvertProperty(id, _)
            | Self::DeleteProperty(id)
            | Self::RestoreProperty(id)
            | Self::DuplicateProperty(id, _)
            | Self::AddOption(id, _)
            | Self::ChangeOption(id, _)
            | Self::DeleteOption(id) => *id,
        }
    }
}

macro_rules! select_sources {
    ($condition:literal, $space_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query!(
            r#"SELECT source.id, source.database_id, source.title, source.icon AS "icon: Json<Icon>", source.description, source.position,
                      source.settings AS "settings: Json<SourceSettings>", source.trashed_at, source.created_at, source.updated_at
               FROM memo_source AS source JOIN memo_page AS page ON page.id = source.database_id
               WHERE page.space_id = ? AND "# + $condition + " ORDER BY source.trashed_at IS NOT NULL, source.position, source.id",
            $space_id
            $(, $argument)*
        )
    };
}

/// Puts sources together with their properties.
macro_rules! read_sources {
    ($connection:expr, $rows:expr) => {{
        let rows = $rows.fetch_all(&mut *$connection).await?;
        let ids: Vec<_> = rows.iter().map(|row| &*row.id).collect();
        let mut properties = property::properties_of($connection, &ids).await?;
        let sources = rows.into_iter().map(|row| {
            let own = properties.extract_if(.., |(source_id, _)| *source_id == row.id);
            Source {
                properties: own.map(|(_, property)| property).collect(),
                id: row.id,
                database_id: row.database_id,
                title: row.title,
                icon: row.icon,
                description: row.description,
                position: row.position,
                settings: row.settings.unwrap_or_default(),
                trashed_at: row.trashed_at,
                created_at: row.created_at,
                updated_at: row.updated_at,
            }
        });
        sources.collect::<Vec<_>>()
    }};
}

/// Reads the sources that have changed between two numbers.
pub async fn changed_sources(connection: &mut MySqlConnection, space_id: &str, after: u64, until: u64) -> sqlx::Result<Vec<Source>> {
    let rows = select_sources!(
        "source.id IN (SELECT entity_id FROM memo_change WHERE space_id = page.space_id AND entity = 'source' AND seq > ? AND seq <= ?)",
        space_id,
        after,
        until
    );
    Ok(read_sources!(connection, rows))
}

async fn sources_of(connection: &mut MySqlConnection, space_id: &str, database_id: &str) -> sqlx::Result<Vec<Source>> {
    let rows = select_sources!("source.database_id = ?", space_id, database_id);
    Ok(read_sources!(connection, rows))
}

/// Reads several sources.
async fn sources_among(connection: &mut MySqlConnection, space_id: &str, ids: &[Uuid]) -> sqlx::Result<Vec<Source>> {
    let rows = select_sources!(
        "source.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
        space_id,
        Json(ids)
    );
    Ok(read_sources!(connection, rows))
}

impl Source {
    pub(in crate::memo) async fn find(connection: &mut MySqlConnection, space_id: &str, id: &str) -> Result<Self> {
        let rows = select_sources!("source.id = ?", space_id, id);
        read_sources!(connection, rows).pop().ok_or(AppError::MemoSourceNotFound)
    }
}

impl Editor<'_> {
    async fn source(&mut self, id: &str) -> Result<Source> {
        Source::find(self.connection, &self.space.id, id).await
    }

    /// Finds a source to put rows into. One in the trash has no room for them.
    pub(super) async fn open_source(&mut self, id: &str) -> Result<Option<Source>> {
        match self.source(id).await {
            Ok(source) if source.trashed_at.is_none() => {
                let database = Page::find(self.connection, &self.space.id, &source.database_id).await?;
                Ok((!database.is_in_trash()).then_some(source))
            }
            Ok(_) | Err(AppError::MemoSourceNotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The source that a database shows first.
    pub(super) async fn first_source(&mut self, database_id: &str) -> Result<Option<Source>> {
        let sources = sources_of(self.connection, &self.space.id, database_id).await?;
        Ok(sources.into_iter().find(|source| source.trashed_at.is_none()))
    }

    /// Finds a source whose structure may change.
    async fn unlocked(&mut self, id: &str) -> Result<Source> {
        let source = self.source(id).await?;
        self.unlocked_database(&source.database_id).await?;
        if source.trashed_at.is_some() {
            return Err(AppError::MemoPageInTrash);
        }
        Ok(source)
    }

    async fn unlocked_database(&mut self, id: &str) -> Result<Page> {
        let database = Page::find(self.connection, &self.space.id, id).await?;
        if database.kind != PageKind::Database {
            return Err(AppError::MemoNoDatabase);
        }
        if database.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if database.is_read_only {
            return Err(AppError::MemoPageReadOnly);
        }
        Ok(database)
    }

    async fn unlocked_source_of_property(&mut self, property_id: Uuid) -> Result<Source> {
        let id = sqlx::query_scalar!("SELECT source_id FROM memo_property WHERE id = ?", property_id.to_string())
            .fetch_optional(&mut *self.connection)
            .await?;
        match self.unlocked(&id.ok_or(AppError::MemoPropertyNotFound)?).await {
            // It belongs to somebody else.
            Err(AppError::MemoSourceNotFound) => Err(AppError::MemoPropertyNotFound),
            source => source,
        }
    }

    async fn unlocked_source_of_option(&mut self, option_id: Uuid) -> Result<Source> {
        let id = sqlx::query_scalar!(
            "SELECT property.source_id FROM memo_option AS chosen JOIN memo_property AS property ON property.id = chosen.property_id
             WHERE chosen.id = ?",
            option_id.to_string()
        )
        .fetch_optional(&mut *self.connection)
        .await?;
        match self.unlocked(&id.ok_or(AppError::MemoOptionNotFound)?).await {
            Err(AppError::MemoSourceNotFound) => Err(AppError::MemoOptionNotFound),
            source => source,
        }
    }

    /// Makes a source with its first property. If it is there already, the request was sent before.
    pub(super) async fn add_source(&mut self, database_id: &str, new: NewSource) -> Result<String> {
        let id = new.id.to_string();
        let known = sqlx::query_scalar!("SELECT database_id FROM memo_source WHERE id = ?", id)
            .fetch_optional(&mut *self.connection)
            .await?;
        if let Some(known) = known {
            return if known == database_id { Ok(id) } else { Err(AppError::MemoIdTaken) };
        }
        let sources = sources_of(self.connection, &self.space.id, database_id).await?;
        if sources.len() >= MAX_SOURCES {
            return Err(AppError::MemoLimitReached);
        }
        let position = new
            .position
            .unwrap_or_else(|| position::after(sources.iter().map(|source| &*source.position).max()));
        sqlx::query!(
            "INSERT INTO memo_source (id, database_id, title, icon, description, position) VALUES (?, ?, ?, ?, ?, ?)",
            id,
            database_id,
            new.title,
            new.icon.map(Json),
            new.description,
            position
        )
        .execute(&mut *self.connection)
        .await?;
        self.add_title(&id).await?;
        self.space.record_source(self.connection, &id, database_id).await?;
        self.ensure_view(database_id, &id).await?;
        Ok(id)
    }

    /// Lets a database have the same sources as another one, without the rows. What everything is called comes from outside.
    pub(super) async fn copy_sources(&mut self, database_id: &str, copy_id: &str, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        let is_copied = self.first_source(copy_id).await?.is_some();
        let sources = sources_of(self.connection, &self.space.id, database_id).await?;
        for source in sources.iter().filter(|source| !is_copied && source.trashed_at.is_none()) {
            let id = name(&source.id).to_string();
            let settings = source.settings.renamed(name);
            sqlx::query!(
                "INSERT INTO memo_source (id, database_id, title, icon, description, position, settings) VALUES (?, ?, ?, ?, ?, ?, ?)",
                id,
                copy_id,
                source.title,
                source.icon,
                source.description,
                source.position,
                Json(settings)
            )
            .execute(&mut *self.connection)
            .await?;
            for property in source.living() {
                let mut options = property.options.iter().map(|option| name(&option.id));
                self.copy_property(
                    &id,
                    property,
                    name(&property.id),
                    property.name.clone(),
                    property.position.clone(),
                    || options.next().unwrap_or_default(),
                )
                .await?;
            }
            self.space.record_source(self.connection, &id, copy_id).await?;
        }
        if is_copied {
            return Ok(());
        }
        let living: Vec<_> = sources.into_iter().filter(|source| source.trashed_at.is_none()).collect();
        self.copy_views(database_id, copy_id, &living, name).await
    }

    async fn change_source(&mut self, source: &Source, changes: SourceChanges) -> Result<()> {
        if let Some(settings) = &changes.settings {
            source.check_settings(settings)?;
            if let Some(sprints) = settings.sprints {
                let target = sprints.target(source).ok_or(AppError::MemoPropertyConfig)?;
                if !sprints.fit(&self.source(&target.to_string()).await?) {
                    return Err(AppError::MemoPropertyConfig);
                }
            }
        }
        sqlx::query!(
            "UPDATE memo_source SET title = ?, icon = ?, description = ?, position = ?, settings = ? WHERE id = ?",
            changes.title.as_ref().unwrap_or(&source.title),
            changes.icon.or_keep(source.icon.clone().map(|Json(icon)| icon)).map(Json),
            changes.description.or_keep(source.description.clone()),
            changes.position.as_ref().unwrap_or(&source.position),
            changes.settings.map_or_else(|| source.settings.clone(), Json),
            source.id
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    /// A database without a source could not show anything.
    async fn refuse_last(&mut self, source: &Source) -> Result<()> {
        let sources = sources_of(self.connection, &self.space.id, &source.database_id).await?;
        let is_alone = !sources.iter().any(|other| other.id != source.id && other.trashed_at.is_none());
        if is_alone { Err(AppError::MemoLastSource) } else { Ok(()) }
    }

    /// Moves a source to another database with all of its rows, also those in the trash.
    async fn move_source(&mut self, source: &Source, destination: SourceMove) -> Result<()> {
        let database = self.unlocked_database(&destination.database_id.to_string()).await?;
        if database.id == source.database_id {
            return Ok(());
        }
        self.refuse_last(source).await?;
        // A database can stand below a row of another one, and then the source must not go there.
        let place = self.way_up(Some(&database.id)).await?;
        let place = Json(place);
        let is_below = sqlx::query_scalar!(
            "SELECT 1 FROM memo_page WHERE source_id = ? AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS way) LIMIT 1",
            source.id,
            place
        );
        if is_below.fetch_optional(&mut *self.connection).await?.is_some() {
            return Err(AppError::MemoTreeCycle);
        }
        let ids = self.rows_and_below(&source.id).await?;
        let height = ids.iter().map(|(_, depth)| *depth).max().unwrap_or(0);
        if place.len() + height > MAX_DEPTH {
            return Err(AppError::MemoTreeTooDeep);
        }
        let others = sources_of(self.connection, &self.space.id, &database.id).await?;
        if others.len() >= MAX_SOURCES {
            return Err(AppError::MemoLimitReached);
        }
        let position = destination
            .position
            .unwrap_or_else(|| position::after(others.iter().map(|other| &*other.position).max()));
        sqlx::query!(
            "UPDATE memo_source SET database_id = ?, position = ? WHERE id = ?",
            database.id,
            position,
            source.id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!("UPDATE memo_page SET parent_id = ? WHERE source_id = ?", database.id, source.id)
            .execute(&mut *self.connection)
            .await?;
        let rows: Vec<_> = ids.into_iter().filter(|(_, depth)| *depth == 1).map(|(id, _)| id).collect();
        self.record_all(&rows).await?;
        self.ensure_view(&database.id, &source.id).await?;
        self.keep_a_view(&source.database_id, &source.id).await
    }

    /// The rows of a source and everything below them, each with how deep it is. Rows are at 1.
    async fn rows_and_below(&mut self, source_id: &str) -> sqlx::Result<Vec<(String, usize)>> {
        let pages = sqlx::query!(
            r#"WITH RECURSIVE below (id, depth) AS (
                   SELECT id, 1 FROM memo_page WHERE source_id = ?
                   UNION ALL
                   SELECT child.id, below.depth + 1 FROM memo_page AS child JOIN below ON child.parent_id = below.id WHERE below.depth < ?
               )
               SELECT id AS "id!", depth AS "depth!: i64" FROM below"#,
            source_id,
            MAX_DEPTH as u64
        );
        let pages = pages.fetch_all(&mut *self.connection).await?;
        Ok(pages
            .into_iter()
            .map(|page| (page.id, usize::try_from(page.depth).unwrap_or(0)))
            .collect())
    }

    /// Puts a source into the trash with its rows. They have the name of the source as what they were deleted with.
    async fn trash_source(&mut self, source: &Source) -> Result<()> {
        self.refuse_last(source).await?;
        let now = Timestamp::now();
        let ids: Vec<_> = self.rows_and_below(&source.id).await?.into_iter().map(|(id, _)| id).collect();
        let ids = Json(ids);
        let going = sqlx::query_scalar!(
            "SELECT id FROM memo_page WHERE trashed_at IS NULL AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS below)",
            ids
        );
        let going = going.fetch_all(&mut *self.connection).await?;
        sqlx::query!(
            "UPDATE memo_page SET trashed_at = ?, trashed_by = ?, trash_root_id = ?, revision = revision + 1
             WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS going)",
            now,
            self.user_id,
            source.id,
            Json(&going)
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!(
            "DELETE publication FROM memo_publication AS publication JOIN memo_page AS page ON page.id = publication.page_id
             WHERE page.trash_root_id = ?",
            source.id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!("UPDATE memo_source SET trashed_at = ? WHERE id = ?", now, source.id)
            .execute(&mut *self.connection)
            .await?;
        self.record_all(&going).await?;
        self.keep_a_view(&source.database_id, &source.id).await
    }

    async fn restore_source(&mut self, id: Uuid) -> Result<Source> {
        let source = self.source(&id.to_string()).await?;
        self.unlocked_database(&source.database_id).await?;
        let rows = sqlx::query_scalar!("SELECT id FROM memo_page WHERE trash_root_id = ?", source.id)
            .fetch_all(&mut *self.connection)
            .await?;
        sqlx::query!(
            "UPDATE memo_page SET trashed_at = NULL, trashed_by = NULL, trash_root_id = NULL, revision = revision + 1 WHERE trash_root_id = ?",
            source.id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!("UPDATE memo_source SET trashed_at = NULL WHERE id = ?", source.id)
            .execute(&mut *self.connection)
            .await?;
        self.record_all(&rows).await?;
        Ok(source)
    }

    /// Notes that many pages have changed.
    pub(super) async fn record_all(&mut self, page_ids: &[String]) -> sqlx::Result<()> {
        if page_ids.is_empty() {
            return Ok(());
        }
        sqlx::query!(
            "INSERT INTO memo_change (space_id, entity, entity_id, seq, page_id, changed_at)
             SELECT * FROM (
                 SELECT ? AS space_id, 'page' AS entity, changed.id AS entity_id, ? + changed.place AS seq, changed.id AS page_id, ? AS changed_at
                 FROM JSON_TABLE(?, '$[*]' COLUMNS (place FOR ORDINALITY, id varchar(36) PATH '$')) AS changed
             ) AS new
             ON DUPLICATE KEY UPDATE seq = new.seq, is_deleted = FALSE, changed_at = new.changed_at",
            self.space.id,
            self.space.seq,
            Timestamp::now(),
            Json(page_ids)
        )
        .execute(&mut *self.connection)
        .await?;
        self.space.seq += page_ids.len() as u64;
        Ok(())
    }

    /// Changes how a database is made. Returns the source that has changed.
    async fn restructure(&mut self, change: StructureChange) -> Result<Source> {
        let source = match change {
            StructureChange::AddSource(database_id, new) => {
                let database = self.unlocked_database(&database_id.to_string()).await?;
                let id = self.add_source(&database.id, new).await?;
                self.source(&id).await?
            }
            StructureChange::RestoreSource(id) => self.restore_source(id).await?,
            StructureChange::ChangeSource(id, changes) => {
                let source = self.unlocked(&id.to_string()).await?;
                self.change_source(&source, changes).await?;
                source
            }
            StructureChange::MoveSource(id, destination) => {
                let source = self.unlocked(&id.to_string()).await?;
                self.move_source(&source, destination).await?;
                source
            }
            StructureChange::TrashSource(id) => {
                let source = self.unlocked(&id.to_string()).await?;
                self.trash_source(&source).await?;
                source
            }
            StructureChange::AddProperty(source_id, new) => {
                let source = self.unlocked(&source_id.to_string()).await?;
                self.add_property(&source, &new).await?;
                source
            }
            StructureChange::ChangeProperty(id, changes) => {
                let source = self.unlocked_source_of_property(id).await?;
                self.change_property(&source, id, changes).await?;
                source
            }
            StructureChange::ConvertProperty(id, new) => {
                let source = self.unlocked_source_of_property(id).await?;
                self.convert_property(&source, id, new.kind).await?;
                self.fit_views(&source.id).await?;
                source
            }
            StructureChange::DeleteProperty(id) => {
                let source = self.unlocked_source_of_property(id).await?;
                self.delete_property(&source, id).await?;
                self.fit_views(&source.id).await?;
                source
            }
            StructureChange::RestoreProperty(id) => {
                let source = self.unlocked_source_of_property(id).await?;
                self.restore_property(&source, id).await?;
                source
            }
            StructureChange::DuplicateProperty(id, copy_id) => {
                let source = self.unlocked_source_of_property(id).await?;
                self.duplicate_property(&source, id, copy_id).await?;
                source
            }
            StructureChange::AddOption(property_id, new) => {
                let source = self.unlocked_source_of_property(property_id).await?;
                self.add_option(&source, property_id, new).await?;
                source
            }
            StructureChange::ChangeOption(id, changes) => {
                let source = self.unlocked_source_of_option(id).await?;
                self.change_option(&source, id, changes).await?;
                source
            }
            StructureChange::DeleteOption(id) => {
                let source = self.unlocked_source_of_option(id).await?;
                self.delete_option(&source, id).await?;
                source
            }
        };
        sqlx::query!("UPDATE memo_source SET updated_at = ? WHERE id = ?", Timestamp::now(), source.id)
            .execute(&mut *self.connection)
            .await?;
        self.space.record_source(self.connection, &source.id, &source.database_id).await?;
        self.source(&source.id).await
    }
}

impl Memo {
    pub async fn database(&self, user_id: &str, id: Uuid) -> Result<Database> {
        let (page, opened) = self.open_page(user_id, &id.to_string(), Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        if page.kind != PageKind::Database {
            return Err(AppError::MemoNoDatabase);
        }
        let sources = sources_of(&mut connection, &opened.space.id, &page.id).await?;
        let views = view::views_of(&mut connection, user_id, &opened.space.id, &page.id).await?;
        Ok(Database { page, sources, views })
    }

    pub async fn restructure(&self, user_id: &str, change: StructureChange) -> Result<Source> {
        let space = match &change {
            StructureChange::AddSource(database_id, _) => self.open(user_id, &database_id.to_string(), Role::Editor).await?.space,
            change => self.home(user_id, change.id(), Role::Editor).await?,
        };
        if space.user_id != user_id {
            self.check_reach(user_id, &space, &change).await?;
        }
        retry_locked(|| self.try_restructure(user_id, &space.user_id, change.clone())).await?
    }

    /// Relations, and what is worked out from them, show what other databases have. Somebody who may not see those does not get to it by
    /// adding a property here.
    async fn check_reach(&self, user_id: &str, space: &Space, change: &StructureChange) -> Result<()> {
        let config = match change {
            StructureChange::AddProperty(_, new) => &new.config,
            StructureChange::ChangeProperty(_, changes) => match changes.config() {
                Some(config) => config,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        if let Some(relation) = &config.relation {
            self.see_database_of(user_id, space, relation.source_id).await?;
        }
        if config.rollup.is_some() || config.formula.is_some() {
            self.see_related(user_id, space, change.id()).await?;
        }
        Ok(())
    }

    /// Refuses unless the user may see everything that a source leads to, which is named by itself or by one of its properties.
    pub(super) async fn see_related(&self, user_id: &str, space: &Space, id: Uuid) -> Result<()> {
        let targets = sqlx::query_scalar!(
            r#"SELECT DISTINCT config->>'$.relation.sourceId' AS "id!" FROM memo_property
               WHERE type = 'relation' AND deleted_at IS NULL AND config->>'$.relation.sourceId' IS NOT NULL
                 AND source_id IN (SELECT ? UNION SELECT source_id FROM memo_property AS named WHERE named.id = ?)"#,
            id.to_string(),
            id.to_string()
        );
        for target in targets.fetch_all(&self.database).await? {
            self.see_database_of(user_id, space, Uuid::parse_str(&target).unwrap_or_default())
                .await?;
        }
        Ok(())
    }

    async fn see_database_of(&self, user_id: &str, space: &Space, source_id: Uuid) -> Result<()> {
        if self.home(user_id, source_id, Role::Viewer).await?.id == space.id {
            Ok(())
        } else {
            Err(AppError::MemoNotAllowed)
        }
    }

    async fn try_restructure(&self, user_id: &str, owner_id: &str, change: StructureChange) -> sqlx::Result<Result<Source>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        match split(editor.restructure(change).await)? {
            Ok(source) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.tell(&space);
                Ok(Ok(source))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }
}
