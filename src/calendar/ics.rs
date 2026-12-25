use std::fmt::{Display, Write};

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

use super::{
    CalendarEvent, EventContent, EventStatus, Recurrence, Transparency, clock_reading, closest_storable,
    event::BusyTime,
    recurrence::{Frequency, is_weekday},
};
use crate::time::Timestamp;

pub(super) const DATE: &str = "%Y%m%d";
pub(super) const DATE_TIME: &str = "%Y%m%dT%H%M%S";
const ALL_DAY: TimeDelta = TimeDelta::days(1);
const DEFAULT_DURATION: TimeDelta = TimeDelta::hours(1);

/// The lines of an iCalendar file.
#[derive(Default)]
struct Lines(String);

impl Lines {
    fn push(&mut self, line: impl Display) {
        if !self.0.is_empty() {
            self.0.push_str("\r\n");
        }
        write!(self.0, "{line}").expect("writing to a string never fails");
    }

    fn property(&mut self, name: &str, value: impl Display) {
        self.push(format_args!("{name}:{value}"));
    }

    fn text(&mut self, name: &str, value: Option<&str>) {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            self.property(name, escape(value));
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace(';', r"\;")
        .replace(',', r"\,")
        .replace("\r\n", r"\n")
        .replace(['\r', '\n'], r"\n")
}

fn unescape(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            plain.push(char);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => plain.push('\n'),
            Some(escaped @ ('\\' | ',' | ';')) => plain.push(escaped),
            Some(other) => plain.extend(['\\', other]),
            None => plain.push('\\'),
        }
    }
    plain
}

/// Splits a list at its commas, except for escaped ones.
fn split_list(text: &str) -> Vec<String> {
    let mut items = vec![String::new()];
    let mut is_escaped = false;
    for char in text.chars() {
        if char == ',' && !is_escaped {
            items.push(String::new());
            continue;
        }
        is_escaped = char == '\\' && !is_escaped;
        items.last_mut().expect("there is always an item").push(char);
    }
    items.iter().map(|item| unescape(item)).collect()
}

/// Describes a timezone whose offset is the same all year. Others cannot be expressed this way and are left out.
pub fn zone_component(timezone: &str) -> Option<String> {
    let zone: Tz = timezone.parse().ok()?;
    let year = Utc::now().year();
    let mut offsets = (1..=12)
        .filter_map(|month| NaiveDate::from_ymd_opt(year, month, 1)?.and_hms_opt(0, 0, 0))
        .map(|instant| zone.offset_from_utc_datetime(&instant).fix());
    let offset = offsets.next()?;
    if offsets.any(|other| other != offset) {
        return None;
    }
    let offset = offset.to_string().replace(':', "");
    let mut lines = Lines::default();
    lines.push("BEGIN:VTIMEZONE");
    lines.property("TZID", timezone);
    lines.push("BEGIN:STANDARD");
    lines.property("TZNAME", timezone);
    lines.property("DTSTART", "19700101T000000");
    lines.property("TZOFFSETFROM", &offset);
    lines.property("TZOFFSETTO", &offset);
    lines.push("END:STANDARD");
    lines.push("END:VTIMEZONE");
    Some(lines.0)
}

/// Writes events as an iCalendar file.
pub fn write_calendar(events: &[CalendarEvent], name: &str, domain: &str, timezone: &str) -> String {
    let mut lines = Lines::default();
    lines.push("BEGIN:VCALENDAR");
    lines.property("VERSION", "2.0");
    lines.property("PRODID", format_args!("-//{domain}//B-Calendar//EN"));
    lines.property("CALSCALE", "GREGORIAN");
    lines.property("METHOD", "PUBLISH");
    lines.property("X-WR-CALNAME", escape(name));
    lines.property("X-WR-TIMEZONE", timezone);
    if let Some(zone) = zone_component(timezone) {
        lines.push(zone);
    }
    let now = Utc::now();
    for event in events {
        write_event(&mut lines, event, timezone);
        lines.property("DTSTAMP", now.format("%Y%m%dT%H%M%SZ"));
        lines.push("END:VEVENT");
    }
    lines.push("END:VCALENDAR");
    lines.0
}

/// Finds the instant at which the clocks of a timezone show a time. Times that the clocks skip are taken as UTC.
fn instant_of(clock_reading: Timestamp, zone: Tz) -> Timestamp {
    zone.from_local_datetime(&clock_reading.utc().naive_utc())
        .latest()
        .map_or(clock_reading, |instant| instant.to_utc().into())
}

fn write_event(lines: &mut Lines, event: &CalendarEvent, timezone: &str) {
    let content = &event.content;
    lines.push("BEGIN:VEVENT");
    lines.property("UID", &event.uid);
    for (name, time) in [("DTSTART", content.dtstart), ("DTEND", content.dtend)] {
        if content.is_all_day {
            lines.push(format_args!("{name};VALUE=DATE:{}", time.utc().format(DATE)));
        } else {
            lines.push(format_args!("{name};TZID={timezone}:{}", time.utc().format(DATE_TIME)));
        }
    }
    lines.property("SUMMARY", escape(&content.summary));
    lines.text("DESCRIPTION", content.description.as_deref());
    lines.text("LOCATION", content.location.as_deref());
    if let Some(rule) = &content.rrule {
        let zone = timezone.parse().unwrap_or(Tz::UTC);
        let until = rule.until.map(|until| {
            if content.is_all_day {
                until
            } else {
                closest_storable(instant_of(until, zone))
            }
        });
        lines.property("RRULE", Recurrence { until, ..rule.clone() }.to_ics(content.is_all_day));
    }
    for date in content.exdate.iter().flatten() {
        if content.is_all_day {
            lines.push(format_args!("EXDATE;VALUE=DATE:{}", date.split('T').next().unwrap_or_default()));
        } else if NaiveDateTime::parse_from_str(date, DATE_TIME).is_ok() {
            lines.push(format_args!("EXDATE;TZID={timezone}:{date}"));
        } else {
            lines.property("EXDATE", date);
        }
    }
    lines.property("SEQUENCE", event.sequence);
    if let Some(status) = content.status {
        lines.property("STATUS", <&str>::from(status));
    }
    if let Some(transparency) = content.transp {
        lines.property("TRANSP", <&str>::from(transparency));
    }
    if let Some(priority) = content.priority {
        lines.property("PRIORITY", priority);
    }
    if let Some(categories) = content.categories.as_ref().filter(|categories| !categories.is_empty()) {
        let categories: Vec<_> = categories.iter().map(|category| escape(category)).collect();
        lines.property("CATEGORIES", categories.join(","));
    }
    lines.property("CREATED", event.created_at.utc().format("%Y%m%dT%H%M%SZ"));
    lines.property("LAST-MODIFIED", event.updated_at.utc().format("%Y%m%dT%H%M%SZ"));
}

/// Writes the times at which a user is busy.
pub fn free_busy_calendar(periods: &[BusyTime], from: Timestamp, to: Timestamp) -> String {
    let format = |time: Timestamp| time.utc().format("%Y%m%dT%H%M%SZ").to_string();
    let mut lines = Lines::default();
    lines.push("BEGIN:VCALENDAR");
    lines.property("VERSION", "2.0");
    lines.property("PRODID", "-//b-calendar//FreeBusy//EN");
    lines.property("METHOD", "REPLY");
    lines.push("BEGIN:VFREEBUSY");
    lines.property("DTSTAMP", format(Timestamp::now()));
    lines.property("DTSTART", format(from));
    lines.property("DTEND", format(to));
    for period in periods {
        let kind = if period.is_tentative { "BUSY-TENTATIVE" } else { "BUSY" };
        lines.push(format_args!(
            "FREEBUSY;FBTYPE={kind}:{}/{}",
            format(period.start),
            format(period.end)
        ));
    }
    lines.push("END:VFREEBUSY");
    lines.push("END:VCALENDAR");
    lines.0
}

/// The first event of an iCalendar file.
#[derive(Debug)]
pub struct ParsedEvent {
    pub uid: String,
    pub content: EventContent,
}

impl ParsedEvent {
    /// Reads the first event that is not merely an exception of a repeating one.
    /// All times are converted to clock readings in the timezone of the user.
    pub fn parse(ics: &str, timezone: &str) -> Option<Self> {
        let zone: Tz = timezone.parse().unwrap_or(Tz::UTC);
        let lines = unfold(ics);
        let mut lines = lines.iter().map(String::as_str);
        while lines.by_ref().any(|line| line == "BEGIN:VEVENT") {
            let event = EventFields::read(&mut lines, zone);
            if !event.is_exception {
                return event.finish();
            }
        }
        None
    }
}

/// Joins the lines that were broken because they were too long.
fn unfold(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in ics.lines() {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(previous)) => previous.push_str(rest),
            (Some(_), None) => {}
            (None, _) => lines.push(line.to_owned()),
        }
    }
    lines
}

#[derive(Default)]
struct EventFields {
    uid: String,
    summary: String,
    description: Option<String>,
    location: Option<String>,
    start: Option<(Timestamp, bool)>,
    end: Option<Timestamp>,
    rrule: Option<Recurrence>,
    exdate: Vec<String>,
    status: Option<EventStatus>,
    transp: Option<Transparency>,
    priority: Option<i8>,
    categories: Option<Vec<String>>,
    is_exception: bool,
}

impl EventFields {
    fn read<'a>(lines: &mut impl Iterator<Item = &'a str>, zone: Tz) -> Self {
        let mut event = Self::default();
        let mut is_in_alarm = false;
        for line in lines {
            match line {
                "END:VEVENT" => break,
                "BEGIN:VALARM" => is_in_alarm = true,
                "END:VALARM" => is_in_alarm = false,
                _ if is_in_alarm => {}
                _ => {
                    if let Some((name, value)) = line.split_once(':') {
                        let (name, parameters) = name.split_once(';').unwrap_or((name, ""));
                        event.set(name, parameters, value, zone);
                    }
                }
            }
        }
        event
    }

    fn set(&mut self, name: &str, parameters: &str, value: &str, zone: Tz) {
        match name {
            "UID" => value.clone_into(&mut self.uid),
            "RECURRENCE-ID" => self.is_exception = true,
            "SUMMARY" => self.summary = unescape(value),
            "DESCRIPTION" => self.description = Some(unescape(value)),
            "LOCATION" => self.location = Some(unescape(value)),
            "DTSTART" => self.start = parse_date_time(value, parameters, zone),
            "DTEND" => self.end = parse_date_time(value, parameters, zone).map(|(end, _)| end),
            "RRULE" => self.rrule = parse_rule(value, zone),
            "STATUS" => self.status = value.parse().ok(),
            "TRANSP" => self.transp = value.parse().ok(),
            "PRIORITY" => self.priority = value.parse().ok(),
            "CATEGORIES" => self.categories = Some(split_list(value)),
            "EXDATE" => self
                .exdate
                .extend(value.split(',').map(|date| parse_exception(date, parameters, zone))),
            _ => {}
        }
    }

    fn finish(self) -> Option<ParsedEvent> {
        let (dtstart, is_all_day) = self.start?;
        if self.uid.is_empty() || self.summary.is_empty() {
            return None;
        }
        let default_duration = if is_all_day { ALL_DAY } else { DEFAULT_DURATION };
        Some(ParsedEvent {
            uid: self.uid,
            content: EventContent {
                summary: self.summary,
                description: self.description,
                location: self.location,
                dtstart,
                dtend: self.end.unwrap_or(dtstart + default_duration),
                is_all_day,
                rrule: self.rrule,
                exdate: Some(self.exdate),
                status: self.status,
                transp: self.transp,
                priority: self.priority,
                categories: self.categories,
                color: None,
                group_id: None,
            },
        })
    }
}

/// Reads a time without parameters, such as those in queries.
pub fn parse_time(value: &str, timezone: &str) -> Option<Timestamp> {
    let zone = timezone.parse().unwrap_or(Tz::UTC);
    parse_date_time(value, "", zone).map(|(time, _)| time)
}

/// Returns a clock reading in the given timezone, and whether the value was a date without a time.
pub(super) fn parse_date_time(value: &str, parameters: &str, zone: Tz) -> Option<(Timestamp, bool)> {
    let is_date = value.len() == 8 || parameters.split(';').any(|parameter| parameter == "VALUE=DATE");
    if is_date {
        let date = NaiveDate::parse_from_str(value.get(..8)?, DATE).ok()?;
        return Some((date.and_time(NaiveTime::MIN).and_utc().into(), true));
    }
    let is_utc = value.ends_with('Z');
    let local = NaiveDateTime::parse_from_str(value.trim_end_matches('Z'), DATE_TIME).ok()?;
    let named_zone = parameters
        .split(';')
        .find_map(|parameter| parameter.strip_prefix("TZID="))
        .map(|name| name.trim_matches('"').parse().unwrap_or(zone));
    let source = named_zone.unwrap_or(if is_utc { Tz::UTC } else { zone });
    if source == zone {
        return Some((local.and_utc().into(), false));
    }
    let instant = source.from_local_datetime(&local).earliest()?;
    Some((clock_reading(instant.to_utc().into(), zone), false))
}

/// Reads when a repetition is left out, as a clock reading like the start of the event. Dates and instants stay as they are.
fn parse_exception(value: &str, parameters: &str, zone: Tz) -> String {
    match parse_date_time(value, parameters, zone) {
        Some((time, false)) if !value.ends_with('Z') => time.utc().format(DATE_TIME).to_string(),
        _ => value.to_owned(),
    }
}

fn parse_rule(value: &str, zone: Tz) -> Option<Recurrence> {
    let mut frequency: Option<Frequency> = None;
    let (mut interval, mut count, mut until) = (None, None, None);
    let (mut by_day, mut by_month, mut by_month_day) = (None, None, None);
    for (name, value) in value.split(';').filter_map(|part| part.split_once('=')) {
        match name {
            "FREQ" => frequency = value.parse().ok(),
            "INTERVAL" => interval = value.parse().ok(),
            "COUNT" => count = value.parse().ok(),
            "UNTIL" => until = parse_date_time(value, "", zone).map(|(time, _)| time),
            "BYDAY" => by_day = Some(value.split(',').filter(|day| is_weekday(day)).map(str::to_owned).collect()),
            "BYMONTH" => by_month = Some(value.split(',').filter_map(|month| month.parse().ok()).collect()),
            "BYMONTHDAY" => by_month_day = Some(value.split(',').filter_map(|day| day.parse().ok()).collect()),
            _ => {}
        }
    }
    Some(Recurrence {
        freq: frequency?,
        interval,
        count,
        until,
        by_day: by_day.filter(|days: &Vec<String>| !days.is_empty()),
        by_month: by_month.filter(|months: &Vec<u8>| !months.is_empty()),
        by_month_day: by_month_day.filter(|days: &Vec<i8>| !days.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEOUL: &str = "Asia/Seoul";

    fn parse(properties: &str) -> Option<ParsedEvent> {
        let ics = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{properties}\r\nEND:VEVENT\r\nEND:VCALENDAR");
        ParsedEvent::parse(&ics, SEOUL)
    }

    #[test]
    fn converts_times_to_the_clock_of_the_user() {
        for (start, expected) in [
            ("DTSTART:20260101T000000Z", "2026-01-01T09:00:00.000Z"),
            ("DTSTART:20260101T090000", "2026-01-01T09:00:00.000Z"),
            ("DTSTART;TZID=Asia/Seoul:20260101T090000", "2026-01-01T09:00:00.000Z"),
            ("DTSTART;TZID=America/New_York:20260701T090000", "2026-07-01T22:00:00.000Z"),
            ("DTSTART;TZID=Unknown/Zone:20260101T090000", "2026-01-01T09:00:00.000Z"),
            ("DTSTART;VALUE=DATE:20260101", "2026-01-01T00:00:00.000Z"),
        ] {
            let event = parse(&format!("UID:a\r\nSUMMARY:b\r\n{start}")).unwrap();
            assert_eq!(event.content.dtstart.to_string(), expected, "{start}");
        }
    }

    #[test]
    fn reads_folded_and_escaped_text() {
        let event = parse(
            "UID:a\r\nSUMMARY:긴 \r\n  제목\r\nDESCRIPTION:한\\n줄\\, 두\\; 줄\\\\\r\nDTSTART:20260101T000000Z\r\nCATEGORIES:가\\,나,다\r\nBEGIN:VALARM\r\nDESCRIPTION:알림\r\nEND:VALARM",
        )
        .unwrap();
        assert_eq!(event.content.summary, "긴  제목");
        assert_eq!(event.content.description.as_deref(), Some("한\n줄, 두; 줄\\"));
        assert_eq!(event.content.categories.unwrap(), ["가,나", "다"]);
        assert_eq!(event.content.dtend.to_string(), "2026-01-01T10:00:00.000Z");
    }

    #[test]
    fn skips_exceptions_of_repeating_events() {
        let ics = "BEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20260102T000000Z\nSUMMARY:예외\nDTSTART:20260102T000000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nSUMMARY:원본\nDTSTART:20260101T000000Z\nRRULE:FREQ=DAILY;UNTIL=20260201T000000Z;BYDAY=MO,XX\nEND:VEVENT";
        let event = ParsedEvent::parse(ics, "UTC").unwrap();
        assert_eq!(event.content.summary, "원본");
        let rule = event.content.rrule.unwrap();
        assert_eq!(rule.to_ics(false), "FREQ=DAILY;UNTIL=20260201T000000Z;BYDAY=MO");
    }

    #[test]
    fn needs_an_identifier_a_title_and_a_start() {
        assert!(parse("SUMMARY:b\r\nDTSTART:20260101").is_none());
        assert!(parse("UID:a\r\nDTSTART:20260101").is_none());
        assert!(parse("UID:a\r\nSUMMARY:b").is_none());
        assert!(parse("UID:a\r\nSUMMARY:b\r\nDTSTART:soon").is_none());
        assert!(ParsedEvent::parse("", SEOUL).is_none());
    }

    #[test]
    fn describes_only_zones_without_daylight_saving() {
        assert!(zone_component(SEOUL).unwrap().contains("TZOFFSETTO:+0900"));
        assert!(zone_component("America/New_York").is_none());
        assert!(zone_component("Nowhere").is_none());
    }

    fn write(event: &ParsedEvent, timezone: &str) -> String {
        let now = Timestamp::now();
        let stored = CalendarEvent {
            uid: event.uid.clone(),
            content: event.content.clone(),
            sequence: 3,
            created_at: now,
            updated_at: now,
        };
        write_calendar(&[stored], "이름", "example.test", timezone)
    }

    #[test]
    fn keeps_the_end_and_the_exceptions_of_a_repeating_event() {
        let event = parse(
            "UID:a\r\nSUMMARY:b\r\nDTSTART;TZID=Asia/Seoul:20260505T090000\r\nRRULE:FREQ=WEEKLY;UNTIL=20260629T150000Z\r\nEXDATE;TZID=Asia/Seoul:20260512T090000,20260519T090000\r\nEXDATE;TZID=America/New_York:20260525T200000\r\nEXDATE:20260602T000000Z",
        )
        .unwrap();
        assert_eq!(
            event.content.rrule.as_ref().unwrap().until.unwrap().to_string(),
            "2026-06-30T00:00:00.000Z"
        );
        let ics = write(&event, SEOUL);
        for line in [
            "RRULE:FREQ=WEEKLY;UNTIL=20260629T150000Z",
            "EXDATE;TZID=Asia/Seoul:20260512T090000",
            "EXDATE;TZID=Asia/Seoul:20260519T090000",
            "EXDATE;TZID=Asia/Seoul:20260526T090000",
            "EXDATE:20260602T000000Z",
        ] {
            assert!(ics.contains(&format!("\r\n{line}\r\n")), "{line}\n{ics}");
        }
        assert_eq!(
            write(&ParsedEvent::parse(&ics, SEOUL).unwrap(), SEOUL)
                .matches("UNTIL=20260629T150000Z")
                .count(),
            1
        );
    }

    #[test]
    fn writes_only_ends_that_can_be_read_again() {
        let event = parse("UID:a\r\nSUMMARY:b\r\nDTSTART:20260505T090000\r\nRRULE:FREQ=DAILY;UNTIL=99991231T145959Z").unwrap();
        assert_eq!(
            event.content.rrule.as_ref().unwrap().until.unwrap().to_string(),
            "9999-12-31T23:59:59.000Z"
        );
        // The clocks in New York show this time in the year after.
        for (timezone, line) in [
            (SEOUL, "RRULE:FREQ=DAILY;UNTIL=99991231T145959Z"),
            ("America/New_York", "RRULE:FREQ=DAILY;UNTIL=99991231T235959Z"),
        ] {
            let ics = write(&event, timezone);
            assert!(ics.contains(&format!("\r\n{line}\r\n")), "{timezone}\n{ics}");
        }
    }

    #[test]
    fn keeps_the_dates_of_all_day_events() {
        let event =
            parse("UID:a\r\nSUMMARY:b\r\nDTSTART;VALUE=DATE:20260505\r\nRRULE:FREQ=DAILY;UNTIL=20260510\r\nEXDATE;VALUE=DATE:20260507")
                .unwrap();
        let ics = write(&event, SEOUL);
        assert!(
            ics.contains("\r\nRRULE:FREQ=DAILY;UNTIL=20260510\r\nEXDATE;VALUE=DATE:20260507\r\n"),
            "{ics}"
        );
    }

    #[test]
    fn reads_what_it_writes() {
        let event =
            parse("UID:a\r\nSUMMARY:제목\\, 둘\r\nDTSTART:20260101T000000Z\r\nDTEND:20260101T013000Z\r\nSTATUS:TENTATIVE\r\nPRIORITY:5")
                .unwrap();
        let ics = write(&event, SEOUL);
        assert!(ics.contains("\r\nDTSTART;TZID=Asia/Seoul:20260101T090000\r\n"));
        assert!(ics.contains("\r\nSEQUENCE:3\r\nSTATUS:TENTATIVE\r\nPRIORITY:5\r\n"));
        let read = ParsedEvent::parse(&ics, SEOUL).unwrap();
        assert_eq!(format!("{:?}", read.content), format!("{:?}", event.content));
    }
}
