//! Rows as tasks: parts of others, rows that wait for others, and the ones that the user has to do.

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{Datelike, Days, TimeDelta, Weekday};
use serde::Serialize;
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Source,
    row::Row,
    settings::{Dependencies, Shift},
    value::{DateValue, Moment, Value, ValueChanges, Values, all_values_of, values_of},
};
use crate::{
    error::{AppError, Result},
    memo::{
        MAX_DEPTH, Memo,
        access::{Role, show_to},
        page::{Page, select_pages},
        search::Offset,
        tree::Editor,
    },
};

/// How many rows move because one of them did.
const MAX_SHIFTED: usize = 500;
const MAX_LIMIT: u32 = 100;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskList {
    /// They come from several sources, and the page of each knows from which.
    items: Vec<Row>,
    next_cursor: Option<Offset>,
}

impl Moment {
    fn moved(self, by: TimeDelta) -> Option<Self> {
        match self {
            Self::Day(day) => day.checked_add_signed(by).map(Self::Day),
            Self::Time(time) => {
                let time = time.utc().checked_add_signed(by)?;
                crate::time::Timestamp::checked(time).ok().map(Self::Time)
            }
        }
    }
}

impl DateValue {
    fn end(&self) -> Moment {
        self.to.unwrap_or(self.from)
    }

    fn moved(&self, by: TimeDelta) -> Option<Self> {
        Some(Self {
            from: self.from.moved(by)?,
            to: self.to.map(|to| to.moved(by)).map_or(Some(None), |to| to.map(Some))?,
            time_zone: self.time_zone.clone(),
            reminder: self.reminder.clone(),
        })
    }

    /// The same, but not beginning on a weekend where the clock hangs.
    fn after_weekend(self) -> Option<Self> {
        let zone = self.time_zone.as_ref().and_then(|zone| zone.parse().ok()).unwrap_or(chrono_tz::UTC);
        let days = match self.from.day_in(zone).weekday() {
            Weekday::Sat => 2,
            Weekday::Sun => 1,
            _ => return Some(self),
        };
        self.moved(TimeDelta::days(days))
    }
}

/// How far a row has to move that waits for another one.
fn distance(dependencies: Dependencies, before: &DateValue, after: &DateValue, waiting: &DateValue) -> TimeDelta {
    match dependencies.shift {
        Shift::Never => TimeDelta::zero(),
        Shift::KeepGaps => after.end().stored() - before.end().stored(),
        Shift::WhenOverlapping => {
            let end = after.end();
            // The last day is a whole one.
            let free = match end {
                Moment::Day(day) => Moment::Day(day.checked_add_days(Days::new(1)).unwrap_or(day)),
                Moment::Time(_) => end,
            };
            (free.stored() - waiting.from.stored()).max(TimeDelta::zero())
        }
    }
}

impl Editor<'_> {
    /// Makes sure that no row becomes a part of itself, however many rows are between.
    pub(super) async fn check_lineage(&mut self, relation_id: &str, parent_id: &str, parts: &[String]) -> Result<()> {
        let is_circular = sqlx::query_scalar!(
            r#"WITH RECURSIVE way (id, depth) AS (
                   SELECT CAST(? AS CHAR(36)), 1
                   UNION ALL
                   SELECT value.target_page_id, way.depth + 1 FROM memo_value AS value JOIN way ON value.page_id = way.id
                   WHERE value.property_id = ? AND value.target_page_id IS NOT NULL AND way.depth <= ?
               )
               SELECT 1 FROM way WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS parts) OR depth > ? LIMIT 1"#,
            parent_id,
            relation_id,
            MAX_DEPTH as u64,
            Json(parts),
            MAX_DEPTH as u64
        );
        if is_circular.fetch_optional(&mut *self.connection).await?.is_some() {
            Err(AppError::MemoTreeCycle)
        } else {
            Ok(())
        }
    }

    /// The rows that wait for some others.
    async fn waiting(&mut self, relation_id: Uuid, page_ids: &[String]) -> Result<Vec<(String, String)>> {
        let rows = sqlx::query!(
            r#"SELECT value.target_page_id AS "first_id!", value.page_id FROM memo_value AS value
               JOIN memo_page AS page ON page.id = value.page_id AND page.trashed_at IS NULL AND page.is_read_only = FALSE
               WHERE value.property_id = ?
                 AND value.target_page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS moved)
               ORDER BY page.position, page.id"#,
            relation_id.to_string(),
            Json(page_ids)
        );
        let rows = rows.fetch_all(&mut *self.connection).await?;
        Ok(rows.into_iter().map(|row| (row.first_id, row.page_id)).collect())
    }

    /// Finds the new dates of everything that waits for a row whose date has changed, directly or for another one of them.
    pub(super) async fn shifted(
        &mut self,
        page_id: &str,
        source: &Source,
        before: &Values,
        after: &Values,
    ) -> Result<Vec<(String, ValueChanges)>> {
        let Some(dependencies) = source
            .settings
            .dependencies
            .filter(|dependencies| dependencies.shift != Shift::Never)
        else {
            return Ok(Vec::new());
        };
        // The settings may name what is gone.
        if source.property(dependencies.date_id).is_err() || source.property(dependencies.relation_id).is_err() {
            return Ok(Vec::new());
        }
        let date = |values: &Values| match values.get(&dependencies.date_id) {
            Some(Value::Date(date)) => Some(date.clone()),
            _ => None,
        };
        let (Some(old), Some(new)) = (date(before), date(after)) else {
            return Ok(Vec::new());
        };
        let mut moved = HashMap::from([(page_id.to_owned(), (old, new))]);
        let mut order = Vec::new();
        let mut next = VecDeque::from([page_id.to_owned()]);
        while let Some(first) = next.pop_front() {
            let waiting = self.waiting(dependencies.relation_id, std::slice::from_ref(&first)).await?;
            let ids: Vec<_> = waiting.iter().map(|(_, id)| id.as_str()).collect();
            let values = all_values_of(self.connection, &ids).await?;
            for id in ids {
                // Whoever waits for several of them has moved already.
                let Some(waits) = values.get(id).and_then(date).filter(|_| !moved.contains_key(id)) else {
                    continue;
                };
                let (old, new) = &moved[&first];
                let by = distance(dependencies, old, new, &waits);
                if by.is_zero() {
                    continue;
                }
                let place = waits.moved(by).and_then(|date| {
                    if dependencies.skips_weekends {
                        date.after_weekend()
                    } else {
                        Some(date)
                    }
                });
                let Some(place) = place else { continue };
                if order.len() >= MAX_SHIFTED {
                    return Err(AppError::MemoLimitReached);
                }
                order.push(id.to_owned());
                moved.insert(id.to_owned(), (waits, place));
                next.push_back(id.to_owned());
            }
        }
        let changes = order.into_iter().filter_map(|id| {
            let (_, date) = moved.remove(&id)?;
            Some((id, ValueChanges::from([(dependencies.date_id, Some(Value::Date(date)))])))
        });
        Ok(changes.collect())
    }
}

impl Memo {
    /// Lists what the user has to do in every source that has tasks, beginning with what is due first.
    pub async fn my_tasks(&self, user_id: &str, cursor: Option<Offset>, limit: Option<u32>) -> Result<TaskList> {
        let space = self.space(user_id).await?;
        let limit = limit.unwrap_or(MAX_LIMIT);
        let Offset(place) = cursor.unwrap_or_default();
        let mut connection = self.database.acquire().await?;
        let ids = sqlx::query_scalar!(
            "SELECT page.id FROM memo_source AS source
             JOIN memo_page AS task_base ON task_base.id = source.database_id AND task_base.space_id = ? AND task_base.trashed_at IS NULL
             JOIN memo_page AS page ON page.source_id = source.id
             LEFT JOIN memo_value AS state ON state.page_id = page.id AND state.property_id = source.settings->>'$.tasks.statusId' AND state.position = 0
             LEFT JOIN memo_option AS chosen ON chosen.id = state.option_id
             LEFT JOIN memo_value AS due ON due.page_id = page.id AND due.property_id = source.settings->>'$.tasks.dateId' AND due.position = 0
             WHERE source.trashed_at IS NULL AND source.settings->>'$.tasks.statusId' IS NOT NULL
               AND page.trashed_at IS NULL AND page.archived_at IS NULL AND page.is_template = FALSE
               AND COALESCE(chosen.status_group, 'todo') <> 'complete' AND COALESCE(state.number, 0) = 0
               AND (source.settings->>'$.tasks.personId' IS NULL OR EXISTS (
                   SELECT 1 FROM memo_value AS person
                   WHERE person.page_id = page.id AND person.property_id = source.settings->>'$.tasks.personId' AND person.target_user_id = ?
               ))
             ORDER BY due.date_from IS NULL, due.date_from, source.id, page.position, page.id LIMIT ? OFFSET ?",
            space.id,
            user_id,
            limit + 1,
            place
        );
        let mut ids = ids.fetch_all(&mut *connection).await?;
        let has_more = ids.len() > limit as usize;
        ids.truncate(limit as usize);
        let mut values = values_of(&mut connection, &ids.iter().map(String::as_str).collect::<Vec<_>>()).await?;
        drop(connection);
        let pages = self.pages_in_order(&space.id, &ids).await?;
        Ok(TaskList {
            items: pages
                .into_iter()
                .map(|page| Row {
                    values: values.remove(&page.id).unwrap_or_default(),
                    page,
                })
                .collect(),
            next_cursor: has_more.then_some(Offset(place + limit)),
        })
    }

    /// Lists the templates of a source.
    pub async fn templates(&self, user_id: &str, source_id: Uuid) -> Result<Vec<Page>> {
        let space = self.home(user_id, source_id, Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        let source = Source::find(&mut connection, &space.id, &source_id.to_string()).await?;
        let templates = select_pages!(
            "page.source_id = ? AND page.is_template = TRUE AND page.trashed_at IS NULL ORDER BY page.position, page.id",
            space.id,
            source.id
        );
        let mut templates = templates.fetch_all(&mut *connection).await?;
        if space.user_id != user_id {
            show_to(&mut connection, user_id, &mut templates).await?;
        }
        Ok(templates)
    }
}

/// The rows that a relation leads to after a change, but did not before.
pub(super) fn added(before: Option<&Value>, after: Option<&Value>) -> Vec<String> {
    let known: HashSet<_> = before.into_iter().flat_map(Value::related).collect();
    let after = after.into_iter().flat_map(Value::related);
    after.filter(|id| !known.contains(id)).map(Uuid::to_string).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn date(from: &str, to: Option<&str>) -> DateValue {
        serde_json::from_value(json!({ "from": from, "to": to, "timeZone": null })).unwrap()
    }

    #[test]
    fn moves_what_waits() {
        let dependencies = |shift| Dependencies {
            relation_id: Uuid::nil(),
            date_id: Uuid::nil(),
            shift,
            skips_weekends: false,
        };
        let (before, after) = (date("2027-02-01", Some("2027-02-03")), date("2027-02-01", Some("2027-02-05")));
        let waiting = date("2027-02-04", None);
        assert_eq!(
            distance(dependencies(Shift::KeepGaps), &before, &after, &waiting),
            TimeDelta::days(2)
        );
        assert_eq!(
            distance(dependencies(Shift::WhenOverlapping), &before, &after, &waiting),
            TimeDelta::days(2)
        );
        let later = date("2027-02-08", None);
        assert_eq!(
            distance(dependencies(Shift::WhenOverlapping), &before, &after, &later),
            TimeDelta::zero()
        );
        // The 6th is a Saturday.
        let moved = waiting.moved(TimeDelta::days(2)).unwrap().after_weekend().unwrap();
        assert_eq!(moved, date("2027-02-08", None));
    }
}
