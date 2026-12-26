use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{MySqlConnection, query, query_scalar};

use super::{
    Result, Trip, TripError,
    content::{Day, EditedDay, ScheduleItem, ScheduleKind},
    error::retry,
    lock,
    record::{Edited, Row, insert, reconcile, stored_ids, update},
    template::{TemplateDay, TemplateItem},
    touch,
};

#[derive(Debug, Serialize)]
pub struct SavedRow {
    id: String,
}

/// The identifiers of a day and of what is on it, in the order in which that was submitted.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedDay {
    pub id: String,
    facts: Vec<SavedRow>,
    routes: Vec<SavedRow>,
    schedule_items: Vec<SavedRow>,
    notes: Vec<SavedRow>,
}

impl Trip {
    /// Saves a day. One without the identifier of a day of this trip is new and comes last.
    pub async fn save_day(&self, trip_id: &str, day: &EditedDay) -> Result<SavedDay> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            let saved = save_day_within(&mut transaction, trip_id, day).await?;
            transaction.commit().await?;
            Ok(saved)
        })
        .await
    }

    /// Removes a day. One that is not there is as good as removed. The others keep their places.
    pub async fn remove_day(&self, trip_id: &str, day_id: &str) -> Result<()> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            query!("DELETE FROM trip_day WHERE id = ? AND trip_id = ?", day_id, trip_id)
                .execute(&mut *transaction)
                .await?;
            touch(&mut transaction, trip_id).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }

    /// Puts the days of a trip in another order. All of them have to be named once.
    pub async fn reorder_days(&self, trip_id: &str, day_ids: &[String]) -> Result<()> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            let stored = stored_ids::<Day>(&mut transaction, trip_id).await?;
            let order: Vec<_> = day_ids.iter().filter(|id| stored.contains(id)).collect();
            let distinct: HashSet<_> = order.iter().collect();
            if order.len() != stored.len() || distinct.len() != stored.len() {
                return Err(TripError::invalid("error.dayOrderInvalid"));
            }
            // No two days may have the same place, not even for a moment. So all of them step aside first.
            for (index, id) in (1..).zip(&order) {
                place_day(&mut transaction, id, -index).await?;
            }
            for (index, id) in (0..).zip(&order) {
                place_day(&mut transaction, id, index).await?;
            }
            touch(&mut transaction, trip_id).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }
}

/// Saves a day of a trip that the transaction has locked, and raises the revision of the trip.
pub async fn save_day_within(connection: &mut MySqlConnection, trip_id: &str, day: &EditedDay) -> Result<SavedDay> {
    let id = store_day(connection, trip_id, &day.day).await?;
    let saved = save_below(connection, trip_id, id, day).await?;
    touch(connection, trip_id).await?;
    Ok(saved)
}

async fn place_day(connection: &mut MySqlConnection, id: &str, index: i32) -> sqlx::Result<()> {
    query!("UPDATE trip_day SET day_index = ? WHERE id = ?", index, id)
        .execute(connection)
        .await?;
    Ok(())
}

async fn store_day(connection: &mut MySqlConnection, trip_id: &str, day: &Edited<Day>) -> sqlx::Result<String> {
    if let Some(id) = &day.id {
        let known = query!("SELECT id FROM trip_day WHERE id = ? AND trip_id = ?", id, trip_id);
        if known.fetch_optional(&mut *connection).await?.is_some() {
            update(connection, id, &day.row, None).await?;
            return Ok(id.clone());
        }
    }
    let last: Option<i32> = query_scalar!("SELECT MAX(day_index) FROM trip_day WHERE trip_id = ?", trip_id)
        .fetch_one(&mut *connection)
        .await?;
    insert(connection, trip_id, &day.row, last.map_or(0, |last| last + 1)).await
}

async fn save_below(connection: &mut MySqlConnection, trip_id: &str, id: String, day: &EditedDay) -> Result<SavedDay> {
    let facts = save_rows(connection, &id, &day.facts).await?;
    let routes = save_rows(connection, &id, &day.routes).await?;
    check_kinds(connection, trip_id, &day.schedule_items).await?;
    Ok(SavedDay {
        facts,
        routes,
        schedule_items: save_rows(connection, &id, &day.schedule_items).await?,
        notes: save_rows(connection, &id, &day.notes).await?,
        id,
    })
}

async fn save_rows<T: Row>(connection: &mut MySqlConnection, day_id: &str, rows: &[Edited<T>]) -> sqlx::Result<Vec<SavedRow>> {
    let ids = reconcile(connection, day_id, rows).await?;
    Ok(ids.into_iter().map(|id| SavedRow { id }).collect())
}

/// Refuses kinds of other trips.
async fn check_kinds(connection: &mut MySqlConnection, trip_id: &str, items: &[Edited<ScheduleItem>]) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let kinds = stored_ids::<ScheduleKind>(connection, trip_id).await?;
    if items.iter().all(|item| kinds.contains(&item.row.kind_id)) {
        Ok(())
    } else {
        Err(TripError::invalid("error.kindNotInTrip"))
    }
}

/// Adds the days of a template to a trip without days.
pub async fn insert_days(
    connection: &mut MySqlConnection,
    trip_id: &str,
    days: &[TemplateDay],
    kind_ids: &HashMap<String, String>,
) -> Result<()> {
    for (index, day) in (0..).zip(days) {
        let id = insert(connection, trip_id, &day.day, index).await?;
        insert_all(connection, &id, &day.facts).await?;
        insert_all(connection, &id, &day.routes).await?;
        let items: Vec<_> = day
            .schedule_items
            .iter()
            .map(|item| with_kind(item, kind_ids))
            .collect::<Result<_>>()?;
        insert_all(connection, &id, &items).await?;
        insert_all(connection, &id, &day.notes).await?;
    }
    Ok(())
}

pub async fn insert_all<T: Row>(connection: &mut MySqlConnection, parent_id: &str, rows: &[T]) -> sqlx::Result<()> {
    for (position, row) in (0..).zip(rows) {
        insert(connection, parent_id, row, position).await?;
    }
    Ok(())
}

fn with_kind(item: &TemplateItem, kind_ids: &HashMap<String, String>) -> Result<ScheduleItem> {
    let kind_id = kind_ids.get(&item.kind).ok_or_else(|| TripError::invalid("error.kindNotFound"))?;
    Ok(ScheduleItem {
        kind_id: kind_id.clone(),
        time_label: item.time_label.clone(),
        title: item.title.clone(),
        note: item.note.clone(),
        buffer_note: item.buffer_note.clone(),
        map_query: item.map_query.clone(),
    })
}
