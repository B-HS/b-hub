use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Serialize;
use sqlx::{FromRow, MySql, MySqlConnection, QueryBuilder, query, query_as};

use super::{
    Result, Trip,
    access::Role,
    content::Destination,
    record::{comparable, push_list},
};
use crate::time::Timestamp;

/// Where somebody flies from and to.
#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Leg {
    direction: String,
    depart_code: String,
    arrive_code: String,
}

/// What lists show of the content of a trip.
#[derive(Debug, Default, Serialize)]
pub struct Route {
    destinations: Vec<Destination>,
    flights: Vec<Leg>,
}

/// A trip in the list of somebody who belongs to it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    #[serde(flatten)]
    row: SummaryRow,
    #[serde(flatten)]
    route: Route,
    /// Whether everybody may see the trip. Only the pages are told, because the developer API has promised its fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    is_public: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SummaryRow {
    id: String,
    title: String,
    eyebrow: Option<String>,
    destination: String,
    departure_airport_code: Option<String>,
    start_date: NaiveDate,
    end_date: NaiveDate,
    custom_nights: Option<i32>,
    custom_days: Option<i32>,
    period_note: Option<String>,
    role: Role,
    day_count: i64,
    schedule_count: i64,
    booking_count: i64,
    updated_at: Timestamp,
    is_favorite: bool,
    #[serde(skip)]
    is_public: bool,
}

#[derive(FromRow)]
struct OfTrip<T> {
    trip_id: String,
    #[sqlx(flatten)]
    row: T,
}

/// Which trips of a user a list has.
#[derive(Clone, Copy)]
pub enum Range {
    /// Those that the user owns or was invited to.
    All,
    /// Some of those that the user owns.
    Owned { limit: u64, offset: u64 },
}

/// Lists trips of a user from the latest.
pub async fn find_summaries(connection: &mut MySqlConnection, user_id: &str, range: Range) -> sqlx::Result<Vec<Summary>> {
    let (is_member_enough, limit, offset) = match range {
        Range::All => (true, u64::MAX, 0),
        Range::Owned { limit, offset } => (false, limit, offset),
    };
    let rows = query_as!(
        SummaryRow,
        r#"SELECT trip.id AS "id!", trip.title AS "title!", trip.eyebrow, trip.destination AS "destination!", trip.departure_airport_code,
                    trip.start_date AS "start_date!", trip.end_date AS "end_date!",
                    trip.nights AS custom_nights, trip.days AS custom_days, trip.period_note,
                    IF(trip.owner_id = ?, 'owner', member.role) AS "role!: Role",
                    (SELECT COUNT(*) FROM trip_day AS day WHERE day.trip_id = trip.id) AS "day_count!",
                    (SELECT COUNT(*) FROM trip_schedule_item AS item JOIN trip_day AS day ON day.id = item.day_id
                     WHERE day.trip_id = trip.id) AS "schedule_count!",
                    (SELECT COUNT(*) FROM trip_booking AS booking WHERE booking.trip_id = trip.id) AS "booking_count!",
                    trip.updated_at AS "updated_at!",
                    EXISTS (SELECT 1 FROM trip_favorite AS favorite
                            WHERE favorite.trip_id = trip.id AND favorite.user_id = ?) AS "is_favorite!: bool",
                    trip.is_public AS "is_public!: bool"
             FROM trip_trip AS trip
             LEFT JOIN trip_member AS member ON member.trip_id = trip.id AND member.user_id = ?
             WHERE trip.owner_id = ? OR (? AND member.user_id IS NOT NULL)
             ORDER BY trip.start_date DESC, trip.created_at DESC, trip.id LIMIT ? OFFSET ?"#,
        user_id,
        user_id,
        user_id,
        user_id,
        is_member_enough,
        limit,
        offset
    )
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
    let mut routes = find_routes(connection, &ids).await?;
    let summaries = rows.into_iter().map(|row| Summary {
        route: routes.remove(&comparable(&row.id)).unwrap_or_default(),
        is_public: matches!(range, Range::All).then_some(row.is_public),
        row,
    });
    Ok(summaries.collect())
}

impl Trip {
    /// Lists the trips that a user owns or was invited to, from the latest.
    pub async fn summaries(&self, user_id: &str) -> Result<Vec<Summary>> {
        let mut snapshot = self.snapshot().await?;
        Ok(find_summaries(&mut snapshot, user_id, Range::All).await?)
    }

    /// Lists the favorites of a user in their order. Trips that the user does not belong to anymore are left out.
    pub async fn favorites(&self, user_id: &str) -> Result<Vec<Summary>> {
        let favorites = query!(
            "SELECT trip_id FROM trip_favorite WHERE user_id = ? ORDER BY sort_order, created_at",
            user_id
        )
        .fetch_all(self.database())
        .await?;
        if favorites.is_empty() {
            return Ok(Vec::new());
        }
        let summaries = self.summaries(user_id).await?;
        let mut summaries: HashMap<_, _> = summaries.into_iter().map(|summary| (summary.row.id.clone(), summary)).collect();
        Ok(favorites
            .iter()
            .filter_map(|favorite| summaries.remove(&favorite.trip_id))
            .collect())
    }
}

/// Finds where trips lead to, by their [`comparable`] identifiers.
pub async fn find_routes(connection: &mut MySqlConnection, trip_ids: &[String]) -> sqlx::Result<HashMap<String, Route>> {
    let mut routes: HashMap<String, Route> = HashMap::new();
    if trip_ids.is_empty() {
        return Ok(routes);
    }
    let destinations = below(
        "SELECT trip_id, country_code, city FROM trip_destination WHERE trip_id IN ",
        trip_ids,
    );
    let destinations: Vec<OfTrip<Destination>> = { destinations }.build_query_as().fetch_all(&mut *connection).await?;
    for OfTrip { trip_id, row } in destinations {
        routes.entry(comparable(&trip_id)).or_default().destinations.push(row);
    }
    let legs = below(
        "SELECT trip_id, direction, depart_code, arrive_code FROM trip_flight WHERE trip_id IN ",
        trip_ids,
    );
    let legs: Vec<OfTrip<Leg>> = { legs }.build_query_as().fetch_all(connection).await?;
    for OfTrip { trip_id, row } in legs {
        routes.entry(comparable(&trip_id)).or_default().flights.push(row);
    }
    Ok(routes)
}

fn below(select: &'static str, trip_ids: &[String]) -> QueryBuilder<MySql> {
    let mut query = QueryBuilder::new(select);
    push_list(&mut query, trip_ids);
    query.push(" ORDER BY sort_order, id");
    query
}
