//! Relations lead from rows to rows. One side is stored, and the source on the other side can show the same from there.

use std::collections::{BTreeMap, HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Source,
    calculate::Schema,
    property::{FormulaText, NewMirror, NewProperty, Property, PropertyConfig, PropertyType, RelationTarget, Rollup, free_name},
    row::Row,
    settings::Sprints,
    value::{self, Value, ValueChanges, Values, all_values_of},
};
use crate::{
    error::{AppError, Result},
    memo::{
        Memo, Operation,
        access::{Role, roles},
        page::{Icon, Page},
        search::Offset,
        tree::Editor,
    },
    time::Timestamp,
};

/// How many rows a relation gets or loses with one request.
const MAX_CHANGED: usize = 500;
/// How many rows one row can lead to. See also what fits into a value.
const MAX_RELATED: usize = 1000;
const MAX_LIMIT: u32 = 100;

/// Rows that a relation is to lead to, and rows that it is not to lead to anymore. The others stay, whoever has added them.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Validate)]
#[serde(default)]
pub struct RelationChange {
    #[garde(length(max = MAX_CHANGED))]
    add: Vec<Uuid>,
    #[garde(length(max = MAX_CHANGED))]
    remove: Vec<Uuid>,
}

/// A row that a relation leads to.
#[derive(Debug, Serialize)]
pub struct RelatedPage {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedPages {
    count: usize,
    items: Vec<RelatedPage>,
    next_cursor: Option<Offset>,
}

/// The living other side of a relation.
struct Mirror {
    id: String,
    source_id: String,
    config: Json<PropertyConfig>,
}

fn difference<'a>(one: &'a [Uuid], other: &'a [Uuid]) -> impl Iterator<Item = String> + 'a {
    let other: HashSet<_> = other.iter().collect();
    one.iter().filter(move |id| !other.contains(id)).map(Uuid::to_string)
}

impl Editor<'_> {
    /// Makes sure that a property leads somewhere, and writes a formula with the ids of what it reads.
    pub(super) async fn check_references(&mut self, source_id: &str, property: &Property) -> Result<()> {
        if let Some(RelationTarget { source_id }) = property.config.relation {
            let target = self.open_source(&source_id.to_string()).await?;
            return target.map(|_| ()).ok_or(AppError::MemoSourceNotFound);
        }
        let source = self.source(source_id).await?;
        let schema = Schema::around(self.connection, &self.space.id, source).await?;
        let expression = schema.checked(property).map_err(|_| AppError::MemoFormulaInvalid)?;
        let config = PropertyConfig {
            formula: expression.map(|expression| FormulaText { expression }),
            ..property.config.clone()
        };
        self.set_config(&property.id, &config).await
    }

    async fn set_config(&mut self, id: &str, config: &PropertyConfig) -> Result<()> {
        sqlx::query!("UPDATE memo_property SET config = ? WHERE id = ?", Json(config), id)
            .execute(&mut *self.connection)
            .await?;
        Ok(())
    }

    async fn mirror(&mut self, relation_id: &str) -> Result<Option<Mirror>> {
        let mirror = sqlx::query_as!(
            Mirror,
            r#"SELECT id, source_id, config AS "config!: Json<PropertyConfig>" FROM memo_property WHERE mirror_of = ? AND deleted_at IS NULL"#,
            relation_id
        );
        Ok(mirror.fetch_optional(&mut *self.connection).await?)
    }

    async fn record_other_source(&mut self, id: &str) -> Result<()> {
        let source = self.source(id).await?;
        self.space.record_source(self.connection, &source.id, &source.database_id).await?;
        Ok(())
    }

    /// Lets the source that a relation leads to show it from there.
    pub(super) async fn add_mirror(&mut self, source_id: &str, relation: &Property, new: &NewMirror) -> Result<()> {
        if let Some(known) = self.mirror(&relation.id).await? {
            // The same request again.
            return if known.id == new.id.to_string() {
                Ok(())
            } else {
                Err(AppError::MemoPropertyConfig)
            };
        }
        let RelationTarget { source_id: target_id } = relation.config.relation.ok_or(AppError::MemoPropertyConfig)?;
        let target = self.unlocked(&target_id.to_string()).await?;
        target.check_room()?;
        target.check_name(&new.name, None)?;
        self.forget_old_properties(&target.id).await?;
        let mirror = NewProperty {
            id: new.id,
            config: PropertyConfig {
                relation: source_id.parse().ok().map(|source_id| RelationTarget { source_id }),
                ..PropertyConfig::default()
            },
            ..NewProperty::plain(new.name.clone(), PropertyType::Relation)
        };
        self.insert_property(&target.id, &mirror, target.end_of_properties()).await?;
        sqlx::query!(
            "UPDATE memo_property SET mirror_of = ? WHERE id = ?",
            relation.id,
            new.id.to_string()
        )
        .execute(&mut *self.connection)
        .await?;
        self.record_other_source(&target.id).await?;
        self.record_targets(&relation.id).await
    }

    /// Notes that the rows have changed that a relation leads to.
    async fn record_targets(&mut self, relation_id: &str) -> Result<()> {
        let ids = sqlx::query_scalar!(
            r#"SELECT DISTINCT target_page_id AS "id!" FROM memo_value WHERE property_id = ? AND target_page_id IS NOT NULL"#,
            relation_id
        );
        let ids = ids.fetch_all(&mut *self.connection).await?;
        Ok(self.record_all(&ids).await?)
    }

    /// Takes the other side of a relation away, if there is one.
    pub(super) async fn delete_mirror(&mut self, relation_id: &str, now: Timestamp) -> Result<()> {
        let Some(mirror) = self.mirror(relation_id).await? else {
            return Ok(());
        };
        sqlx::query!("UPDATE memo_property SET deleted_at = ? WHERE id = ?", now, mirror.id)
            .execute(&mut *self.connection)
            .await?;
        self.fit_views(&mirror.source_id).await?;
        self.record_other_source(&mirror.source_id).await
    }

    /// Brings the other side of a relation back that was deleted together with it, or the relation itself for its other side.
    pub(super) async fn restore_other_side(&mut self, property: &Property) -> Result<()> {
        let other = sqlx::query!(
            r#"SELECT id, source_id, deleted_at FROM memo_property
               WHERE deleted_at IS NOT NULL AND (id = ? OR (mirror_of = ? AND deleted_at = ?))"#,
            property.mirror_of,
            property.id,
            property.deleted_at
        );
        if let Some(relation_id) = &property.mirror_of {
            let others = sqlx::query_scalar!(
                "SELECT COUNT(*) FROM memo_property WHERE mirror_of = ? AND deleted_at IS NULL AND id <> ?",
                relation_id,
                property.id
            );
            // Somebody has given the relation another one since.
            if others.fetch_one(&mut *self.connection).await? > 0 {
                return Err(AppError::MemoPropertyConfig);
            }
        }
        let Some(other) = other.fetch_optional(&mut *self.connection).await? else {
            return Ok(());
        };
        let source = self.source(&other.source_id).await?;
        source.check_room()?;
        let known = source.properties.iter().find(|property| property.id == other.id);
        let name = known.map_or_default(|known| free_name(&known.name, |name| source.has_name(name)));
        sqlx::query!("UPDATE memo_property SET deleted_at = NULL, name = ? WHERE id = ?", name, other.id)
            .execute(&mut *self.connection)
            .await?;
        self.record_other_source(&source.id).await?;
        let relation_id = property.mirror_of.as_deref().unwrap_or(&property.id);
        self.record_rows_with(relation_id).await?;
        self.record_targets(relation_id).await
    }

    /// Lets the copy of the other side of a relation be a relation of its own, which leads to the same rows.
    pub(super) async fn copy_mirrored(&mut self, relation_id: &str, copy_id: Uuid) -> Result<()> {
        sqlx::query!(
            "INSERT INTO memo_value (page_id, property_id, position, target_page_id)
             SELECT page_id, ?, place - 1, target_id FROM (
                 SELECT value.target_page_id AS page_id, value.page_id AS target_id,
                        ROW_NUMBER() OVER (PARTITION BY value.target_page_id ORDER BY origin.position, origin.id) AS place
                 FROM memo_value AS value
                 JOIN memo_property AS original ON original.id = value.property_id
                 JOIN memo_page AS origin ON origin.id = value.page_id AND origin.source_id = original.source_id
                 WHERE value.property_id = ?
             ) AS mirrored WHERE place <= ?",
            copy_id.to_string(),
            relation_id,
            MAX_RELATED as u64
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    /// Those of some pages that are rows of the source that a relation leads to.
    pub(super) async fn possible_targets(&mut self, relation: &Property, ids: &[Uuid]) -> Result<HashSet<Uuid>> {
        let Some(target) = relation.config.relation.filter(|_| !ids.is_empty()) else {
            return Ok(HashSet::new());
        };
        let known = sqlx::query_scalar!(
            "SELECT id FROM memo_page
             WHERE space_id = ? AND source_id = ? AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            self.space.id,
            target.source_id.to_string(),
            Json(ids)
        );
        let known = known.fetch_all(&mut *self.connection).await?;
        Ok(known.iter().filter_map(|id| id.parse().ok()).collect())
    }

    /// Changes what several rows have in a stored relation. Returns the rows that it does not lead to anymore.
    async fn rewrite(&mut self, relation_id: &str, page_ids: &[String], change: impl Fn(&str, &mut Vec<String>)) -> Result<Vec<String>> {
        let known = sqlx::query!(
            r#"SELECT page_id, target_page_id AS "target_id!" FROM memo_value
               WHERE property_id = ? AND target_page_id IS NOT NULL
                 AND page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS changed)
               ORDER BY page_id, position"#,
            relation_id,
            Json(page_ids)
        );
        let mut rows: BTreeMap<_, Vec<String>> = page_ids.iter().map(|id| (id.clone(), Vec::new())).collect();
        for value in known.fetch_all(&mut *self.connection).await? {
            rows.entry(value.page_id).or_default().push(value.target_id);
        }
        let mut lost = Vec::new();
        let mut values = Vec::new();
        for (page_id, mut targets) in rows {
            let before = targets.clone();
            change(&page_id, &mut targets);
            if targets.len() > MAX_RELATED {
                return Err(AppError::MemoLimitReached);
            }
            lost.extend(before.into_iter().filter(|id| !targets.contains(id)));
            let targets = targets.iter().filter_map(|id| id.parse().ok()).collect();
            values.push((page_id, relation_id.to_owned(), Value::Relation(targets)));
        }
        sqlx::query!(
            "DELETE FROM memo_value WHERE property_id = ? AND page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS changed)",
            relation_id,
            Json(page_ids)
        )
        .execute(&mut *self.connection)
        .await?;
        value::insert(self.connection, values).await?;
        Ok(lost)
    }

    /// Changes the relation of other rows, because this row shows it from the other side.
    pub(super) async fn write_mirrored(&mut self, page_id: &str, mirror: &Property, old: &[Uuid], new: &[Uuid]) -> Result<()> {
        let relation_id = mirror.mirror_of.as_deref().unwrap_or_default();
        let relation = sqlx::query_scalar!(
            r#"SELECT config AS "config!: Json<PropertyConfig>" FROM memo_property WHERE id = ?"#,
            relation_id
        );
        let is_single = relation.fetch_one(&mut *self.connection).await?.is_single == Some(true);
        let added: HashSet<_> = difference(new, old).collect();
        let changed: Vec<_> = added.iter().cloned().chain(difference(old, new)).collect();
        let change = |id: &str, targets: &mut Vec<String>| {
            if !added.contains(id) {
                targets.retain(|target| target != page_id);
                return;
            }
            if is_single {
                targets.clear();
            }
            if !targets.iter().any(|target| target == page_id) {
                targets.push(page_id.to_owned());
            }
        };
        let mut concerned = self.rewrite(relation_id, &changed, change).await?;
        concerned.extend(changed);
        concerned.retain(|id| id != page_id);
        Ok(self.record_all(&concerned).await?)
    }

    /// Lets the rows know that a relation has begun or ended to lead to them.
    pub(super) async fn follow(&mut self, page_id: &str, relation: &Property, old: &[Uuid], new: &[Uuid]) -> Result<()> {
        let Some(mirror) = self.mirror(&relation.id).await? else {
            return Ok(());
        };
        let added: Vec<_> = difference(new, old).collect();
        let mut concerned: Vec<_> = difference(old, new).chain(added.iter().cloned()).collect();
        if mirror.config.is_single == Some(true) && !added.is_empty() {
            let others = sqlx::query_scalar!(
                "SELECT DISTINCT page_id FROM memo_value
                 WHERE property_id = ? AND page_id <> ? AND target_page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS added)",
                relation.id,
                page_id,
                Json(&added)
            );
            let others = others.fetch_all(&mut *self.connection).await?;
            if !others.is_empty() {
                self.rewrite(&relation.id, &others, |_, targets| targets.retain(|id| !added.contains(id)))
                    .await?;
                concerned.extend(others);
            }
        }
        concerned.sort_unstable();
        concerned.dedup();
        concerned.retain(|id| id != page_id);
        Ok(self.record_all(&concerned).await?)
    }

    /// Lets a relation of one row lead to more or fewer rows.
    pub(in crate::memo) async fn change_relation(&mut self, page_id: Uuid, property_id: Uuid, change: RelationChange) -> Result<Page> {
        let page = Page::find(self.connection, &self.space.id, &page_id.to_string()).await?;
        let source = self.source(page.source_id.as_deref().ok_or(AppError::MemoNoRow)?).await?;
        let property = source.property(property_id)?;
        if property.kind != PropertyType::Relation {
            return Err(AppError::MemoValueInvalid);
        }
        let mut values = all_values_of(self.connection, &[&page.id]).await?;
        let known = values.remove(&page.id).and_then(|mut values| values.remove(&property_id));
        let known = known.map_or_default(|known| known.related().to_vec());
        // Rows may have left the source since.
        let possible = self.possible_targets(property, &known).await?;
        let mut targets: Vec<_> = known.into_iter().filter(|id| possible.contains(id)).collect();
        targets.retain(|id| !change.remove.contains(id));
        for id in change.add {
            if !targets.contains(&id) {
                targets.push(id);
            }
        }
        if property.config.is_single == Some(true) && targets.len() > 1 {
            targets.drain(..targets.len() - 1);
        }
        let changes = ValueChanges::from([(property_id, Some(Value::Relation(targets)))]);
        self.set_values(page_id, changes).await
    }

    /// Lets what a copied database refers to be the copies, as far as they were copied together.
    pub(in crate::memo) async fn copy_references(&mut self, database_id: &str, copy_id: &str, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        let sources = super::sources_of(self.connection, &self.space.id, copy_id).await?;
        // Somebody may have changed the copy since the same request was sent before.
        let originals = super::sources_of(self.connection, &self.space.id, database_id).await?;
        for property in originals
            .iter()
            .filter(|source| source.trashed_at.is_none())
            .flat_map(Source::living)
        {
            if !matches!(property.kind, PropertyType::Relation | PropertyType::Rollup | PropertyType::Formula) {
                continue;
            }
            let id = name(&property.id).to_string();
            let copy = sources.iter().flat_map(Source::living).find(|copy| copy.id == id);
            if !copy.is_some_and(|copy| copy.config == property.config && copy.mirror_of.is_none()) {
                continue;
            }
            let mut wanted = Vec::new();
            wanted.extend(property.config.relation.map(|relation| relation.source_id));
            wanted.extend(
                property
                    .config
                    .rollup
                    .iter()
                    .flat_map(|rollup| [rollup.relation_id, rollup.property_id]),
            );
            wanted.extend(property.mirror_of.as_ref().and_then(|id| id.parse::<Uuid>().ok()));
            let expression = property.config.formula.as_ref().map(|formula| &*formula.expression);
            wanted.extend(expression.into_iter().flat_map(uuids));
            let copies: HashMap<_, _> = wanted.into_iter().map(|id| (name(&id.to_string()).to_string(), id)).collect();
            let there = sqlx::query_scalar!(
                r#"SELECT wanted.id AS "id!" FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted
                   WHERE EXISTS (SELECT 1 FROM memo_source WHERE id = wanted.id) OR EXISTS (SELECT 1 FROM memo_property WHERE id = wanted.id)"#,
                Json(copies.keys().collect::<Vec<_>>())
            );
            let there = there.fetch_all(&mut *self.connection).await?;
            let copied: HashMap<_, _> = there
                .into_iter()
                .filter_map(|copy| Some((*copies.get(&copy)?, copy.parse().ok()?)))
                .collect();
            let config = property.config.renamed(&copied);
            self.set_config(&id, &config).await?;
            let mirror_of = property.mirror_of.as_ref().and_then(|id| copied.get(&id.parse().ok()?));
            sqlx::query!(
                "UPDATE memo_property SET mirror_of = ? WHERE id = ?",
                mirror_of.map(Uuid::to_string),
                id
            )
            .execute(&mut *self.connection)
            .await?;
        }
        for copy in &sources {
            self.copy_sprints(copy, name).await?;
        }
        Ok(())
    }

    /// Lets the copy of a source look for its sprints in their copy, if they were copied together.
    async fn copy_sprints(&mut self, copy: &Source, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        let Some(sprints) = copy.settings.sprints else { return Ok(()) };
        let [date_id, status_id] = [sprints.date_id, sprints.status_id].map(|id| name(&id.to_string()));
        let copied = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_property WHERE id IN (?, ?)",
            date_id.to_string(),
            status_id.to_string()
        );
        if copied.fetch_one(&mut *self.connection).await? < 2 {
            return Ok(());
        }
        let mut settings = copy.settings.clone();
        settings.sprints = Some(Sprints {
            date_id,
            status_id,
            ..sprints
        });
        sqlx::query!("UPDATE memo_source SET settings = ? WHERE id = ?", settings, copy.id)
            .execute(&mut *self.connection)
            .await?;
        Ok(())
    }

    /// Where the relations of a copied row lead: to the copies, as far as there are any.
    pub(super) async fn copy_targets(&mut self, values: &mut Values, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        let copies: HashMap<Uuid, Uuid> = values
            .values()
            .flat_map(Value::related)
            .map(|id| (name(&id.to_string()), *id))
            .collect();
        if copies.is_empty() {
            return Ok(());
        }
        let there = sqlx::query_scalar!(
            "SELECT id FROM memo_page WHERE space_id = ? AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            self.space.id,
            Json(copies.keys().collect::<Vec<_>>())
        );
        let there = there.fetch_all(&mut *self.connection).await?;
        let there = there.iter().filter_map(|id| id.parse().ok());
        let copied: HashMap<_, Uuid> = there.filter_map(|copy| Some((*copies.get(&copy)?, copy))).collect();
        for value in values.values_mut() {
            if let Value::Relation(ids) = value {
                for id in ids {
                    *id = copied.get(id).copied().unwrap_or(*id);
                }
            }
        }
        Ok(())
    }
}

/// The ids in a formula.
fn uuids(expression: &str) -> Vec<Uuid> {
    expression.split('"').filter_map(|part| part.parse().ok()).collect()
}

impl PropertyConfig {
    /// The same with other names for what it refers to.
    fn renamed(&self, names: &HashMap<Uuid, Uuid>) -> Self {
        let name = |id: Uuid| names.get(&id).copied().unwrap_or(id);
        Self {
            relation: self.relation.map(|relation| RelationTarget {
                source_id: name(relation.source_id),
            }),
            rollup: self.rollup.map(|rollup| Rollup {
                relation_id: name(rollup.relation_id),
                property_id: name(rollup.property_id),
                ..rollup
            }),
            formula: self.formula.as_ref().map(|formula| {
                let parts = formula.expression.split('"');
                let parts = parts.map(|part| part.parse().map_or_else(|_| part.to_owned(), |id| name(id).to_string()));
                FormulaText {
                    expression: parts.collect::<Vec<_>>().join("\""),
                }
            }),
            ..self.clone()
        }
    }
}

impl Memo {
    /// See [`Editor::change_relation`].
    pub async fn change_relation(&self, user_id: &str, page_id: Uuid, property_id: Uuid, change: RelationChange) -> Result<Row> {
        let operation = Operation::ChangeRelation {
            page_id,
            property_id,
            change,
        };
        let page = self.change(user_id, operation).await?;
        self.row(user_id, page).await
    }

    /// Lists every row that a relation leads to, without those in the trash.
    pub async fn related(&self, user_id: &str, page_id: Uuid, property_id: Uuid, cursor: Option<Offset>) -> Result<RelatedPages> {
        let (page, opened) = self.open_page(user_id, &page_id.to_string(), Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        let source_id = page.source_id.as_deref().ok_or(AppError::MemoNoRow)?;
        let source = Source::find(&mut connection, &opened.space.id, source_id).await?;
        if source.property(property_id)?.kind != PropertyType::Relation {
            return Err(AppError::MemoValueInvalid);
        }
        let mut values = all_values_of(&mut connection, &[&page.id]).await?;
        let value = values.remove(&page.id).and_then(|mut values| values.remove(&property_id));
        let ids: Vec<_> = value.iter().flat_map(Value::related).collect();
        let pages = sqlx::query_as!(
            RelatedPage,
            r#"SELECT page.id, page.title, page.icon AS "icon: Json<Icon>"
               FROM JSON_TABLE(?, '$[*]' COLUMNS (place FOR ORDINALITY, id varchar(36) PATH '$')) AS wanted
               JOIN memo_page AS page ON page.id = wanted.id
               WHERE page.trashed_at IS NULL ORDER BY wanted.place"#,
            Json(ids)
        );
        let mut pages = pages.fetch_all(&mut *connection).await?;
        if !opened.is_own() {
            let ids: Vec<_> = pages.iter().map(|page| &*page.id).collect();
            let visible = roles(&mut connection, user_id, &ids).await?;
            pages.retain(|page| visible.contains_key(&page.id));
        }
        let Offset(place) = cursor.unwrap_or_default();
        let end = place.saturating_add(MAX_LIMIT);
        Ok(RelatedPages {
            count: pages.len(),
            next_cursor: (pages.len() > end as usize).then_some(Offset(end)),
            items: pages.into_iter().skip(place as usize).take(MAX_LIMIT as usize).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_what_a_formula_reads() {
        let (one, other, copy) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let config = PropertyConfig {
            formula: Some(FormulaText {
                expression: format!("prop(\"{one}\") + \"{one} 원\" + prop(\"{other}\")"),
            }),
            ..PropertyConfig::default()
        };
        let renamed = config.renamed(&HashMap::from([(one, copy)])).formula.unwrap().expression;
        assert_eq!(renamed, format!("prop(\"{copy}\") + \"{one} 원\" + prop(\"{other}\")"));
        assert_eq!(uuids(&renamed), [copy, other]);
    }
}
