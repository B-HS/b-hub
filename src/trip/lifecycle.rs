use serde::Serialize;
use serde_json::Value;
use sqlx::{AssertSqlSafe, MySqlConnection, query};
use uuid::Uuid;

use super::{
    Result, Trip,
    access::Role,
    change::{save_bookings, save_sections},
    content::{Attachment, Basics, Day, Destination, EditedBooking, EditedSection, ScheduleKind, Source},
    day::insert_days,
    error::retry,
    input::{Checked, Fields, Input, Issue},
    kind::insert_kinds,
    lock,
    record::{Edited, Row, assignments, columns, reconcile},
    template::{Template, default_kinds},
    touch,
    upload::{find_attached, release},
};
use crate::time::Timestamp;

/// What a visitor writes to begin a trip.
#[derive(Debug, Serialize)]
pub struct NewTrip {
    #[serde(flatten)]
    basics: Basics,
    destinations: Vec<Edited<Destination>>,
    /// The language of the visitor. Languages that the site does not have count as Korean.
    #[serde(skip)]
    locale: String,
}

#[derive(Debug, Serialize)]
pub struct TripId {
    pub id: String,
}

impl Input for NewTrip {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let basics = Basics::read(fields, Source::Form)?;
        let destinations: Vec<_> = fields.required_list("destinations", 20)?;
        if destinations.is_empty() {
            return Err(Issue("validation.tripDestinationsMin"));
        }
        basics.check(Source::Form)?;
        let locale = fields.get("locale").and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok(Self {
            basics,
            destinations,
            locale,
        })
    }
}

impl Trip {
    pub async fn create(&self, owner_id: &str, new: &NewTrip) -> Result<TripId> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let id = insert_new(&mut transaction, owner_id, new, &new.locale).await?;
            transaction.commit().await?;
            Ok(TripId { id })
        })
        .await
    }

    pub async fn create_from_template(&self, owner_id: &str, template: &Template) -> Result<TripId> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let id = insert_from_template(&mut transaction, owner_id, template).await?;
            transaction.commit().await?;
            Ok(TripId { id })
        })
        .await
    }

    /// Replaces everything that a trip consists of. What its members have checked and noted goes with the old days.
    pub async fn replace_content(&self, trip_id: &str, template: &Template) -> Result<()> {
        let released = retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, trip_id).await?;
            let released = replace(&mut transaction, trip_id, template).await?;
            touch(&mut transaction, trip_id).await?;
            transaction.commit().await?;
            Ok(released)
        })
        .await?;
        release(&released);
        Ok(())
    }

    pub async fn remove(&self, trip_id: &str) -> Result<()> {
        let released = retry(async || {
            let mut transaction = self.database().begin().await?;
            query!("SELECT id FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
                .fetch_optional(&mut *transaction)
                .await?;
            let released = remove_rows(&mut transaction, trip_id).await?;
            transaction.commit().await?;
            Ok(released)
        })
        .await?;
        release(&released);
        Ok(())
    }
}

/// Adds a trip that has only just begun, with the kinds of entries in a language.
pub async fn insert_new(connection: &mut MySqlConnection, owner_id: &str, new: &NewTrip, locale: &str) -> sqlx::Result<String> {
    let id = insert_trip(connection, owner_id, &new.basics, None).await?;
    insert_kinds(connection, &id, &default_kinds(locale)).await?;
    reconcile(connection, &id, &new.destinations).await?;
    Ok(id)
}

pub async fn insert_from_template(connection: &mut MySqlConnection, owner_id: &str, template: &Template) -> Result<String> {
    let id = insert_trip(connection, owner_id, &template.basics, template.sidebar_note.as_deref()).await?;
    fill(connection, &id, template).await?;
    Ok(id)
}

/// Removes a trip and returns the keys of the uploads that it showed. Its days go first, because their entries hold on to the kinds of
/// the trip, which MySQL may otherwise try to remove before them.
pub async fn remove_rows(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<Vec<String>> {
    let attached = find_attached(connection, trip_id).await?;
    remove_below::<Day>(connection, trip_id).await?;
    query!("DELETE FROM trip_trip WHERE id = ?", trip_id).execute(connection).await?;
    Ok(attached.into_values().map(|(_, key)| key).collect())
}

/// Adds a trip together with its owner as the first member.
async fn insert_trip(
    connection: &mut MySqlConnection,
    owner_id: &str,
    basics: &Basics,
    sidebar_note: Option<&str>,
) -> sqlx::Result<String> {
    let (id, now) = (Uuid::new_v4().to_string(), Timestamp::now());
    let sql = format!(
        "INSERT INTO trip_trip (id, owner_id, sidebar_note, created_at, updated_at, {}) VALUES (?, ?, ?, ?, ?, {})",
        columns::<Basics>(),
        vec!["?"; Basics::COLUMNS.len()].join(", ")
    );
    let statement = sqlx::query(AssertSqlSafe(sql))
        .bind(&id)
        .bind(owner_id)
        .bind(sidebar_note)
        .bind(now)
        .bind(now);
    basics.bind(statement).execute(&mut *connection).await?;
    query!(
        "INSERT INTO trip_member (trip_id, user_id, role, created_at) VALUES (?, ?, ?, ?)",
        id,
        owner_id,
        Role::Owner,
        now
    )
    .execute(connection)
    .await?;
    Ok(id)
}

/// Replaces the content of a trip and returns the keys of uploads that it does not show anymore.
pub async fn replace(connection: &mut MySqlConnection, trip_id: &str, template: &Template) -> Result<Vec<String>> {
    let sql = format!("UPDATE trip_trip SET {}, sidebar_note = ? WHERE id = ?", assignments::<Basics>());
    let statement = template.basics.bind(sqlx::query(AssertSqlSafe(sql)));
    statement
        .bind(&template.sidebar_note)
        .bind(trip_id)
        .execute(&mut *connection)
        .await?;
    remove_below::<Day>(connection, trip_id).await?;
    remove_below::<ScheduleKind>(connection, trip_id).await?;
    fill(connection, trip_id, template).await
}

async fn remove_below<T: Row>(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<()> {
    let sql = format!("DELETE FROM {} WHERE {} = ?", T::TABLE, T::PARENT.0);
    sqlx::query(AssertSqlSafe(sql)).bind(trip_id).execute(connection).await?;
    Ok(())
}

fn new<T: Clone>(rows: &[T]) -> Vec<Edited<T>> {
    rows.iter().cloned().map(Edited::from).collect()
}

/// Gives a trip without days and kinds everything that a template has. What else is below the trip is replaced. Returns the keys of
/// uploads that the trip does not show anymore.
async fn fill(connection: &mut MySqlConnection, trip_id: &str, template: &Template) -> Result<Vec<String>> {
    reconcile(connection, trip_id, &new(&template.destinations)).await?;
    reconcile(connection, trip_id, &new(&template.flights)).await?;
    reconcile(connection, trip_id, &new(&template.lodgings)).await?;
    reconcile(connection, trip_id, &new(&template.sidebar_links)).await?;
    let kind_ids = insert_kinds(connection, trip_id, &template.schedule_kinds).await?;
    insert_days(connection, trip_id, &template.days, &kind_ids).await?;
    let bookings = template.bookings.iter().map(|booking| EditedBooking {
        booking: booking.booking.clone().into(),
        attachments: booking
            .attachments
            .iter()
            .cloned()
            .map(|link| Attachment { link, upload_id: None }.into())
            .collect(),
    });
    let (_, released) = save_bookings(connection, trip_id, &bookings.collect::<Vec<_>>()).await?;
    let sections = template.info_sections.iter().map(|section| EditedSection {
        section: section.section.clone().into(),
        blocks: new(&section.blocks),
    });
    save_sections(connection, trip_id, &sections.collect::<Vec<_>>()).await?;
    Ok(released)
}
