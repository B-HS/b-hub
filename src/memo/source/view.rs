//! Views show the rows of a source: which of them, in which order, and as what. They stand on a database, or in the text of any page.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Source,
    query::{Calculation, Grouping, RowSort},
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::Patch,
    memo::{
        Memo,
        access::Role,
        filter::RowFilter,
        mutation::split,
        page::{Color, Icon, Page, PageKind, is_place},
        position,
        space::Space,
        tree::Editor,
    },
    time::Timestamp,
};

/// How many views one page may have, with those in its text.
const MAX_VIEWS: usize = 100;
const MAX_NAME_CHARS: usize = 100;
const MAX_BLOCK_ID_BYTES: usize = 36;
const MAX_SHOWN: usize = 200;
const MAX_CALCULATIONS: usize = 200;
const MAX_COLOR_RULES: usize = 20;
const MAX_SORTS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum ViewKind {
    Table,
    Board,
    List,
    Gallery,
    Calendar,
    Timeline,
}

/// What a view shows. Properties that are gone, or have another type since then, count as if they were not here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct ViewConfig {
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) filter: Option<RowFilter>,
    #[garde(length(max = MAX_SORTS))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) sorts: Vec<RowSort>,
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) group: Option<Grouping>,
    /// Splits every group once more, as the lanes of a board do.
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) subgroup: Option<Grouping>,
    #[garde(length(max = MAX_CALCULATIONS))]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) calculations: Vec<Calculation>,
    /// The properties in their order. Those that are missing here come after them and are hidden.
    #[garde(length(max = MAX_SHOWN), dive)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) properties: Vec<ShownProperty>,
    #[garde(length(max = MAX_COLOR_RULES), dive)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    colors: Vec<ColorRule>,
    #[garde(inner(range(min = 10, max = 100)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opens_in: Option<OpensIn>,
    /// Columns at the beginning of a table that stay where they are.
    #[garde(inner(range(max = 20)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    frozen_columns: Option<u8>,
    /// Where calendars and timelines put a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    date_property_id: Option<Uuid>,
    /// Where a bar ends, if the dates have no end of their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    end_property_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<Scale>,
    /// Whether a timeline has a table beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    has_table: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<Card>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ShownProperty {
    pub(super) property_id: Uuid,
    #[serde(default = "yes")]
    pub(super) is_visible: bool,
    #[garde(inner(range(min = 40, max = 2000)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    width: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is_wrapped: Option<bool>,
}

fn yes() -> bool {
    true
}

/// Colors the rows for which something is true, or only one property of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct ColorRule {
    #[garde(dive)]
    filter: RowFilter,
    color: Color,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    property_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum OpensIn {
    Side,
    Center,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scale {
    Hours,
    Day,
    Week,
    TwoWeeks,
    Month,
    Quarter,
    Year,
}

/// What the cards of boards and galleries look like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Card {
    #[serde(default)]
    picture: CardPicture,
    /// The property with the files, if that is where the picture comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    property_id: Option<Uuid>,
    #[serde(default)]
    size: CardSize,
    /// Shows the whole picture instead of filling the card with it.
    #[serde(default)]
    is_fitted: bool,
    /// Whether the columns of a board have the colors of their options.
    #[serde(default)]
    has_colored_columns: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CardPicture {
    #[default]
    None,
    Cover,
    /// The first picture in the text.
    Content,
    Property,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CardSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// What one user has chosen for themselves. It takes the place of what the view says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct ViewPreference {
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) filter: Option<RowFilter>,
    #[garde(inner(length(max = MAX_SORTS)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sorts: Option<Vec<RowSort>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: String,
    /// The database, or the page with the view in its text.
    pub page_id: String,
    pub source_id: Option<String>,
    pub block_id: Option<String>,
    pub name: String,
    pub icon: Option<Json<Icon>>,
    #[serde(rename = "type")]
    pub kind: ViewKind,
    pub config: Json<ViewConfig>,
    pub position: String,
    pub revision: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// What only the user themselves has chosen.
    pub preference: Option<Json<ViewPreference>>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewView {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    page_id: Uuid,
    source_id: Uuid,
    #[garde(inner(length(bytes, min = 1, max = MAX_BLOCK_ID_BYTES)))]
    block_id: Option<String>,
    #[garde(length(chars, max = MAX_NAME_CHARS))]
    #[serde(default)]
    name: String,
    #[garde(dive)]
    icon: Option<Icon>,
    #[serde(rename = "type")]
    kind: ViewKind,
    #[garde(dive)]
    #[serde(default)]
    config: ViewConfig,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ViewChanges {
    #[garde(inner(length(chars, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    #[garde(dive)]
    #[serde(default)]
    icon: Patch<Icon>,
    #[serde(rename = "type")]
    kind: Option<ViewKind>,
    /// Takes the place of everything that is there.
    #[garde(dive)]
    config: Option<ViewConfig>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

/// A change to how a source is shown.
#[derive(Clone, Debug)]
pub enum ViewChange {
    Add(NewView),
    Change(Uuid, ViewChanges),
    Duplicate(Uuid, Uuid),
    Delete(Uuid),
    /// Nothing takes the own choices away.
    Prefer(Uuid, Option<ViewPreference>),
}

macro_rules! select_views {
    ($condition:literal, $user_id:expr, $space_id:expr $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            View,
            r#"SELECT view.id, view.page_id, view.source_id, view.block_id, view.name, view.icon AS "icon: Json<Icon>",
                      view.type AS "kind: ViewKind", view.config AS "config: Json<ViewConfig>", view.position, view.revision,
                      view.created_at, view.updated_at, preference.config AS "preference: Json<ViewPreference>"
               FROM memo_view AS view JOIN memo_page AS page ON page.id = view.page_id
               LEFT JOIN memo_view_preference AS preference ON preference.view_id = view.id AND preference.user_id = ?
               WHERE page.space_id = ? AND "# + $condition + " ORDER BY view.page_id, view.block_id, view.position, view.id",
            $user_id,
            $space_id
            $(, $argument)*
        )
    };
}

/// Reads the views that have changed between two numbers.
pub async fn changed_views(
    connection: &mut MySqlConnection,
    user_id: &str,
    space_id: &str,
    after: u64,
    until: u64,
) -> sqlx::Result<Vec<View>> {
    select_views!(
        "view.id IN (SELECT entity_id FROM memo_change WHERE space_id = page.space_id AND entity = 'view' AND seq > ? AND seq <= ?)",
        user_id,
        space_id,
        after,
        until
    )
    .fetch_all(connection)
    .await
}

/// The views that a page has, with those in its text.
pub async fn views_of(connection: &mut MySqlConnection, user_id: &str, space_id: &str, page_id: &str) -> sqlx::Result<Vec<View>> {
    select_views!("view.page_id = ?", user_id, space_id, page_id)
        .fetch_all(connection)
        .await
}

impl View {
    pub(super) async fn find(connection: &mut MySqlConnection, user_id: &str, space_id: &str, id: &str) -> Result<Self> {
        let view = select_views!("view.id = ?", user_id, space_id, id);
        view.fetch_optional(connection).await?.ok_or(AppError::MemoViewNotFound)
    }
}

impl ViewConfig {
    /// Refuses conditions that the source has no use for.
    fn check(&mut self, source: &Source) -> Result<()> {
        if self.fit(source) {
            Ok(())
        } else {
            Err(AppError::MemoFilterInvalid)
        }
    }

    /// Takes away the conditions that the source has no use for anymore. Returns whether there was nothing to take away.
    pub(super) fn fit(&mut self, source: &Source) -> bool {
        let mut is_fine = self.filter.as_mut().is_none_or(|filter| filter.fit(&|id| source.held(id)));
        self.colors.retain_mut(|rule| {
            let fits = rule.filter.fit(&|id| source.held(id));
            is_fine &= fits;
            fits
        });
        is_fine
    }

    /// The properties that somebody sees with this view, also those that the rows are put together by.
    /// The columns of a table in their order, unless the view says nothing about them.
    pub(super) fn columns(&self) -> Vec<String> {
        let shown = self.properties.iter().filter(|shown| shown.is_visible);
        shown.map(|shown| shown.property_id.to_string()).collect()
    }

    pub(super) fn visible(&self) -> Vec<Uuid> {
        let shown = self
            .properties
            .iter()
            .filter(|shown| shown.is_visible)
            .map(|shown| shown.property_id);
        let groups = [&self.group, &self.subgroup]
            .into_iter()
            .flatten()
            .map(|grouping| grouping.property_id);
        let picture = self.card.and_then(|card| card.property_id);
        let others = [self.date_property_id, self.end_property_id, picture].into_iter().flatten();
        shown.chain(groups).chain(others).collect()
    }

    /// Leaves out what says something about properties that are hidden, and what only the hub needs.
    pub(super) fn for_visitors(self, visible: &HashSet<Uuid>) -> Self {
        let is_open = |rule: &ColorRule| {
            rule.filter.is_only_about_properties()
                && rule
                    .filter
                    .property_ids()
                    .iter()
                    .chain(&rule.property_id)
                    .all(|id| visible.contains(id))
        };
        Self {
            filter: None,
            sorts: Vec::new(),
            colors: self.colors.into_iter().filter(is_open).collect(),
            calculations: self
                .calculations
                .into_iter()
                .filter(|calculation| visible.contains(&calculation.property_id))
                .collect(),
            properties: self.properties.into_iter().filter(|shown| shown.is_visible).collect(),
            ..self
        }
    }

    /// The same for a copy of the source, where the properties and options have other names.
    fn renamed(&self, source: &Source, name: &impl Fn(&str) -> Uuid) -> Result<Self> {
        let options = source.properties.iter().flat_map(|property| &property.options);
        let ids = source.properties.iter().map(|property| &property.id);
        let names = ids.chain(options.map(|option| &option.id)).map(|id| (&**id, name(id).to_string()));
        let mut config = serde_json::to_value(self)?;
        rename(&mut config, &names.collect());
        Ok(serde_json::from_value(config)?)
    }
}

impl ViewConfig {
    fn with_other_page(&self, page_id: &str, copy_id: &str) -> Result<Self> {
        let mut config = serde_json::to_value(self)?;
        rename(&mut config, &HashMap::from([(page_id, copy_id.to_owned())]));
        Ok(serde_json::from_value(config)?)
    }
}

/// Gives everything another name that has one.
fn rename(value: &mut serde_json::Value, names: &HashMap<&str, String>) {
    match value {
        serde_json::Value::String(text) => {
            if let Some(name) = names.get(&**text) {
                text.clone_from(name);
            }
        }
        serde_json::Value::Array(values) => values.iter_mut().for_each(|value| rename(value, names)),
        serde_json::Value::Object(values) => values.values_mut().for_each(|value| rename(value, names)),
        _ => {}
    }
}

impl Editor<'_> {
    async fn view(&mut self, id: Uuid) -> Result<View> {
        View::find(self.connection, self.user_id, &self.space.id, &id.to_string()).await
    }

    /// Finds a view that may change, which it may not on a page that is locked.
    async fn unlocked_view(&mut self, id: Uuid) -> Result<View> {
        let view = self.view(id).await?;
        self.page_for_views(&view.page_id).await?;
        Ok(view)
    }

    async fn page_for_views(&mut self, id: &str) -> Result<Page> {
        let page = Page::find(self.connection, &self.space.id, id).await?;
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if page.is_read_only {
            return Err(AppError::MemoPageReadOnly);
        }
        Ok(page)
    }

    async fn insert_view(&mut self, view: &ViewToInsert<'_>) -> Result<()> {
        sqlx::query!(
            "INSERT INTO memo_view (id, page_id, source_id, block_id, name, icon, type, config, position) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            view.id,
            view.page_id,
            view.source_id,
            view.block_id,
            view.name,
            view.icon.map(Json),
            view.kind,
            Json(view.config),
            view.position
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(self.space.record_view(self.connection, view.id, view.page_id).await?)
    }

    async fn add_view(&mut self, mut new: NewView) -> Result<()> {
        let id = new.id.to_string();
        let page_id = new.page_id.to_string();
        // The same request again.
        match self.view(new.id).await {
            Ok(known) if known.page_id == page_id => return Ok(()),
            Ok(_) => return Err(AppError::MemoIdTaken),
            Err(AppError::MemoViewNotFound) => {}
            Err(error) => return Err(error),
        }
        let page = self.page_for_views(&page_id).await?;
        // Views of other pages stand somewhere in the text.
        if (page.kind == PageKind::Database) == new.block_id.is_some() {
            return Err(AppError::MemoNoDatabase);
        }
        let source = self
            .open_source(&new.source_id.to_string())
            .await?
            .ok_or(AppError::MemoSourceNotFound)?;
        new.config.check(&source)?;
        let views = views_of(self.connection, self.user_id, &self.space.id, &page.id).await?;
        if views.len() >= MAX_VIEWS {
            return Err(AppError::MemoLimitReached);
        }
        let neighbors = views.iter().filter(|view| view.block_id == new.block_id);
        let position = new
            .position
            .unwrap_or_else(|| position::after(neighbors.map(|view| &*view.position).max()));
        self.insert_view(&ViewToInsert {
            id: &id,
            page_id: &page.id,
            source_id: Some(&source.id),
            block_id: new.block_id.as_deref(),
            name: &new.name,
            icon: new.icon.as_ref(),
            kind: new.kind,
            config: &new.config,
            position: &position,
        })
        .await
    }

    /// Lets a block in a text show a source as a table.
    pub(in crate::memo) async fn embed_view(&mut self, page_id: &str, block_id: &str, source_id: &str) -> Result<()> {
        self.insert_view(&ViewToInsert {
            id: &Uuid::new_v4().to_string(),
            page_id,
            source_id: Some(source_id),
            block_id: Some(block_id),
            name: "",
            icon: None,
            kind: ViewKind::Table,
            config: &ViewConfig::default(),
            position: &position::after(None),
        })
        .await
    }

    /// Lets a database show a source as a table, unless it does so already.
    pub(super) async fn ensure_view(&mut self, database_id: &str, source_id: &str) -> Result<()> {
        let views = views_of(self.connection, self.user_id, &self.space.id, database_id).await?;
        if views.iter().any(|view| view.source_id.as_deref() == Some(source_id)) {
            return Ok(());
        }
        let position = position::after(views.iter().map(|view| &*view.position).max());
        self.insert_view(&ViewToInsert {
            id: &Uuid::new_v4().to_string(),
            page_id: database_id,
            source_id: Some(source_id),
            block_id: None,
            name: "",
            icon: None,
            kind: ViewKind::Table,
            config: &ViewConfig::default(),
            position: &position,
        })
        .await
    }

    /// Forgets conditions about properties that are gone or have another type now, because nobody could write such a view again.
    pub(super) async fn fit_views(&mut self, source_id: &str) -> Result<()> {
        let source = self.source(source_id).await?;
        let views = select_views!("view.source_id = ?", self.user_id, self.space.id, source_id);
        for mut view in views.fetch_all(&mut *self.connection).await? {
            if view.config.fit(&source) {
                continue;
            }
            sqlx::query!(
                "UPDATE memo_view SET config = ?, revision = revision + 1 WHERE id = ?",
                view.config,
                view.id
            )
            .execute(&mut *self.connection)
            .await?;
            self.space.record_view(self.connection, &view.id, &view.page_id).await?;
        }
        Ok(())
    }

    /// Makes sure that a database shows one of the sources that it still has.
    pub(super) async fn keep_a_view(&mut self, database_id: &str, leaving_source_id: &str) -> Result<()> {
        let sources = super::sources_of(self.connection, &self.space.id, database_id).await?;
        let mut left = sources
            .iter()
            .filter(|source| source.id != leaving_source_id && source.trashed_at.is_none());
        let Some(first) = left.next() else { return Ok(()) };
        let views = views_of(self.connection, self.user_id, &self.space.id, database_id).await?;
        let is_shown = |view: &View| {
            let source_id = view.source_id.as_deref();
            source_id.is_some_and(|id| {
                sources
                    .iter()
                    .any(|source| source.id == id && id != leaving_source_id && source.trashed_at.is_none())
            })
        };
        if views.iter().any(is_shown) {
            return Ok(());
        }
        let first = first.id.clone();
        self.ensure_view(database_id, &first).await
    }

    /// Lets the copy of a database have the same views as the original.
    pub(super) async fn copy_views(
        &mut self,
        database_id: &str,
        copy_id: &str,
        sources: &[Source],
        name: &impl Fn(&str) -> Uuid,
    ) -> Result<()> {
        for view in views_of(self.connection, self.user_id, &self.space.id, database_id).await? {
            let own = sources.iter().find(|source| Some(&source.id) == view.source_id.as_ref());
            // Views of other databases stay what they are.
            let (source_id, config) = match own {
                Some(source) => (Some(name(&source.id).to_string()), view.config.renamed(source, name)?),
                None => (view.source_id, view.config.0),
            };
            self.insert_view(&ViewToInsert {
                id: &name(&view.id).to_string(),
                page_id: copy_id,
                source_id: source_id.as_deref(),
                block_id: view.block_id.as_deref(),
                name: &view.name,
                icon: view.icon.as_ref().map(|Json(icon)| icon),
                kind: view.kind,
                config: &config,
                position: &view.position,
            })
            .await?;
        }
        Ok(())
    }

    /// Lets the copy of a page have the same views in its text. Those of a source that was copied as well show the copy of it.
    pub(in crate::memo) async fn copy_embedded_views(&mut self, page_id: &str, copy_id: &str, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        if !views_of(self.connection, self.user_id, &self.space.id, copy_id).await?.is_empty() {
            return Ok(());
        }
        for view in views_of(self.connection, self.user_id, &self.space.id, page_id).await? {
            let Some(source_id) = &view.source_id else { continue };
            let copied = match self.source(&name(source_id).to_string()).await {
                Ok(copy) => Some(copy.id),
                Err(AppError::MemoSourceNotFound) => None,
                Err(error) => return Err(error),
            };
            let config = match &copied {
                Some(_) => view.config.renamed(&self.source(source_id).await?, name)?,
                None => view.config.0,
            };
            // A condition that means the page itself means the copy there.
            let config = config.with_other_page(page_id, copy_id)?;
            self.insert_view(&ViewToInsert {
                id: &name(&view.id).to_string(),
                page_id: copy_id,
                source_id: Some(copied.as_ref().unwrap_or(source_id)),
                block_id: view.block_id.as_deref(),
                name: &view.name,
                icon: view.icon.as_ref().map(|Json(icon)| icon),
                kind: view.kind,
                config: &config,
                position: &view.position,
            })
            .await?;
        }
        Ok(())
    }

    /// Changes a view for everybody. Returns the page that it is on.
    pub(in crate::memo) async fn change_view(&mut self, id: Uuid, changes: ViewChanges) -> Result<Page> {
        let view = self.unlocked_view(id).await?;
        let config = match (changes.config, &view.source_id) {
            (Some(mut config), Some(source_id)) => {
                let source = self.source(source_id).await?;
                config.check(&source)?;
                config
            }
            (config, _) => config.unwrap_or(view.config.0),
        };
        sqlx::query!(
            "UPDATE memo_view SET name = ?, icon = ?, type = ?, config = ?, position = ?, revision = revision + 1, updated_at = ? WHERE id = ?",
            changes.name.unwrap_or(view.name),
            changes.icon.or_keep(view.icon.map(|Json(icon)| icon)).map(Json),
            changes.kind.unwrap_or(view.kind),
            Json(config),
            changes.position.unwrap_or(view.position),
            Timestamp::now(),
            view.id
        )
        .execute(&mut *self.connection)
        .await?;
        self.space.record_view(self.connection, &view.id, &view.page_id).await?;
        Page::find(self.connection, &self.space.id, &view.page_id).await
    }

    async fn duplicate_view(&mut self, id: Uuid, copy_id: Uuid) -> Result<()> {
        let view = self.unlocked_view(id).await?;
        let copy_id = copy_id.to_string();
        let views = views_of(self.connection, self.user_id, &self.space.id, &view.page_id).await?;
        if views.iter().any(|known| known.id == copy_id) {
            return Ok(());
        }
        if views.len() >= MAX_VIEWS {
            return Err(AppError::MemoLimitReached);
        }
        let neighbors = views.iter().filter(|other| other.block_id == view.block_id);
        self.insert_view(&ViewToInsert {
            id: &copy_id,
            page_id: &view.page_id,
            source_id: view.source_id.as_deref(),
            block_id: view.block_id.as_deref(),
            name: &view.name,
            icon: view.icon.as_ref().map(|Json(icon)| icon),
            kind: view.kind,
            config: &view.config,
            position: &position::after(neighbors.map(|other| &*other.position).max()),
        })
        .await
    }

    async fn delete_view(&mut self, id: Uuid) -> Result<()> {
        let view = self.unlocked_view(id).await?;
        if view.block_id.is_none() {
            let views = views_of(self.connection, self.user_id, &self.space.id, &view.page_id).await?;
            if !views.iter().any(|other| other.id != view.id && other.block_id.is_none()) {
                return Err(AppError::MemoLastView);
            }
        }
        sqlx::query!("DELETE FROM memo_view WHERE id = ?", view.id)
            .execute(&mut *self.connection)
            .await?;
        Ok(self.space.record_deleted_view(self.connection, &view.id).await?)
    }

    /// Keeps what a user has chosen for themselves, which a locked page does not keep them from. Returns the page with the view.
    pub(in crate::memo) async fn prefer(&mut self, id: Uuid, preference: Option<ViewPreference>) -> Result<Page> {
        let view = self.view(id).await?;
        if let Some(mut preference) = preference {
            if let (Some(filter), Some(source_id)) = (&mut preference.filter, &view.source_id) {
                let source = self.source(source_id).await?;
                if !filter.fit(&|id| source.held(id)) {
                    return Err(AppError::MemoFilterInvalid);
                }
            }
            sqlx::query!(
                "INSERT INTO memo_view_preference (user_id, view_id, config) VALUES (?, ?, ?) AS new ON DUPLICATE KEY UPDATE config = new.config",
                self.user_id,
                view.id,
                Json(preference)
            )
            .execute(&mut *self.connection)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM memo_view_preference WHERE user_id = ? AND view_id = ?",
                self.user_id,
                view.id
            )
            .execute(&mut *self.connection)
            .await?;
        }
        self.space.record_view(self.connection, &view.id, &view.page_id).await?;
        Page::find(self.connection, &self.space.id, &view.page_id).await
    }

    async fn carry_out(&mut self, change: ViewChange) -> Result<Option<View>> {
        let id = match change {
            ViewChange::Add(new) => {
                let id = new.id;
                self.add_view(new).await?;
                id
            }
            ViewChange::Change(id, changes) => {
                self.change_view(id, changes).await?;
                id
            }
            ViewChange::Duplicate(id, copy_id) => {
                self.duplicate_view(id, copy_id).await?;
                copy_id
            }
            ViewChange::Prefer(id, preference) => {
                self.prefer(id, preference).await?;
                id
            }
            ViewChange::Delete(id) => {
                self.delete_view(id).await?;
                return Ok(None);
            }
        };
        self.view(id).await.map(Some)
    }
}

struct ViewToInsert<'a> {
    id: &'a str,
    page_id: &'a str,
    source_id: Option<&'a str>,
    block_id: Option<&'a str>,
    name: &'a str,
    icon: Option<&'a Icon>,
    kind: ViewKind,
    config: &'a ViewConfig,
    position: &'a str,
}

impl Memo {
    /// Changes how a source is shown. Returns the view as it is now, unless it is gone.
    pub async fn change_view(&self, user_id: &str, change: ViewChange) -> Result<Option<View>> {
        let space = match &change {
            ViewChange::Add(new) => {
                let space = self.open(user_id, &new.page_id.to_string(), Role::Editor).await?.space;
                // Somebody who was let in only shows what they may see.
                if space.user_id != user_id && self.home(user_id, new.source_id, Role::Viewer).await?.id != space.id {
                    return Err(AppError::MemoSourceNotFound);
                }
                space
            }
            ViewChange::Change(id, _) | ViewChange::Duplicate(id, _) | ViewChange::Delete(id) => {
                self.home(user_id, *id, Role::Editor).await?
            }
            ViewChange::Prefer(id, _) => self.home(user_id, *id, Role::Viewer).await?,
        };
        retry_locked(|| self.try_change_view(user_id, &space.user_id, change.clone())).await?
    }

    async fn try_change_view(&self, user_id: &str, owner_id: &str, change: ViewChange) -> sqlx::Result<Result<Option<View>>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        match split(editor.carry_out(change).await)? {
            Ok(view) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.tell(&space);
                Ok(Ok(view))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }
}
