//! Rows are pages. Here they come into a source, leave it, and get what they have in its properties.

use std::collections::{BTreeMap, HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    MAX_ROWS, Source,
    property::{NewOption, PropertyType},
    task::added,
    value::{self, Value, ValueChanges, Values, Verification, all_values_of, files_of, values_of},
};
use crate::{
    error::{AppError, Result, retry_locked},
    memo::{
        Memo,
        access::{Role, hidden_rows, show_to},
        activity::ActivityKind,
        automation::Touch,
        comment::Naming,
        file,
        filter::Calendar,
        mutation::split,
        notification::Kind,
        page::{Page, PageKind},
        schedule::{self, Origin, Part, Wanted},
        sharing::members_of,
        space::Space,
        tree::Editor,
    },
    time::Timestamp,
};

/// How many rows change with one request.
const MAX_CHANGED: usize = 500;
const MAX_VALUES: usize = 200;

/// A page together with what it has in the properties of its source.
#[derive(Clone, Debug, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub(super) page: Page,
    pub(super) values: Values,
}

impl Row {
    pub fn into_values(self) -> Values {
        self.values
    }
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct RowChanges {
    #[garde(length(min = 1, max = MAX_CHANGED), dive)]
    rows: Vec<RowChange>,
}

impl RowChanges {
    fn page_ids(&self) -> impl Iterator<Item = Uuid> {
        self.rows.iter().map(|row| row.page_id)
    }
}

/// What makes a row of a template.
pub struct TemplateFilling {
    pub template_id: Uuid,
    /// What the request says about the row. It counts more than the template.
    pub values: ValueChanges,
    pub calendar: Calendar,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct RowChange {
    page_id: Uuid,
    #[garde(length(max = MAX_VALUES))]
    values: ValueChanges,
}

impl Editor<'_> {
    /// Puts a page into a source, which gives it a number of its own.
    pub(in crate::memo) async fn enter(&mut self, page_id: &str, source: &Source, is_template: bool) -> Result<()> {
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_page WHERE source_id = ? AND trashed_at IS NULL",
            source.id
        );
        if count.fetch_one(&mut *self.connection).await? >= MAX_ROWS {
            return Err(AppError::MemoLimitReached);
        }
        if is_template {
            // Only rows have a number.
            sqlx::query!(
                "UPDATE memo_page SET source_id = ?, is_template = TRUE WHERE id = ?",
                source.id,
                page_id
            )
            .execute(&mut *self.connection)
            .await?;
            return Ok(());
        }
        sqlx::query!(
            "UPDATE memo_source SET last_item_number = last_item_number + 1 WHERE id = ?",
            source.id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!(
            "UPDATE memo_page SET source_id = ?, item_number = (SELECT last_item_number FROM memo_source WHERE id = ?) WHERE id = ?",
            source.id,
            source.id,
            page_id
        )
        .execute(&mut *self.connection)
        .await?;
        self.touch(page_id, &source.id, true, HashMap::new());
        Ok(())
    }

    /// Notes what has happened to a row, for the automations of its source.
    pub(in crate::memo) fn touch(&mut self, page_id: &str, source_id: &str, is_new: bool, before: HashMap<Uuid, Option<Value>>) {
        self.space.touches.push(Touch {
            source_id: source_id.to_owned(),
            page_id: page_id.to_owned(),
            actor: Some(self.user_id.to_owned()),
            is_new,
            before,
        });
    }

    /// The same for the title, which counts as the property that shows it.
    pub(in crate::memo) async fn touch_title(&mut self, page_id: &str, source_id: &str, before: String) -> sqlx::Result<()> {
        let property = sqlx::query_scalar!("SELECT id FROM memo_property WHERE source_id = ? AND type = 'title'", source_id);
        let property = property.fetch_optional(&mut *self.connection).await?;
        if let Some(id) = property.and_then(|id| id.parse().ok()) {
            self.touch(page_id, source_id, false, HashMap::from([(id, Some(Value::Text(before)))]));
        }
        Ok(())
    }

    /// Takes a page out of its source. What it has in the properties stays, in case that it comes back.
    pub(in crate::memo) async fn leave(&mut self, page_id: &str) -> Result<()> {
        sqlx::query!("UPDATE memo_page SET source_id = NULL, item_number = NULL WHERE id = ?", page_id)
            .execute(&mut *self.connection)
            .await?;
        Ok(())
    }

    /// Gives a new row what somebody has written for it, and the defaults of the properties that they have left out.
    pub(in crate::memo) async fn fill(&mut self, page_id: &str, source: &Source, given: ValueChanges) -> Result<()> {
        let defaults = source
            .living()
            .filter_map(|property| Some((property.id.parse().ok()?, Some(property.default_value()?))));
        let mut changes: ValueChanges = defaults.collect();
        changes.extend(given);
        let (before, after) = self.write_values(page_id, source, changes).await?;
        self.tell_assigned(page_id, source, &before, &after).await
    }

    /// Tells users that a row is theirs now.
    async fn tell_assigned(&mut self, page_id: &str, source: &Source, before: &Values, after: &Values) -> Result<()> {
        let mut assigned = Vec::new();
        for (id, value) in after {
            let Value::Person(ids) = value else { continue };
            let known = before.get(id);
            let is_new = |id: &&String| !matches!(known, Some(Value::Person(known)) if known.contains(id));
            let data = json!({ "propertyId": id, "text": source.property(*id)?.name });
            assigned.extend(ids.iter().filter(is_new).map(|id| (id.clone(), data.clone())));
        }
        if assigned.is_empty() {
            return Ok(());
        }
        let naming = Naming {
            page_id,
            owner_id: &self.space.user_id,
            user_id: self.user_id,
        };
        let notifications = naming.tell(self.connection, Kind::Assigned, assigned).await?;
        self.space.notifications.extend(notifications);
        Ok(())
    }

    /// Lets a row that was made of a template have what the template says, what it leaves open, and what somebody has written for it.
    pub(in crate::memo) async fn fill_from(
        &mut self,
        page_id: &str,
        filling: &TemplateFilling,
        name: &impl Fn(&str) -> Uuid,
    ) -> Result<()> {
        // The same request again, and somebody may have changed the row since then.
        if !self.values(page_id).await?.is_empty() {
            return Ok(());
        }
        let page = Page::find(self.connection, &self.space.id, page_id).await?;
        let Some(source_id) = page.source_id else { return Ok(()) };
        let source = self.source(&source_id).await?;
        let mut values = self.values(&filling.template_id.to_string()).await?;
        // A template that leads to itself means the row.
        self.copy_targets(&mut values, name).await?;
        let mut changes: ValueChanges = values.into_iter().map(|(id, value)| (id, Some(value))).collect();
        let open = source.settings.fillings(filling.template_id, self.user_id, filling.calendar);
        for (id, mut value) in open {
            // It still tells the user of the day as the template does.
            if let (Value::Date(date), Some(Some(Value::Date(written)))) = (&mut value, changes.get(&id)) {
                date.reminder.clone_from(&written.reminder);
            }
            changes.insert(id, Some(value));
        }
        // Properties may be gone since the template was made.
        changes.retain(|id, _| source.property(*id).is_ok_and(|property| property.kind.is_written()));
        changes.extend(filling.values.clone());
        self.fill(page_id, &source, changes).await
    }

    /// Takes over what a row had in another source, where the properties have the same name and type.
    pub(in crate::memo) async fn take_over(&mut self, page_id: &str, old: &Source, old_values: Values, source: &Source) -> Result<()> {
        let mut changes = ValueChanges::new();
        for (id, value) in old_values {
            let Ok(property) = old.property(id) else { continue };
            let name = property.name.to_lowercase();
            let is_same = |other: &&super::property::Property| {
                other.kind == property.kind && other.name.to_lowercase() == name && other.config.relation == property.config.relation
            };
            let Some(other) = source.living().find(is_same) else {
                continue;
            };
            let other_id: Uuid = other.id.parse().unwrap_or_default();
            // Another page of the same request may have made some already.
            let other = self.source(&source.id).await?.property(other_id)?.clone();
            let mut missing = Vec::new();
            let mut ids = HashMap::new();
            for option in &property.options {
                let Ok(option_id) = option.id.parse::<Uuid>() else { continue };
                let is_used = match &value {
                    Value::Select(id) | Value::Status(id) => *id == option_id,
                    Value::MultiSelect(ids) => ids.contains(&option_id),
                    _ => false,
                };
                if !is_used {
                    continue;
                }
                let known = other.option_named(&option.name).and_then(|known| known.id.parse().ok());
                let copy_id = known.unwrap_or_else(|| {
                    let option = NewOption {
                        color: option.color,
                        group: option.group,
                        ..NewOption::named(&option.name)
                    };
                    let id = option.id;
                    missing.push(option);
                    id
                });
                ids.insert(option_id, copy_id);
            }
            if !missing.is_empty() {
                self.insert_options(&other, &missing).await?;
                self.space.record_source(self.connection, &source.id, &source.database_id).await?;
            }
            if let Some(value) = value.with_options(|id| ids.get(&id).copied()) {
                changes.insert(other_id, Some(value));
            }
        }
        let source = self.source(&source.id).await?;
        self.write_values(page_id, &source, changes).await?;
        Ok(())
    }

    /// Lets a copy of a row have what the original has. What the properties and options are called comes from outside.
    pub(in crate::memo) async fn copy_values(&mut self, page_id: &str, copy_id: &str, name: &impl Fn(&str) -> Uuid) -> Result<()> {
        // The same request again, and somebody may have changed the copy since then.
        if !self.values(copy_id).await?.is_empty() {
            return Ok(());
        }
        let mut values = self.values(page_id).await?;
        let copy = Page::find(self.connection, &self.space.id, copy_id).await?;
        let Some(source_id) = copy.source_id else { return Ok(()) };
        let source = self.source(&source_id).await?;
        // The copy stands in the same source, unless the whole database was copied.
        let find = |id: Uuid| {
            let copied = name(&id.to_string());
            if source.property(id).is_ok() { id } else { copied }
        };
        let is_same = values.keys().any(|id| source.property(*id).is_ok());
        if is_same {
            for property in source.living() {
                let Some(target) = property.config.relation.filter(|_| property.mirror_of.is_some()) else {
                    continue;
                };
                let relation_id = property.mirror_of.as_deref().unwrap_or_default();
                let relation = self.property(&target.source_id.to_string(), relation_id).await?;
                // A row that leads to only one other one would leave the original for the copy.
                if relation.config.is_single == Some(true) {
                    values.remove(&property.id.parse().unwrap_or_default());
                }
            }
        } else {
            self.copy_targets(&mut values, name).await?;
            // The other side of the relation has them already, or gets them with its own copy.
            values.retain(|id, _| {
                source
                    .property(name(&id.to_string()))
                    .is_ok_and(|property| property.mirror_of.is_none())
            });
        }
        let changes = values.into_iter().filter_map(|(id, value)| {
            let value = if is_same {
                value
            } else {
                value.with_options(|id| Some(name(&id.to_string())))?
            };
            Some((find(id), Some(value)))
        });
        self.write_values(copy_id, &source, changes.collect()).await?;
        Ok(())
    }

    /// Makes sure that a row can have these values.
    async fn check_values(&mut self, source: &Source, changes: &ValueChanges) -> Result<()> {
        let mut files = HashSet::new();
        for (id, value) in changes {
            let property = source.property(*id)?;
            if !property.kind.is_written() {
                return Err(if property.kind == PropertyType::Title {
                    AppError::MemoTitleProperty
                } else {
                    AppError::MemoValueInvalid
                });
            }
            let Some(value) = value else { continue };
            if !value.fits(property) {
                return Err(AppError::MemoValueInvalid);
            }
            files.extend(value.files().iter().map(Uuid::to_string));
            if self.possible_targets(property, value.related()).await?.len() < value.related().len() {
                return Err(AppError::MemoValueInvalid);
            }
            // Whoever does not see the database could not do anything with it.
            if let Value::Person(ids) = value
                && ids.iter().any(|id| id != self.user_id && *id != self.space.user_id)
            {
                let members = members_of(self.connection, &source.database_id).await?;
                if ids.iter().any(|id| *id != self.space.user_id && !members.contains(id)) {
                    return Err(AppError::MemoValueInvalid);
                }
            }
        }
        if files.is_empty() {
            return Ok(());
        }
        let known = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_file WHERE space_id = ? AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)",
            self.space.id,
            Json(&files)
        );
        if known.fetch_one(&mut *self.connection).await? == i64::try_from(files.len()).unwrap_or(i64::MAX) {
            Ok(())
        } else {
            Err(AppError::MemoFileNotFound)
        }
    }

    /// Writes values into a row. Returns those that are different now, as they were and as they are.
    /// Lets the dates of a row tell the user of them.
    async fn write_reminders(&mut self, page_id: &str, before: &Values, after: &Values) -> Result<()> {
        let has_reminder = |value: &Value| matches!(value, Value::Date(date) if date.reminder.is_some());
        let ids = before
            .iter()
            .chain(after)
            .filter(|(_, value)| has_reminder(value))
            .map(|(id, _)| id.to_string());
        let ids: Vec<_> = ids.collect();
        if ids.is_empty() {
            return Ok(());
        }
        let wanted = after.iter().filter_map(|(id, value)| match value {
            Value::Date(date) => Some(Wanted {
                origin: Origin::Property(*id),
                from: date.from,
                time_zone: date.time_zone.clone(),
                reminder: date.reminder.clone()?,
            }),
            _ => None,
        });
        let wanted: Vec<_> = wanted.collect();
        schedule::write(self.connection, self.space, page_id, Part::Properties(&ids), &wanted).await?;
        Ok(())
    }

    async fn write_values(&mut self, page_id: &str, source: &Source, changes: ValueChanges) -> Result<(Values, Values)> {
        self.check_values(source, &changes).await?;
        let old = self.values(page_id).await?;
        let now = Timestamp::now();
        let changes = changes.into_iter().map(|(id, value)| {
            let value = value.filter(|value| !value.is_empty()).map(|value| match value {
                // Nobody can say it for somebody else.
                Value::Verification(verification) => Value::Verification(Verification {
                    by: Some(self.user_id.to_owned()),
                    at: Some(now),
                    ..verification
                }),
                value => value,
            });
            (id, value)
        });
        let changes: Vec<_> = changes.filter(|(id, value)| old.get(id) != value.as_ref()).collect();
        // What a relation shows from the other side is stored in the other rows.
        let is_stored = |id: &Uuid| source.property(*id).is_ok_and(|property| property.mirror_of.is_none());
        let ids: Vec<_> = changes
            .iter()
            .map(|(id, _)| id)
            .filter(|id| is_stored(id))
            .map(Uuid::to_string)
            .collect();
        if changes.is_empty() {
            return Ok((Values::new(), Values::new()));
        }
        sqlx::query!(
            "DELETE FROM memo_value WHERE page_id = ? AND property_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS changed)",
            page_id,
            Json(&ids)
        )
        .execute(&mut *self.connection)
        .await?;
        let before: Values = changes.iter().filter_map(|(id, _)| Some((*id, old.get(id)?.clone()))).collect();
        let after: Values = changes.into_iter().filter_map(|(id, value)| Some((id, value?))).collect();
        let new = after.iter().filter(|(id, _)| is_stored(id));
        let new = new.map(|(id, value)| (page_id.to_owned(), id.to_string(), value.clone()));
        value::insert(self.connection, new.collect()).await?;
        let changed: HashSet<_> = before.keys().chain(after.keys()).copied().collect();
        let was = changed.iter().map(|id| (*id, before.get(id).cloned())).collect();
        self.touch(page_id, &source.id, false, was);
        for id in changed {
            let property = source.property(id)?;
            if property.kind == PropertyType::Relation {
                let side = |values: &Values| values.get(&id).map_or_default(|value| value.related().to_vec());
                let (old, new) = (side(&before), side(&after));
                if source.settings.parent_id == Some(id) {
                    for parent_id in added(before.get(&id), after.get(&id)) {
                        self.check_lineage(&property.id, &parent_id, &[page_id.to_owned()]).await?;
                    }
                } else if source.settings.parent_id.map(|id| id.to_string()) == property.mirror_of && property.mirror_of.is_some() {
                    let parts = added(before.get(&id), after.get(&id));
                    self.check_lineage(property.mirror_of.as_deref().unwrap_or_default(), page_id, &parts)
                        .await?;
                }
                if property.mirror_of.is_some() {
                    self.write_mirrored(page_id, property, &old, &new).await?;
                } else {
                    self.follow(page_id, property, &old, &new).await?;
                }
            }
        }
        self.write_reminders(page_id, &before, &after).await?;
        let files: HashSet<_> = files_of(&before).chain(files_of(&after)).map(Uuid::to_string).collect();
        if !files.is_empty() {
            file::note_uses(self.connection, &Json(files.iter().collect())).await?;
        }
        Ok((before, after))
    }

    /// Changes what a row has in some properties, and leaves the others as they are.
    pub(in crate::memo) async fn set_values(&mut self, id: Uuid, changes: ValueChanges) -> Result<Page> {
        let page = Page::find(self.connection, &self.space.id, &id.to_string()).await?;
        let source_id = page.source_id.as_ref().ok_or(AppError::MemoNoRow)?;
        let source = self.source(source_id).await?;
        self.set_values_of(page, &source, changes).await
    }

    async fn set_values_of(&mut self, page: Page, source: &Source, changes: ValueChanges) -> Result<Page> {
        let (page, before, after) = self.set_only(page, source, changes).await?;
        for (id, changes) in self.shifted(&page.id, source, &before, &after).await? {
            let waiting = Page::find(self.connection, &self.space.id, &id).await?;
            self.set_only(waiting, source, changes).await?;
        }
        Ok(page)
    }

    /// Changes what one row has, and leaves those alone that wait for it. Returns what is different, as it was and as it is.
    async fn set_only(&mut self, page: Page, source: &Source, changes: ValueChanges) -> Result<(Page, Values, Values)> {
        if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        if page.is_read_only {
            return Err(AppError::MemoPageReadOnly);
        }
        let (before, after) = self.write_values(&page.id, source, changes).await?;
        if before.is_empty() && after.is_empty() {
            return Ok((page, before, after));
        }
        self.tell_assigned(&page.id, source, &before, &after).await?;
        sqlx::query!(
            "UPDATE memo_page SET updated_at = ?, updated_by = ?, revision = revision + 1 WHERE id = ?",
            Timestamp::now(),
            self.user_id,
            page.id
        )
        .execute(&mut *self.connection)
        .await?;
        let ids: HashSet<_> = before.keys().chain(after.keys()).copied().collect();
        // An empty side says that there was nothing, so that the history can tell it from what did not change.
        let side = |values: &Values| ids.iter().map(|id| (*id, values.get(id).cloned())).collect::<BTreeMap<_, _>>();
        let details = json!({ "from": side(&before), "to": side(&after) });
        self.note(&page.id, ActivityKind::ValuesChanged, Some(details)).await?;
        Ok((self.record(&page.id).await?, before, after))
    }

    /// Lets a row have again what it had in an older version, as far as its source still has a place for it.
    pub(in crate::memo) async fn bring_back(&mut self, id: Uuid, mut values: Values) -> Result<Page> {
        let page = Page::find(self.connection, &self.space.id, &id.to_string()).await?;
        let Some(source_id) = page.source_id.clone() else { return Ok(page) };
        let source = self.source(&source_id).await?;
        let mut changes = ValueChanges::new();
        for property in source.living().filter(|property| property.kind.is_written()) {
            let Ok(id) = property.id.parse() else { continue };
            let mut value = values.remove(&id);
            if let Some(Value::Relation(ids)) = &mut value {
                let possible = self.possible_targets(property, ids).await?;
                ids.retain(|id| possible.contains(id));
            }
            let one = ValueChanges::from([(id, value)]);
            // Its option or its files may be gone, and then it stays as it is.
            if self.check_values(&source, &one).await.is_ok() {
                changes.extend(one);
            }
        }
        self.set_values_of(page, &source, changes).await
    }

    /// Changes many rows of one source, or none of them.
    async fn change_rows(&mut self, source_id: Uuid, changes: RowChanges) -> Result<Vec<Row>> {
        let source = self.source(&source_id.to_string()).await?;
        let mut pages = Vec::with_capacity(changes.rows.len());
        for change in changes.rows {
            let page = Page::find(self.connection, &self.space.id, &change.page_id.to_string()).await?;
            if page.source_id.as_ref() != Some(&source.id) {
                return Err(AppError::MemoNoRow);
            }
            pages.push(self.set_values_of(page, &source, change.values).await?);
        }
        let ids: Vec<_> = pages.iter().map(|page| &*page.id).collect();
        let mut values = values_of(self.connection, &ids).await?;
        let rows = pages.into_iter().map(|page| Row {
            values: values.remove(&page.id).unwrap_or_default(),
            page,
        });
        Ok(rows.collect())
    }

    /// Turns a folder into a database. The pages in it become the rows, in the same order.
    pub(in crate::memo) async fn make_database(&mut self, id: Uuid) -> Result<Page> {
        let folder = Page::find(self.connection, &self.space.id, &id.to_string()).await?;
        folder.refuse_if_system()?;
        if folder.kind != PageKind::Folder {
            return Err(AppError::MemoNoFolder);
        }
        if folder.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        let below = sqlx::query!(
            r#"SELECT id, kind <> 'page' AS "is_folder!: bool" FROM memo_page WHERE parent_id = ? ORDER BY position, id"#,
            folder.id
        );
        let below = below.fetch_all(&mut *self.connection).await?;
        if below.iter().any(|page| page.is_folder) {
            return Err(AppError::MemoFolderHasFolders);
        }
        sqlx::query!(
            "UPDATE memo_page SET kind = 'database', revision = revision + 1 WHERE id = ?",
            folder.id
        )
        .execute(&mut *self.connection)
        .await?;
        let source_id = self.add_source(&folder.id, super::NewSource::first()).await?;
        let source = self.source(&source_id).await?;
        let ids: Vec<_> = below.into_iter().map(|page| page.id).collect();
        for id in &ids {
            self.enter(id, &source, false).await?;
        }
        self.record_all(&ids).await?;
        self.record(&folder.id).await
    }
}

impl Memo {
    pub async fn change_rows(&self, user_id: &str, source_id: Uuid, changes: RowChanges) -> Result<Vec<Row>> {
        let space = self.home(user_id, source_id, Role::ContentEditor).await?;
        if space.user_id != user_id {
            let mut connection = self.database.acquire().await?;
            let hidden = hidden_rows(&mut connection, user_id, &source_id.to_string()).await?;
            if changes.page_ids().any(|id| hidden.contains(&id.to_string())) {
                return Err(AppError::MemoPageNotFound);
            }
        }
        let mut rows = retry_locked(|| self.try_change_rows(user_id, &space.user_id, source_id, changes.clone())).await??;
        self.calculate(user_id, &space.id, &mut rows).await?;
        self.show_rows_to(user_id, &space, &mut rows).await?;
        Ok(rows)
    }

    /// Lets rows look as they do to somebody else.
    pub(super) async fn show_rows_to(&self, user_id: &str, space: &Space, rows: &mut [Row]) -> Result<()> {
        if space.user_id != user_id {
            let pages = rows.iter_mut().map(|row| &mut row.page);
            show_to(&mut *self.database.acquire().await?, user_id, pages).await?;
        }
        Ok(())
    }

    async fn try_change_rows(&self, user_id: &str, owner_id: &str, source_id: Uuid, changes: RowChanges) -> sqlx::Result<Result<Vec<Row>>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        match split(editor.change_rows(source_id, changes).await)? {
            Ok(rows) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.tell(&space);
                Ok(Ok(rows))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// See [`Editor::bring_back`].
    pub(in crate::memo) async fn restore_values(&self, user_id: &str, page_id: Uuid, values: &Values) -> Result<()> {
        let owner_id = self.open(user_id, &page_id.to_string(), Role::Editor).await?.space.user_id;
        let restore = async || {
            let mut transaction = self.database.begin().await?;
            let mut space = Space::lock(&mut transaction, &owner_id).await?;
            let mut editor = Editor {
                connection: &mut transaction,
                space: &mut space,
                user_id,
            };
            if let Err(refusal) = split(editor.bring_back(page_id, values.clone()).await)? {
                return Ok(Err(refusal));
            }
            space.save(&mut transaction).await?;
            transaction.commit().await?;
            self.tell(&space);
            sqlx::Result::Ok(Ok(()))
        };
        retry_locked(restore).await?
    }

    /// Changes one row, and tells what it has afterwards.
    pub async fn change_values(&self, user_id: &str, page_id: Uuid, values: ValueChanges) -> Result<Row> {
        let page = self.change(user_id, crate::memo::Operation::SetValues { page_id, values }).await?;
        self.row(user_id, page).await
    }

    /// A page with its values, and with what its source works out from them.
    pub(in crate::memo) async fn row(&self, user_id: &str, page: Page) -> Result<Row> {
        let space = self.open(user_id, &page.id, Role::Viewer).await?.space;
        let mut connection = self.database.acquire().await?;
        let mut values = values_of(&mut connection, &[&page.id]).await?;
        drop(connection);
        let values = values.remove(&page.id).unwrap_or_default();
        let mut rows = [Row { page, values }];
        self.calculate(user_id, &space.id, &mut rows).await?;
        let [row] = rows;
        Ok(row)
    }

    /// Everything that somebody has written into the properties of a page, if it is in a source.
    pub(in crate::memo) async fn values_of_page(&self, page: &Page) -> Result<Option<Values>> {
        if page.source_id.is_none() {
            return Ok(None);
        }
        let mut connection = self.database.acquire().await?;
        let mut values = all_values_of(&mut connection, &[&page.id]).await?;
        Ok(Some(values.remove(&page.id).unwrap_or_default()))
    }
}
