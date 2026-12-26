use chrono::{Datelike, Days, Months, NaiveDate};
use serde::Serialize;
use sqlx::{FromRow, MySql, QueryBuilder};

use super::{
    Result, Trip,
    detail::Owner,
    list::{Route, find_routes},
    page::{PAGE_SIZE, Place},
    record::comparable,
};
use crate::time::Timestamp;

/// How many trips each part of the first page shows.
const HOME_LIMIT: u32 = 6;
const PUBLIC_TRIPS: &str = " FROM trip_trip AS trip JOIN trip_profile AS owner ON owner.user_id = trip.owner_id
     WHERE trip.is_public AND trip.share_slug IS NOT NULL";
const DAYS_AFTER_MONDAY: Days = Days::new(6);

/// The order of public trips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Recent,
    Popular,
    /// For the ones that begin soon.
    Upcoming,
}

/// A public trip in a list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    id: String,
    title: String,
    eyebrow: Option<String>,
    destination: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
    custom_nights: Option<i32>,
    custom_days: Option<i32>,
    period_note: Option<String>,
    share_slug: String,
    like_count: i32,
    #[serde(flatten)]
    route: Route,
    owner: Owner,
    updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardPage {
    items: Vec<Card>,
    page: u32,
    page_size: u32,
    total: i64,
    page_count: u32,
}

#[derive(FromRow)]
struct CardRow {
    id: String,
    title: String,
    eyebrow: Option<String>,
    destination: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
    nights: Option<i32>,
    days: Option<i32>,
    period_note: Option<String>,
    share_slug: String,
    like_count: i32,
    updated_at: Timestamp,
    owner_id: String,
    owner_name: String,
    owner_username: Option<String>,
    owner_image: Option<String>,
}

type Period = (NaiveDate, NaiveDate);

/// Which of the public trips a list shows.
#[derive(Clone, Copy, Debug)]
pub enum Among<'a> {
    All,
    OwnedBy(&'a str),
    LikedBy(&'a str),
    /// Those that begin in a period.
    Beginning(Period),
}

impl Among<'_> {
    fn select(self, columns: &str) -> QueryBuilder<MySql> {
        let mut query = QueryBuilder::new("SELECT ");
        query.push(columns).push(PUBLIC_TRIPS);
        match self {
            Self::All => {}
            Self::OwnedBy(user_id) => {
                query.push(" AND trip.owner_id = ").push_bind(user_id.to_owned());
            }
            Self::LikedBy(user_id) => {
                query.push(" AND trip.id IN (SELECT trip_id FROM trip_like WHERE user_id = ");
                query.push_bind(user_id.to_owned()).push(")");
            }
            Self::Beginning((start, end)) => {
                query.push(" AND trip.start_date BETWEEN ").push_bind(start);
                query.push(" AND ").push_bind(end);
            }
        }
        query
    }
}

impl Sort {
    const fn order(self) -> &'static str {
        match self {
            Self::Recent => " ORDER BY trip.updated_at DESC, trip.id",
            Self::Popular => " ORDER BY trip.like_count DESC, trip.updated_at DESC, trip.id",
            Self::Upcoming => " ORDER BY trip.start_date, trip.id",
        }
    }
}

impl Trip {
    /// Lists public trips. A page after the last one shows the last one.
    pub async fn explore(&self, among: Among<'_>, sort: Sort, page: u32) -> Result<CardPage> {
        let mut counting = among.select("COUNT(*)");
        let total = counting.build_query_scalar().fetch_one(self.database()).await?;
        let place = Place::new(page, total);
        Ok(CardPage {
            items: self.cards(among, sort, PAGE_SIZE, place.offset()).await?,
            page: place.page,
            page_size: PAGE_SIZE,
            total,
            page_count: place.page_count.max(1),
        })
    }

    pub async fn recent_trips(&self) -> Result<Vec<Card>> {
        self.cards(Among::All, Sort::Recent, HOME_LIMIT, 0).await
    }

    pub async fn popular_trips(&self) -> Result<Vec<Card>> {
        self.cards(Among::All, Sort::Popular, HOME_LIMIT, 0).await
    }

    /// Lists the trips that begin in the week of a day.
    pub async fn trips_of_week(&self, day: NaiveDate) -> Result<Vec<Card>> {
        self.cards(Among::Beginning(week_of(day)), Sort::Upcoming, HOME_LIMIT, 0).await
    }

    /// Lists the trips that begin in the month of a day.
    pub async fn trips_of_month(&self, day: NaiveDate) -> Result<Vec<Card>> {
        self.cards(Among::Beginning(month_of(day)), Sort::Upcoming, HOME_LIMIT, 0).await
    }

    async fn cards(&self, among: Among<'_>, sort: Sort, limit: u32, offset: u64) -> Result<Vec<Card>> {
        let mut query = among.select(
            "trip.id, trip.title, trip.eyebrow, trip.destination, trip.start_date, trip.end_date, trip.nights, trip.days,
             trip.period_note, trip.share_slug, trip.like_count, trip.updated_at, trip.owner_id,
             owner.name AS owner_name, owner.username AS owner_username, owner.image AS owner_image",
        );
        query
            .push(sort.order())
            .push(" LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);

        let mut snapshot = self.snapshot().await?;
        let rows: Vec<CardRow> = query.build_query_as().fetch_all(&mut *snapshot).await?;
        let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
        let mut routes = find_routes(&mut snapshot, &ids).await?;
        let cards = rows.into_iter().map(|row| Card {
            route: routes.remove(&comparable(&row.id)).unwrap_or_default(),
            id: row.id,
            title: row.title,
            eyebrow: row.eyebrow,
            destination: row.destination,
            start_date: row.start_date,
            end_date: row.end_date,
            custom_nights: row.nights,
            custom_days: row.days,
            period_note: row.period_note,
            share_slug: row.share_slug,
            like_count: row.like_count,
            owner: Owner {
                id: row.owner_id,
                name: row.owner_name,
                username: row.owner_username,
                image: row.owner_image,
            },
            updated_at: row.updated_at,
        });
        Ok(cards.collect())
    }
}

/// From Monday to Sunday.
fn week_of(day: NaiveDate) -> Period {
    let monday = day - Days::new(day.weekday().num_days_from_monday().into());
    (monday, monday + DAYS_AFTER_MONDAY)
}

fn month_of(day: NaiveDate) -> Period {
    let first = day - Days::new(day.day0().into());
    (first, first + Months::new(1) - Days::new(1))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn finds_the_week_and_the_month_like_the_original() {
        for (today, expected) in golden::cases(include_str!("../../tools/compare/golden/trip/date-range.json")) {
            let day = today.as_str().unwrap().parse().unwrap();
            let period = |(start, end): Period| json!({ "start": start, "end": end });
            assert_eq!(json!([period(week_of(day)), period(month_of(day))]), expected, "{today}");
        }
    }
}
