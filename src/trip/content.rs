//! What visitors write about a trip: the trip itself and the rows below it.

use std::collections::HashSet;

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::Value;
use sqlx::FromRow;

use super::{
    input::{Checked, Fields, Input, Issue},
    place::{AIRPORT_CODES, COUNTRY_CODES},
    record::{Edited, Row, Statement, row},
};

const DIRECTIONS: [&str; 2] = ["outbound", "inbound"];
const PRIORITIES: [&str; 4] = ["p1", "p2", "p3", "onsite"];
const BLOCK_KINDS: [&str; 4] = ["paragraph", "bullet", "heading", "day_table"];
const ATTACHMENT_KINDS: [&str; 2] = ["image", "link"];
const COLORS: [&str; 9] = [
    "muted",
    "success",
    "warning",
    "destructive",
    "chart-1",
    "chart-2",
    "chart-3",
    "chart-4",
    "chart-5",
];
const MAX_NOTE_LENGTH: usize = 2000;
const MAX_LENGTH_OF_STAY: i32 = 365;
const MAX_MINUTES: i32 = 10_000;
pub const MAX_KIND_KEY_LENGTH: usize = 40;

/// How the dates of a trip are checked. The form says more about them than a template does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Form,
    Template,
}

/// What a trip says about itself.
#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Basics {
    pub title: String,
    pub eyebrow: Option<String>,
    pub destination: String,
    pub departure_airport_code: Option<String>,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    #[sqlx(rename = "nights")]
    pub custom_nights: Option<i32>,
    #[sqlx(rename = "days")]
    pub custom_days: Option<i32>,
    pub period_note: Option<String>,
    pub disclaimer: Option<String>,
    pub verified_on: Option<NaiveDate>,
    pub buffer_policy: Option<String>,
    pub booking_note: Option<String>,
    pub footer_note: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    pub country_code: String,
    pub city: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Flight {
    pub direction: String,
    pub label: String,
    pub depart_code: String,
    pub depart_time: String,
    pub depart_terminal: Option<String>,
    pub arrive_code: String,
    pub arrive_time: String,
    pub arrive_terminal: Option<String>,
    pub flight_number: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Lodging {
    pub name: String,
    pub name_local: Option<String>,
    pub address: Option<String>,
    pub access_note: Option<String>,
    pub check_in: Option<String>,
    pub check_out: Option<String>,
    pub url: Option<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
pub struct SidebarLink {
    pub label: String,
    pub url: String,
    pub description: Option<String>,
}

/// A kind of entry in the schedule of a trip, such as one that is only planned.
#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleKind {
    pub key: String,
    pub label: String,
    pub legend_label: String,
    pub color_token: String,
    pub buffer_label: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Day {
    pub date: NaiveDate,
    pub short_label: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub overview: Option<String>,
    pub plan_headline: Option<String>,
    pub plan_note: Option<String>,
    pub closing_headline: Option<String>,
    pub closing_note: Option<String>,
    pub morning_summary: Option<String>,
    pub afternoon_summary: Option<String>,
    pub evening_summary: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

/// How to get from one place to another.
#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub origin: String,
    pub destination: String,
    pub minutes: i32,
    pub path_text: Option<String>,
    pub formula: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleItem {
    pub time_label: String,
    pub title: String,
    pub kind_id: String,
    pub note: Option<String>,
    pub buffer_note: Option<String>,
    pub map_query: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DayNote {
    pub leading: Option<String>,
    pub link_label: Option<String>,
    pub link_url: Option<String>,
    pub trailing: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Booking {
    pub title: String,
    pub when_label: Option<String>,
    pub priority: String,
    pub link_label: Option<String>,
    pub link_url: Option<String>,
    pub action_note: Option<String>,
    pub plan_status: Option<String>,
}

/// A picture or a page that belongs to a booking.
#[derive(Clone, Debug, Serialize, FromRow)]
pub struct AttachmentLink {
    pub kind: String,
    pub url: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub link: AttachmentLink,
    pub upload_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct InfoSection {
    pub title: String,
    pub is_default_open: bool,
}

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct InfoBlock {
    pub kind: String,
    pub emphasis: Option<String>,
    pub text: Option<String>,
    pub link_label: Option<String>,
    pub link_url: Option<String>,
}

/// A day with everything on it, as it was submitted.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedDay {
    #[serde(flatten)]
    pub day: Edited<Day>,
    pub facts: Vec<Edited<Fact>>,
    pub routes: Vec<Edited<Route>>,
    pub schedule_items: Vec<Edited<ScheduleItem>>,
    pub notes: Vec<Edited<DayNote>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EditedBooking {
    #[serde(flatten)]
    pub booking: Edited<Booking>,
    pub attachments: Vec<Edited<Attachment>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EditedSection {
    #[serde(flatten)]
    pub section: Edited<InfoSection>,
    pub blocks: Vec<Edited<InfoBlock>>,
}

impl Row for Basics {
    const TABLE: &'static str = "trip_trip";
    const PARENT: (&'static str, &'static str) = ("owner_id", "ownerId");
    const COLUMNS: &'static [&'static str] = &[
        "title",
        "eyebrow",
        "destination",
        "departure_airport_code",
        "start_date",
        "end_date",
        "nights",
        "days",
        "period_note",
        "disclaimer",
        "verified_on",
        "buffer_policy",
        "booking_note",
        "footer_note",
    ];

    fn bind<'q>(&'q self, statement: Statement<'q>) -> Statement<'q> {
        statement
            .bind(&self.title)
            .bind(&self.eyebrow)
            .bind(&self.destination)
            .bind(&self.departure_airport_code)
            .bind(self.start_date)
            .bind(self.end_date)
            .bind(self.custom_nights)
            .bind(self.custom_days)
            .bind(&self.period_note)
            .bind(&self.disclaimer)
            .bind(self.verified_on)
            .bind(&self.buffer_policy)
            .bind(&self.booking_note)
            .bind(&self.footer_note)
    }
}

row!(Destination, "trip_destination", "trip_id" as "tripId", [country_code, city], IS_DATED: bool = true);
row!(
    Flight,
    "trip_flight",
    "trip_id" as "tripId",
    [direction, label, depart_code, depart_time, depart_terminal, arrive_code, arrive_time, arrive_terminal, flight_number, note]
);
row!(
    Lodging,
    "trip_lodging",
    "trip_id" as "tripId",
    [name, name_local, address, access_note, check_in, check_out, url, note]
);
row!(SidebarLink, "trip_sidebar_link", "trip_id" as "tripId", [label, url, description]);
row!(
    ScheduleKind,
    "trip_schedule_kind",
    "trip_id" as "tripId",
    [key, label, legend_label, color_token, buffer_label]
);
row!(
    Day,
    "trip_day",
    "trip_id" as "tripId",
    [
        date,
        short_label,
        title,
        subtitle,
        overview,
        plan_headline,
        plan_note,
        closing_headline,
        closing_note,
        morning_summary,
        afternoon_summary,
        evening_summary
    ],
    POSITION: (&'static str, &'static str) = ("day_index", "dayIndex")
);
row!(Fact, "trip_day_fact", "day_id" as "dayId", [label, value]);
row!(Route, "trip_route", "day_id" as "dayId", [origin, destination, minutes, path_text, formula]);
row!(
    ScheduleItem,
    "trip_schedule_item",
    "day_id" as "dayId",
    [time_label, title, kind_id, note, buffer_note, map_query]
);
row!(DayNote, "trip_day_note", "day_id" as "dayId", [leading, link_label, link_url, trailing]);
row!(
    Booking,
    "trip_booking",
    "trip_id" as "tripId",
    [title, when_label, priority, link_label, link_url, action_note, plan_status]
);
row!(InfoSection, "trip_info_section", "trip_id" as "tripId", [title, is_default_open]);
row!(
    InfoBlock,
    "trip_info_block",
    "section_id" as "sectionId",
    [kind, emphasis, text, link_label, link_url]
);

impl Row for Attachment {
    const TABLE: &'static str = "trip_booking_attachment";
    const PARENT: (&'static str, &'static str) = ("booking_id", "bookingId");
    const COLUMNS: &'static [&'static str] = &["kind", "url", "label", "upload_id"];

    fn bind<'q>(&'q self, statement: Statement<'q>) -> Statement<'q> {
        let AttachmentLink { kind, url, label } = &self.link;
        statement.bind(kind).bind(url).bind(label).bind(&self.upload_id)
    }
}

impl Basics {
    pub fn read(fields: Fields<'_>, source: Source) -> Checked<Self> {
        let period_date = |name, empty| match source {
            Source::Form => fields.date_or(name, Issue(empty)),
            Source::Template => fields.date(name),
        };
        Ok(Self {
            title: fields.text("title", 1..=120)?,
            eyebrow: fields.optional_text("eyebrow", 120)?,
            destination: fields.text("destination", 1..=120)?,
            departure_airport_code: match fields.get("departureAirportCode").and_then(Value::as_str) {
                Some("") => None,
                _ => fields.optional_choice("departureAirportCode", &AIRPORT_CODES)?,
            },
            start_date: period_date("startDate", "validation.tripStartDateRequired")?,
            end_date: period_date("endDate", "validation.tripEndDateRequired")?,
            custom_nights: fields.optional_integer("customNights", 0..=MAX_LENGTH_OF_STAY)?,
            custom_days: fields.optional_integer("customDays", 0..=MAX_LENGTH_OF_STAY)?,
            period_note: fields.optional_text("periodNote", 200)?,
            disclaimer: fields.optional_text("disclaimer", 300)?,
            verified_on: fields.optional_date("verifiedOn")?,
            buffer_policy: fields.optional_text("bufferPolicy", MAX_NOTE_LENGTH)?,
            booking_note: fields.optional_text("bookingNote", MAX_NOTE_LENGTH)?,
            footer_note: fields.optional_text("footerNote", MAX_NOTE_LENGTH)?,
        })
    }

    /// Looks at values that have to fit together, once each of them is fine. Only the form minds a trip that ends before it starts.
    pub fn check(&self, source: Source) -> Checked<()> {
        if source == Source::Form && self.end_date < self.start_date {
            return Err(Issue("validation.endDateBeforeStart"));
        }
        if self.custom_nights.is_some() != self.custom_days.is_some() {
            return Err(Issue("validation.tripLengthPair"));
        }
        Ok(())
    }
}

impl Input for Destination {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            country_code: fields.choice("countryCode", &COUNTRY_CODES)?,
            city: fields.optional_text("city", 80)?,
        })
    }
}

impl Input for Flight {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            direction: fields.choice("direction", &DIRECTIONS)?,
            label: fields.text("label", 1..=120)?,
            depart_code: fields.text("departCode", 3..=8)?,
            depart_time: fields.text("departTime", 1..=8)?,
            depart_terminal: fields.optional_text("departTerminal", 32)?,
            arrive_code: fields.text("arriveCode", 3..=8)?,
            arrive_time: fields.text("arriveTime", 1..=8)?,
            arrive_terminal: fields.optional_text("arriveTerminal", 32)?,
            flight_number: fields.optional_text("flightNumber", 32)?,
            note: fields.optional_text("note", 200)?,
        })
    }
}

impl Input for Lodging {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            name: fields.text("name", 1..=160)?,
            name_local: fields.optional_text("nameLocal", 160)?,
            address: fields.optional_text("address", 255)?,
            access_note: fields.optional_text("accessNote", 255)?,
            check_in: fields.optional_text("checkIn", 8)?,
            check_out: fields.optional_text("checkOut", 8)?,
            url: fields.optional_link("url")?,
            note: fields.optional_text("note", 255)?,
        })
    }
}

impl Input for SidebarLink {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            label: fields.text("label", 1..=80)?,
            url: fields.link("url")?,
            description: fields.optional_text("description", 200)?,
        })
    }
}

impl Input for ScheduleKind {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let key = fields.text("key", 1..=MAX_KIND_KEY_LENGTH)?;
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        if !key.bytes().all(is_plain) {
            return Err(Issue("validation.scheduleKindKeyPattern"));
        }
        Ok(Self {
            key,
            label: fields.text("label", 1..=40)?,
            legend_label: fields.text("legendLabel", 1..=80)?,
            color_token: fields.choice_or("colorToken", &COLORS, "muted")?,
            buffer_label: fields.optional_text("bufferLabel", 80)?,
        })
    }
}

impl Input for Day {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            date: fields.date("date")?,
            short_label: fields.text("shortLabel", 1..=40)?,
            title: fields.text("title", 1..=120)?,
            subtitle: fields.optional_text("subtitle", 200)?,
            overview: fields.optional_text("overview", MAX_NOTE_LENGTH)?,
            plan_headline: fields.optional_text("planHeadline", 255)?,
            plan_note: fields.optional_text("planNote", MAX_NOTE_LENGTH)?,
            closing_headline: fields.optional_text("closingHeadline", 255)?,
            closing_note: fields.optional_text("closingNote", MAX_NOTE_LENGTH)?,
            morning_summary: fields.optional_text("morningSummary", 120)?,
            afternoon_summary: fields.optional_text("afternoonSummary", 120)?,
            evening_summary: fields.optional_text("eveningSummary", 120)?,
        })
    }
}

impl Input for Fact {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            label: fields.text("label", 1..=80)?,
            value: fields.text("value", 1..=255)?,
        })
    }
}

impl Input for Route {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            origin: fields.text("origin", 1..=120)?,
            destination: fields.text("destination", 1..=120)?,
            minutes: fields.integer("minutes", 0..=MAX_MINUTES)?,
            path_text: fields.optional_text("pathText", 255)?,
            formula: fields.optional_text("formula", 255)?,
        })
    }
}

impl Input for ScheduleItem {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            time_label: fields.text("timeLabel", 1..=40)?,
            title: fields.text("title", 1..=200)?,
            note: fields.optional_text("note", 300)?,
            buffer_note: fields.optional_text("bufferNote", 80)?,
            map_query: fields.optional_text("mapQuery", 200)?,
            kind_id: fields.uuid("kindId")?,
        })
    }
}

impl Input for DayNote {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            leading: fields.optional_text("leading", MAX_NOTE_LENGTH)?,
            link_label: fields.optional_text("linkLabel", 120)?,
            link_url: fields.optional_link("linkUrl")?,
            trailing: fields.optional_text("trailing", MAX_NOTE_LENGTH)?,
        })
    }
}

impl Input for Booking {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            title: fields.text("title", 1..=120)?,
            when_label: fields.optional_text("whenLabel", 120)?,
            priority: fields.choice_or("priority", &PRIORITIES, "p2")?,
            link_label: fields.optional_text("linkLabel", 120)?,
            link_url: fields.optional_link("linkUrl")?,
            action_note: fields.optional_text("actionNote", 200)?,
            plan_status: fields.optional_text("planStatus", 80)?,
        })
    }
}

impl Input for AttachmentLink {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            kind: fields.choice_or("kind", &ATTACHMENT_KINDS, "link")?,
            url: fields.web_address("url")?,
            label: fields.optional_text("label", 80)?,
        })
    }
}

impl Input for Attachment {
    fn read(value: &Value) -> Checked<Self> {
        Ok(Self {
            link: AttachmentLink::read(value)?,
            upload_id: Fields::of(value)?.optional_uuid("uploadId")?,
        })
    }
}

impl Input for InfoSection {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            title: fields.text("title", 1..=120)?,
            is_default_open: fields.flag_or("isDefaultOpen", false)?,
        })
    }
}

impl Input for InfoBlock {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            kind: fields.choice_or("kind", &BLOCK_KINDS, "paragraph")?,
            emphasis: fields.optional_text("emphasis", 255)?,
            text: fields.optional_text("text", 4000)?,
            link_label: fields.optional_text("linkLabel", 120)?,
            link_url: fields.optional_link("linkUrl")?,
        })
    }
}

impl Input for EditedDay {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            day: Edited::read(value)?,
            facts: fields.list("facts", 50)?,
            routes: fields.list("routes", 100)?,
            schedule_items: fields.list("scheduleItems", 200)?,
            notes: fields.list("notes", 50)?,
        })
    }
}

/// Unlike a template, the form puts no limit on what is below a booking or a section.
impl Input for EditedBooking {
    fn read(value: &Value) -> Checked<Self> {
        Ok(Self {
            booking: Edited::read(value)?,
            attachments: Fields::of(value)?.list("attachments", usize::MAX)?,
        })
    }
}

impl Input for EditedSection {
    fn read(value: &Value) -> Checked<Self> {
        Ok(Self {
            section: Edited::read(value)?,
            blocks: Fields::of(value)?.list("blocks", usize::MAX)?,
        })
    }
}

/// Whether no two kinds have the same key.
pub fn check_keys<'a>(mut kinds: impl Iterator<Item = &'a ScheduleKind>) -> Checked<()> {
    let mut keys = HashSet::new();
    if kinds.all(|kind| keys.insert(kind.key.as_str())) {
        Ok(())
    } else {
        Err(Issue("validation.scheduleKindDuplicate"))
    }
}
