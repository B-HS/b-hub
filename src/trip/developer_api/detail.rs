use serde::Serialize;

use crate::{
    error::AppError,
    time::Timestamp,
    trip::{
        Level, Result, Template, Trip, TripDetail, TripError,
        access::find_role,
        content::{Basics, Destination, Flight, Lodging, ScheduleKind, SidebarLink},
        detail::{Owner, find_detail},
        template::{TemplateBooking, TemplateDay, TemplateSection},
    },
};

/// A trip without the identifiers of what is below it. A program can change it and send it back as a whole.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedTrip {
    id: String,
    owner_id: String,
    #[serde(flatten)]
    basics: Basics,
    sidebar_note: Option<String>,
    share_slug: Option<String>,
    is_public: bool,
    like_count: i32,
    pub revision: i32,
    created_at: Timestamp,
    updated_at: Timestamp,
    owner: Owner,
    destinations: Vec<Destination>,
    flights: Vec<Flight>,
    lodgings: Vec<Lodging>,
    sidebar_links: Vec<SidebarLink>,
    schedule_kinds: Vec<ScheduleKind>,
    days: Vec<TemplateDay>,
    bookings: Vec<TemplateBooking>,
    info_sections: Vec<TemplateSection>,
}

impl From<TripDetail> for OwnedTrip {
    fn from(mut trip: TripDetail) -> Self {
        let owner = trip.owner.clone();
        let (id, owner_id, share_slug) = (trip.id.clone(), trip.owner_id.clone(), trip.share_slug.take());
        let (is_public, like_count, revision) = (trip.is_public, trip.like_count, trip.revision);
        let (created_at, updated_at) = (trip.created_at, trip.updated_at);
        let content = Template::with_unknown_places(trip);
        Self {
            id,
            owner_id,
            basics: content.basics,
            sidebar_note: content.sidebar_note,
            share_slug,
            is_public,
            like_count,
            revision,
            created_at,
            updated_at,
            owner,
            destinations: content.destinations,
            flights: content.flights,
            lodgings: content.lodgings,
            sidebar_links: content.sidebar_links,
            schedule_kinds: content.schedule_kinds,
            days: content.days,
            bookings: content.bookings,
            info_sections: content.info_sections,
        }
    }
}

impl Trip {
    pub async fn owned_trip(&self, trip_id: &str, user_id: &str) -> Result<OwnedTrip> {
        let mut snapshot = self.snapshot().await?;
        let role = find_role(&mut snapshot, trip_id, user_id).await?;
        if !role.ok_or_else(TripError::trip_not_found)?.allows(Level::Own) {
            return Err(AppError::Forbidden.into());
        }
        let detail = find_detail(&mut snapshot, trip_id).await?;
        detail.map(OwnedTrip::from).ok_or_else(TripError::trip_not_found)
    }
}
