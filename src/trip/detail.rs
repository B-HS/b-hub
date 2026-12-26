use std::{collections::HashMap, hash::BuildHasher};

use serde::Serialize;
use sqlx::{FromRow, MySqlConnection, query, query_as};

use super::{
    Result, Trip, TripError,
    access::{Role, find_role},
    content::{
        AttachmentLink, Basics, Booking, Day, DayNote, Destination, Fact, Flight, InfoBlock, InfoSection, Lodging, Route, ScheduleItem,
        ScheduleKind, SidebarLink,
    },
    record::{Stored, comparable, load, load_below},
    template::Template,
};
use crate::time::Timestamp;

/// A trip with everything below it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripDetail {
    pub id: String,
    pub owner_id: String,
    #[serde(flatten)]
    pub basics: Basics,
    pub sidebar_note: Option<String>,
    pub share_slug: Option<String>,
    pub is_public: bool,
    pub like_count: i32,
    pub revision: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub owner: Owner,
    pub destinations: Vec<Stored<Destination>>,
    pub flights: Vec<Stored<Flight>>,
    pub lodgings: Vec<Stored<Lodging>>,
    pub sidebar_links: Vec<Stored<SidebarLink>>,
    pub schedule_kinds: Vec<Stored<ScheduleKind>>,
    pub days: Vec<DayDetail>,
    pub bookings: Vec<BookingDetail>,
    pub info_sections: Vec<SectionDetail>,
    /// What the visitor is to the trip. Trips that everybody may see do not say this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewer_role: Option<Role>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Owner {
    pub id: String,
    pub name: String,
    pub username: Option<String>,
    pub image: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayDetail {
    #[serde(flatten)]
    pub day: Stored<Day>,
    pub facts: Vec<Stored<Fact>>,
    pub routes: Vec<Stored<Route>>,
    pub schedule_items: Vec<Stored<ScheduleItem>>,
    pub notes: Vec<Stored<DayNote>>,
}

#[derive(Debug, Serialize)]
pub struct BookingDetail {
    #[serde(flatten)]
    pub booking: Stored<Booking>,
    pub attachments: Vec<AttachmentDetail>,
}

#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDetail {
    pub id: String,
    pub booking_id: String,
    pub sort_order: i32,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub link: AttachmentLink,
    pub upload_id: Option<String>,
    pub created_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SectionDetail {
    #[serde(flatten)]
    pub section: Stored<InfoSection>,
    pub blocks: Vec<Stored<InfoBlock>>,
}

/// What the trip and the profile of its owner hold themselves.
#[derive(FromRow)]
struct TripRow {
    id: String,
    owner_id: String,
    #[sqlx(flatten)]
    basics: Basics,
    sidebar_note: Option<String>,
    share_slug: Option<String>,
    is_public: bool,
    like_count: i32,
    revision: i32,
    created_at: Timestamp,
    updated_at: Timestamp,
    owner_name: String,
    owner_username: Option<String>,
    owner_image: Option<String>,
}

impl Trip {
    /// Shows a trip to somebody who belongs to it.
    pub async fn detail(&self, trip_id: &str, user_id: &str) -> Result<TripDetail> {
        let mut snapshot = self.snapshot().await?;
        let role = find_role(&mut snapshot, trip_id, user_id).await?;
        let role = role.ok_or_else(TripError::trip_not_found)?;
        let detail = find_detail(&mut snapshot, trip_id).await?.ok_or_else(TripError::trip_not_found)?;
        Ok(TripDetail {
            viewer_role: Some(role),
            ..detail
        })
    }

    /// Shows a trip to everybody, if its owner has made it public.
    pub async fn shared_detail(&self, slug: &str) -> Result<TripDetail> {
        let mut snapshot = self.snapshot().await?;
        let trip = query!("SELECT id FROM trip_trip WHERE share_slug = ? AND is_public", slug)
            .fetch_optional(&mut *snapshot)
            .await?
            .ok_or_else(TripError::trip_not_found)?;
        find_detail(&mut snapshot, &trip.id).await?.ok_or_else(TripError::trip_not_found)
    }

    pub async fn template(&self, trip_id: &str) -> Result<Template> {
        let mut snapshot = self.snapshot().await?;
        let detail = find_detail(&mut snapshot, trip_id).await?;
        detail.map(Template::from).ok_or_else(TripError::trip_not_found)
    }
}

fn take<T, S: BuildHasher>(rows: &mut HashMap<String, Vec<T>, S>, parent_id: &str) -> Vec<T> {
    rows.remove(&comparable(parent_id)).unwrap_or_default()
}

/// Reads a trip with one query for each table. They have to share a snapshot, or the revision would not belong to what is below the trip.
pub async fn find_detail(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<Option<TripDetail>> {
    let trip: Option<TripRow> = query_as(
        "SELECT trip.id, trip.owner_id, trip.title, trip.eyebrow, trip.destination, trip.departure_airport_code, trip.start_date,
                trip.end_date, trip.nights, trip.days, trip.period_note, trip.disclaimer, trip.verified_on, trip.buffer_policy,
                trip.booking_note, trip.footer_note, trip.sidebar_note, trip.share_slug, trip.is_public, trip.like_count, trip.revision,
                trip.created_at, trip.updated_at,
                owner.name AS owner_name, owner.username AS owner_username, owner.image AS owner_image
         FROM trip_trip AS trip JOIN trip_profile AS owner ON owner.user_id = trip.owner_id WHERE trip.id = ?",
    )
    .bind(trip_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(trip) = trip else {
        return Ok(None);
    };

    let mut facts = load_below::<Fact, Day>(connection, trip_id).await?;
    let mut routes = load_below::<Route, Day>(connection, trip_id).await?;
    let mut items = load_below::<ScheduleItem, Day>(connection, trip_id).await?;
    let mut notes = load_below::<DayNote, Day>(connection, trip_id).await?;
    let mut blocks = load_below::<InfoBlock, InfoSection>(connection, trip_id).await?;
    let mut attachments: HashMap<String, Vec<AttachmentDetail>> = HashMap::new();
    for attachment in find_attachments(connection, trip_id).await? {
        attachments.entry(comparable(&attachment.booking_id)).or_default().push(attachment);
    }
    let days = load::<Day>(connection, trip_id).await?.into_iter().map(|day| DayDetail {
        facts: take(&mut facts, &day.id),
        routes: take(&mut routes, &day.id),
        schedule_items: take(&mut items, &day.id),
        notes: take(&mut notes, &day.id),
        day,
    });
    let days = days.collect();
    let bookings = load::<Booking>(connection, trip_id)
        .await?
        .into_iter()
        .map(|booking| BookingDetail {
            attachments: take(&mut attachments, &booking.id),
            booking,
        });
    let bookings = bookings.collect();
    let sections = load::<InfoSection>(connection, trip_id)
        .await?
        .into_iter()
        .map(|section| SectionDetail {
            blocks: take(&mut blocks, &section.id),
            section,
        });
    let info_sections = sections.collect();
    Ok(Some(TripDetail {
        owner: Owner {
            id: trip.owner_id.clone(),
            name: trip.owner_name,
            username: trip.owner_username,
            image: trip.owner_image,
        },
        id: trip.id,
        owner_id: trip.owner_id,
        basics: trip.basics,
        sidebar_note: trip.sidebar_note,
        share_slug: trip.share_slug,
        is_public: trip.is_public,
        like_count: trip.like_count,
        revision: trip.revision,
        created_at: trip.created_at,
        updated_at: trip.updated_at,
        destinations: load(connection, trip_id).await?,
        flights: load(connection, trip_id).await?,
        lodgings: load(connection, trip_id).await?,
        sidebar_links: load(connection, trip_id).await?,
        schedule_kinds: load(connection, trip_id).await?,
        days,
        bookings,
        info_sections,
        viewer_role: None,
    }))
}

async fn find_attachments(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<Vec<AttachmentDetail>> {
    query_as(
        "SELECT id, booking_id, sort_order, kind, url, label, upload_id, created_by FROM trip_booking_attachment
         WHERE booking_id IN (SELECT id FROM trip_booking WHERE trip_id = ?) ORDER BY sort_order, id",
    )
    .bind(trip_id)
    .fetch_all(connection)
    .await
}
