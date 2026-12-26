//! The whole content of a trip without anything that only holds on this server, for making trips from it and for taking it elsewhere.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use serde_json::Value;

use super::{
    content::{
        AttachmentLink, Basics, Booking, Day, DayNote, Destination, Fact, Flight, InfoBlock, InfoSection, Lodging, MAX_KIND_KEY_LENGTH,
        Route, ScheduleKind, SidebarLink, Source, check_keys,
    },
    detail::TripDetail,
    input::{Checked, Fields, Input, Issue, list},
    place::{AIRPORT_CODES, COUNTRY_CODES},
    record::Stored,
};

const DEFAULT_KIND_KEY: &str = "planned";
const DEFAULT_LOCALE: &str = "ko";
const MAX_KINDS: usize = 30;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    #[serde(flatten)]
    pub basics: Basics,
    pub sidebar_note: Option<String>,
    pub destinations: Vec<Destination>,
    pub flights: Vec<Flight>,
    pub lodgings: Vec<Lodging>,
    pub sidebar_links: Vec<SidebarLink>,
    pub schedule_kinds: Vec<ScheduleKind>,
    pub days: Vec<TemplateDay>,
    pub bookings: Vec<TemplateBooking>,
    pub info_sections: Vec<TemplateSection>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDay {
    #[serde(flatten)]
    pub day: Day,
    pub facts: Vec<Fact>,
    pub routes: Vec<Route>,
    pub schedule_items: Vec<TemplateItem>,
    pub notes: Vec<DayNote>,
}

/// An entry of the schedule, which names its kind by the key.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateItem {
    pub time_label: String,
    pub title: String,
    pub kind: String,
    pub note: Option<String>,
    pub buffer_note: Option<String>,
    pub map_query: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TemplateBooking {
    #[serde(flatten)]
    pub booking: Booking,
    pub attachments: Vec<AttachmentLink>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TemplateSection {
    #[serde(flatten)]
    pub section: InfoSection,
    pub blocks: Vec<InfoBlock>,
}

/// The kinds of entries that a new trip begins with, in the language of its owner.
pub fn default_kinds(locale: &str) -> Vec<ScheduleKind> {
    let kinds = match locale {
        "en" => [
            ("Planned", "Planned schedule", "10-minute buffer at the end"),
            (
                "Confirmed time",
                "Flights and official shuttles",
                "10-minute buffer before and after",
            ),
            ("Booking target", "Booking target · unconfirmed", "10-minute buffer at the end"),
        ],
        "ja" => [
            ("予定", "予定行程", "最後に10分の余裕"),
            ("確定時刻", "航空便・公式シャトル", "前後に10分の余裕"),
            ("予約目標", "予約目標・未確定", "最後に10分の余裕"),
        ],
        _ => [
            ("계획", "계획 일정", "마지막 10분 여유"),
            ("확정 시각", "항공편·공식 셔틀", "전후 여유 10분"),
            ("예매 목표", "예매 목표·미확정", "마지막 10분 여유"),
        ],
    };
    let places = [(DEFAULT_KIND_KEY, "muted"), ("confirmed", "success"), ("target", "warning")];
    let kind = |((key, color), (label, legend_label, buffer_label)): ((&str, &str), (&str, &str, &str))| ScheduleKind {
        key: key.to_owned(),
        label: label.to_owned(),
        legend_label: legend_label.to_owned(),
        color_token: color.to_owned(),
        buffer_label: Some(buffer_label.to_owned()),
    };
    places.into_iter().zip(kinds).map(kind).collect()
}

impl Input for TemplateItem {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            time_label: fields.text("timeLabel", 1..=40)?,
            title: fields.text("title", 1..=200)?,
            kind: match fields.get("kind") {
                Some(_) => fields.text("kind", 1..=MAX_KIND_KEY_LENGTH)?,
                None => DEFAULT_KIND_KEY.to_owned(),
            },
            note: fields.optional_text("note", 300)?,
            buffer_note: fields.optional_text("bufferNote", 80)?,
            map_query: fields.optional_text("mapQuery", 200)?,
        })
    }
}

impl Input for TemplateDay {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            day: Day::read(value)?,
            facts: fields.list("facts", 50)?,
            routes: fields.list("routes", 100)?,
            schedule_items: fields.list("scheduleItems", 200)?,
            notes: fields.list("notes", 50)?,
        })
    }
}

impl Input for TemplateBooking {
    fn read(value: &Value) -> Checked<Self> {
        Ok(Self {
            booking: Booking::read(value)?,
            attachments: Fields::of(value)?.list("attachments", 20)?,
        })
    }
}

impl Input for TemplateSection {
    fn read(value: &Value) -> Checked<Self> {
        Ok(Self {
            section: InfoSection::read(value)?,
            blocks: Fields::of(value)?.list("blocks", 100)?,
        })
    }
}

impl Input for Template {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let template = Self {
            basics: Basics::read(fields, Source::Template)?,
            sidebar_note: fields.optional_text("sidebarNote", 500)?,
            destinations: fields.list("destinations", 20)?,
            flights: fields.list("flights", 20)?,
            lodgings: fields.list("lodgings", 20)?,
            sidebar_links: fields.list("sidebarLinks", 30)?,
            schedule_kinds: match fields.get("scheduleKinds") {
                Some(kinds) => list(kinds, 1..=MAX_KINDS)?,
                None => default_kinds(DEFAULT_LOCALE),
            },
            days: fields.list("days", 100)?,
            bookings: fields.list("bookings", 100)?,
            info_sections: fields.list("infoSections", 50)?,
        };
        template.basics.check(Source::Template)?;
        check_keys(template.schedule_kinds.iter())?;
        let keys: HashSet<_> = template.schedule_kinds.iter().map(|kind| kind.key.as_str()).collect();
        let mut items = template.days.iter().flat_map(|day| &day.schedule_items);
        if !items.all(|item| keys.contains(item.kind.as_str())) {
            return Err(Issue("validation.scheduleKindReference"));
        }
        Ok(template)
    }
}

fn rows<T>(stored: Vec<Stored<T>>) -> Vec<T> {
    stored.into_iter().map(|stored| stored.row).collect()
}

impl Template {
    pub fn with_unknown_places(trip: TripDetail) -> Self {
        let keys: HashMap<_, _> = trip
            .schedule_kinds
            .iter()
            .map(|kind| (kind.id.clone(), kind.row.key.clone()))
            .collect();
        let item = |item: super::content::ScheduleItem| TemplateItem {
            kind: keys.get(&item.kind_id).cloned().unwrap_or_else(|| DEFAULT_KIND_KEY.to_owned()),
            time_label: item.time_label,
            title: item.title,
            note: item.note,
            buffer_note: item.buffer_note,
            map_query: item.map_query,
        };
        let days = trip.days.into_iter().map(|day| TemplateDay {
            day: day.day.row,
            facts: rows(day.facts),
            routes: rows(day.routes),
            schedule_items: rows(day.schedule_items).into_iter().map(item).collect(),
            notes: rows(day.notes),
        });
        let bookings = trip.bookings.into_iter().map(|booking| TemplateBooking {
            booking: booking.booking.row,
            attachments: booking.attachments.into_iter().map(|attachment| attachment.link).collect(),
        });
        let sections = trip.info_sections.into_iter().map(|section| TemplateSection {
            section: section.section.row,
            blocks: rows(section.blocks),
        });
        Self {
            basics: trip.basics,
            sidebar_note: trip.sidebar_note,
            destinations: rows(trip.destinations),
            flights: rows(trip.flights),
            lodgings: rows(trip.lodgings),
            sidebar_links: rows(trip.sidebar_links),
            days: days.collect(),
            bookings: bookings.collect(),
            info_sections: sections.collect(),
            schedule_kinds: rows(trip.schedule_kinds),
        }
    }
}

/// Leaves out places that are not known anymore, because the template could not be read again with them.
impl From<TripDetail> for Template {
    fn from(trip: TripDetail) -> Self {
        let mut template = Self::with_unknown_places(trip);
        let airport = &mut template.basics.departure_airport_code;
        *airport = airport.take().filter(|code| AIRPORT_CODES.contains(&code.as_str()));
        template
            .destinations
            .retain(|destination| COUNTRY_CODES.contains(&destination.country_code.as_str()));
        template
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn begins_with_the_kinds_of_the_original() {
        for (locale, kinds) in golden::cases(include_str!("../../tools/compare/golden/trip/default-kinds.json")) {
            assert_eq!(
                serde_json::to_value(default_kinds(locale.as_str().unwrap())).unwrap(),
                kinds,
                "{locale}"
            );
        }
    }
}
