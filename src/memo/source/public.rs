//! What visitors see of a database: its views, and in these only the properties that they show.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Source,
    calculate::Calculator,
    property::{Property, PropertyConfig, PropertyType},
    query::{Plan, RowsFound, VisitorQuery, find_rows, name_people},
    sources_of,
    value::{Value, Values, values_of},
    view::{View, ViewConfig, ViewKind, views_of},
};
use crate::{
    error::{AppError, Result},
    memo::{
        Memo,
        filter::Calendar,
        page::{Cover, Icon, Page},
    },
    time::Timestamp,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicView {
    id: String,
    /// Dashboards have none.
    source_id: Option<String>,
    /// Where it stands in the text or which dashboard it belongs to, unless it is a view of the database that the page is.
    block_id: Option<String>,
    name: String,
    icon: Option<Json<Icon>>,
    #[serde(rename = "type")]
    kind: ViewKind,
    /// Without the conditions, which may say something about properties that nobody sees.
    config: ViewConfig,
}

/// A source with the properties that some view shows.
#[derive(Debug, Serialize)]
pub struct PublicSource {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
    description: Option<String>,
    properties: Vec<Property>,
}

/// A row as visitors see it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicRow {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
    cover: Option<Json<Cover>>,
    /// These five are only there if a property shows them.
    #[serde(skip_serializing_if = "Option::is_none")]
    item_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    updated_by: Option<String>,
    /// People are here by their names.
    values: Values,
    /// What the pages are called that the values lead to. Pages that are not public are not among them.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    related: HashMap<String, String>,
}

impl PublicRow {
    /// The pages that the values lead to.
    pub fn related(&self) -> Vec<String> {
        self.values.values().flat_map(Value::pages).collect()
    }

    /// Leaves only those pages in the values that a visitor may see.
    pub fn keep_related(&mut self, titles: &HashMap<String, String>) {
        let known = |id: String| titles.get(&id).map(|title| (id, title.clone()));
        self.related = self.related().into_iter().filter_map(known).collect();
        for value in self.values.values_mut() {
            value.retain_pages(&|id| titles.contains_key(id));
        }
    }
}

/// What a page has of databases.
#[derive(Debug, Default)]
pub struct Exhibition {
    pub views: Vec<PublicView>,
    pub sources: Vec<PublicSource>,
}

impl PublicSource {
    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id
    }

    fn of(source: &Source, visible: &HashSet<Uuid>) -> Self {
        let properties = source.living().filter(|property| is_visible(property, visible));
        Self {
            id: source.id.clone(),
            title: source.title.clone(),
            icon: source.icon.clone(),
            description: source.description.clone(),
            properties: properties
                .cloned()
                .map(|property| Property {
                    config: PropertyConfig {
                        default: None,
                        // They name properties that nobody sees.
                        relation: None,
                        rollup: None,
                        formula: None,
                        automation_id: None,
                        ..property.config
                    },
                    mirror_of: None,
                    ..property
                })
                .collect(),
        }
    }
}

impl PublicView {
    fn of(view: View, visible: &HashSet<Uuid>) -> Self {
        Self {
            config: view.config.0.for_visitors(visible),
            id: view.id,
            source_id: view.source_id,
            block_id: view.block_id,
            name: view.name,
            icon: view.icon,
            kind: view.kind,
        }
    }
}

/// The title of a row is always to be seen.
fn is_visible(property: &Property, visible: &HashSet<Uuid>) -> bool {
    property.kind == PropertyType::Title || property.id.parse().is_ok_and(|id| visible.contains(&id))
}

/// What the views of a source show together.
fn visible_in<'a>(views: impl IntoIterator<Item = &'a View>, source: &Source) -> HashSet<Uuid> {
    let shown = views.into_iter().filter(|view| view.source_id.as_ref() == Some(&source.id));
    let shown: HashSet<_> = shown.flat_map(|view| view.config.visible()).collect();
    let titles = source.living().filter(|property| property.kind == PropertyType::Title);
    shown
        .into_iter()
        .chain(titles.filter_map(|property| property.id.parse().ok()))
        .collect()
}

/// Reads the views of a page as far as visitors may see them, which is when the database of their source is public as well.
pub async fn exhibit(
    connection: &mut MySqlConnection,
    (user_id, space_id): (&str, &str),
    page_id: &str,
    is_public: impl Fn(&str) -> bool,
) -> Result<Exhibition> {
    let views = views_of(connection, user_id, space_id, page_id).await?;
    let ids: HashSet<_> = views.iter().filter_map(|view| view.source_id.clone()).collect();
    let mut exhibition = Exhibition::default();
    let mut sources = HashMap::new();
    let nothing = HashSet::new();
    for id in ids {
        let source = Source::find(connection, space_id, &id).await?;
        if source.trashed_at.is_none() && is_public(&source.database_id) {
            let visible = visible_in(&views, &source);
            exhibition.sources.push(PublicSource::of(&source, &visible));
            sources.insert(id, visible);
        }
    }
    exhibition.sources.sort_by(|one, other| one.id.cmp(&other.id));
    for view in views {
        let visible = match &view.source_id {
            Some(source_id) => sources.get(source_id),
            None if view.kind == ViewKind::Dashboard => Some(&nothing),
            None => None,
        };
        if let Some(visible) = visible {
            exhibition.views.push(PublicView::of(view, visible));
        }
    }
    Ok(exhibition)
}

/// What a row shows when it is open, which is what the views of its database show together.
pub async fn exhibit_row(
    connection: &mut MySqlConnection,
    (user_id, space_id): (&str, &str),
    page: &Page,
    calendar: Calendar,
) -> Result<Option<(PublicSource, PublicRow)>> {
    let Some(source_id) = &page.source_id else { return Ok(None) };
    let source = Source::find(connection, space_id, source_id).await?;
    let views = views_of(connection, user_id, space_id, &source.database_id).await?;
    let visible = visible_in(&views, &source);
    let mut calculator = Calculator::new(connection, space_id, source.clone(), calendar, false).await?;
    let row = public_rows(connection, vec![page.clone()], &source, &visible, &mut calculator)
        .await?
        .pop();
    Ok(row.map(|row| (PublicSource::of(&source, &visible), row)))
}

/// The properties with files that visitors see on the databases that are public.
pub async fn public_properties(
    connection: &mut MySqlConnection,
    (user_id, space_id): (&str, &str),
    database_id: &str,
) -> Result<HashSet<Uuid>> {
    let views = views_of(connection, user_id, space_id, database_id).await?;
    let sources = sources_of(connection, space_id, database_id).await?;
    let visible = sources
        .iter()
        .filter(|source| source.trashed_at.is_none())
        .flat_map(|source| visible_in(&views, source));
    Ok(visible.collect())
}

async fn public_rows(
    connection: &mut MySqlConnection,
    pages: Vec<Page>,
    source: &Source,
    visible: &HashSet<Uuid>,
    calculator: &mut Calculator,
) -> Result<Vec<PublicRow>> {
    let ids: Vec<_> = pages.iter().map(|page| &*page.id).collect();
    let mut values = values_of(connection, &ids).await?;
    for values in values.values_mut() {
        values.retain(|id, _| visible.contains(id));
    }
    let page_ids: Vec<_> = pages.iter().map(|page| page.id.clone()).collect();
    calculator
        .add_to(connection, source, &mut values, &page_ids, |id| visible.contains(&id))
        .await?;
    name_people(connection, values.values_mut()).await?;
    for value in values.values_mut().flat_map(|values| values.values_mut()) {
        // When the user wants to hear of something is nobody else's business.
        if let Value::Date(date) = value {
            date.reminder = None;
        }
    }
    let has = |kind: PropertyType| {
        source
            .living()
            .any(|property| property.kind == kind && is_visible(property, visible))
    };
    let shows_people = has(PropertyType::CreatedBy) || has(PropertyType::EditedBy);
    let mut people = HashMap::new();
    if shows_people {
        let writers = sqlx::query!(
            "SELECT page.id, creator.name AS created_by, editor.name AS updated_by FROM memo_page AS page
             LEFT JOIN user AS creator ON creator.id = page.created_by LEFT JOIN user AS editor ON editor.id = page.updated_by
             WHERE page.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            Json(&ids)
        );
        let writers = writers.fetch_all(connection).await?;
        people.extend(writers.into_iter().map(|row| (row.id, (row.created_by, row.updated_by))));
    }
    drop(ids);
    let rows = pages.into_iter().map(|page| {
        let (created_by, updated_by) = people.remove(&page.id).unwrap_or_default();
        PublicRow {
            values: values.remove(&page.id).unwrap_or_default(),
            item_number: page.item_number.filter(|_| has(PropertyType::UniqueId)),
            created_at: has(PropertyType::CreatedTime).then_some(page.created_at),
            created_by: created_by.filter(|_| has(PropertyType::CreatedBy)),
            updated_at: has(PropertyType::EditedTime).then_some(page.updated_at),
            updated_by: updated_by.filter(|_| has(PropertyType::EditedBy)),
            id: page.id,
            title: page.title,
            icon: page.icon,
            cover: page.cover,
            related: HashMap::new(),
        }
    });
    Ok(rows.collect())
}

impl Memo {
    /// Finds the rows of a view for a visitor. Whether they may see the view is up to the publication.
    pub(in crate::memo) async fn rows_for_visitors(
        &self,
        (user_id, space_id): (&str, &str),
        view: &View,
        query: VisitorQuery,
    ) -> Result<RowsFound<PublicRow>> {
        let calendar = self.calendar(user_id, query.time_zone).await?;
        let mut connection = self.database.acquire().await?;
        let source_id = view.source_id.as_deref().ok_or(AppError::MemoViewNotFound)?;
        let source = Source::find(&mut connection, space_id, source_id).await?;
        let visible = visible_in([view], &source);
        let mut calculator = Calculator::new(&mut connection, space_id, source.clone(), calendar, false).await?;
        let seen = calculator.seen(&source);
        let plan = Plan::for_visitors(query, view, &seen, &visible, calendar)?;
        let found = find_rows(&mut connection, (user_id, space_id), &seen, &plan, &mut calculator, true).await?;
        drop(connection);
        let pages = self.pages_in_order(space_id, &found.all()).await?;
        let mut connection = self.database.acquire().await?;
        let rows = public_rows(&mut connection, pages, &source, &visible, &mut calculator).await?;
        Ok(found.with_rows(&rows.into_iter().map(|row| (row.id.clone(), row)).collect()))
    }

    /// Finds a view, with the database that its rows are in.
    pub(in crate::memo) async fn view_with_database(&self, user_id: &str, space_id: &str, id: Uuid) -> Result<(View, String)> {
        let mut connection = self.database.acquire().await?;
        let mut view = View::find(&mut connection, user_id, space_id, &id.to_string()).await?;
        let source_id = view.source_id.as_deref().ok_or(AppError::MemoViewNotFound)?;
        let source = Source::find(&mut connection, space_id, source_id).await?;
        // Whoever answers a form does not see what others have answered.
        if source.trashed_at.is_some() || view.kind == ViewKind::Form {
            return Err(AppError::MemoViewNotFound);
        }
        // Otherwise the view stands in a text.
        if let Some(block_id) = &view.block_id {
            match View::find(&mut connection, user_id, space_id, block_id).await {
                Ok(dashboard) => view.config.join_dashboard(&dashboard.config, &source),
                Err(AppError::MemoViewNotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok((view, source.database_id))
    }
}
