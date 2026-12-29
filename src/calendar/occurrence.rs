//! What happens to an event when only some of its repetitions change.

use std::collections::{BTreeSet, VecDeque};

use chrono::{NaiveDate, TimeDelta};
use chrono_tz::Tz;
use serde::Deserialize;

use super::{
    EventContent, Recurrence,
    ics::{DATE, DATE_TIME, parse_date_time},
    is_storable,
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

/// How many repetitions of an event count as part of a period although they began before it. There are only more when an event
/// lasts much longer than the time between its repetitions, which would fill every day with all that came before.
const MAX_EARLIER_STARTS: usize = 31;
/// How many repetitions are looked at to find one that is also in a newer version.
const MAX_COMPARED: usize = 10_000;

/// Which repetitions a change is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    One,
    Following,
    All,
}

/// Some repetitions of an event, found through the day on which one of them begins.
#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub scope: Scope,
    pub date: NaiveDate,
}

/// Repetitions that are known to take place.
pub(super) struct Selected<'a> {
    event: &'a EventContent,
    scope: Scope,
    /// When the repetition begins that the user chose.
    start: Timestamp,
    zone: Tz,
}

/// Writes which repetition is left out.
fn exception(start: Timestamp, is_all_day: bool) -> String {
    start.utc().format(if is_all_day { DATE } else { DATE_TIME }).to_string()
}

impl EventContent {
    /// The time from the start to the end of every repetition.
    pub(super) fn duration(&self) -> TimeDelta {
        self.dtend - self.dtstart
    }

    /// The repetition that would begin on a day. All of them begin at the same time.
    pub(super) fn start_on(&self, date: NaiveDate) -> Timestamp {
        date.and_time(self.dtstart.utc().time()).and_utc().into()
    }

    /// Finds which repetition an exception leaves out. Clients write it as a clock reading, as an instant or as a day.
    fn left_out(&self, exception: &str, zone: Tz) -> Option<Timestamp> {
        if self.is_all_day {
            let date = NaiveDate::parse_from_str(exception.get(..8)?, DATE).ok()?;
            return Some(self.start_on(date));
        }
        let (time, is_date) = parse_date_time(exception, "", zone)?;
        Some(if is_date { self.start_on(time.utc().date_naive()) } else { time })
    }

    /// Finds when the event begins, in order, and also when repetitions would that were left out.
    fn all_starts(&self) -> impl Iterator<Item = Timestamp> {
        let only = self.rrule.is_none().then_some(self.dtstart);
        self.rrule.iter().flat_map(|rule| rule.starts(self.dtstart)).chain(only)
    }

    /// Finds when the event begins, in order. Events that do not repeat take place whatever their exceptions say.
    pub(super) fn starts(&self, zone: Tz) -> impl Iterator<Item = Timestamp> {
        let exceptions = self.exdate.iter().flatten().filter(|_| self.rrule.is_some());
        let left_out: BTreeSet<_> = exceptions.filter_map(|exception| self.left_out(exception, zone)).collect();
        self.all_starts().filter(move |start| !left_out.contains(start))
    }

    /// Finds when the event begins if it takes place in a period. What began before the period has to last into it, and only the
    /// last of those count.
    pub(super) fn starts_during(&self, from: Option<Timestamp>, to: Option<Timestamp>, zone: Tz) -> impl Iterator<Item = Timestamp> {
        let duration = self.duration();
        let mut starts = self
            .starts(zone)
            .take_while(move |start| to.is_none_or(|to| *start <= to))
            .peekable();
        let mut earlier = VecDeque::new();
        if let Some(from) = from {
            while let Some(start) = starts.next_if(|start| *start < from) {
                if start + duration > from {
                    earlier.push_back(start);
                }
                if earlier.len() > MAX_EARLIER_STARTS {
                    earlier.pop_front();
                }
            }
        }
        earlier.into_iter().chain(starts)
    }

    /// Whether one of the repetitions begins at a time.
    pub(super) fn has_start(&self, start: Timestamp, zone: Tz) -> bool {
        self.starts(zone).take_while(|other| *other <= start).any(|other| other == start)
    }

    /// Whether the repetitions are still on the days on which those of an older version were, as far as they go on.
    pub(super) fn keeps_days_of(&self, old: &Self, zone: Tz) -> bool {
        let first = self.dtstart.utc().date_naive();
        let mut days = old.starts(zone).take(MAX_COMPARED).map(|start| start.utc().date_naive());
        days.find(|day| *day >= first)
            .is_some_and(|day| self.has_start(self.start_on(day), zone))
    }

    /// Finds the repetitions that a user chose. Only days on which the event begins can be chosen.
    pub(super) fn select(&self, Selection { scope, date }: Selection, zone: Tz) -> Result<Selected<'_>> {
        let start = self.start_on(date);
        if !self.has_start(start, zone) {
            return Err(AppError::invalid_field("occurrenceDate", Reason::InvalidValue));
        }
        Ok(Selected {
            event: self,
            scope: if self.rrule.is_some() { scope } else { Scope::All },
            start,
            zone,
        })
    }
}

impl Selected<'_> {
    pub fn is_whole_event(&self) -> bool {
        self.scope == Scope::All
    }

    /// The event without the chosen repetitions, unless nothing is left of it.
    pub fn rest(&self) -> Option<EventContent> {
        let Self { event, start, zone, .. } = *self;
        match self.scope {
            Scope::One => event.starts(zone).any(|other| other != start).then(|| {
                let exceptions = event.exdate.iter().flatten().cloned();
                EventContent {
                    exdate: Some(exceptions.chain([exception(start, event.is_all_day)]).collect()),
                    ..event.clone()
                }
            }),
            Scope::Following => event.starts(zone).next().filter(|first| *first < start).map(|_| {
                let pause = if event.is_all_day {
                    TimeDelta::days(1)
                } else {
                    TimeDelta::seconds(1)
                };
                let end = |rule: &Recurrence| Recurrence {
                    count: None,
                    until: Some(start - pause),
                    ..rule.clone()
                };
                let is_kept = |exception: &&String| self.event.left_out(exception, zone).is_none_or(|left_out| left_out < start);
                EventContent {
                    rrule: event.rrule.as_ref().map(end),
                    exdate: event.exdate.as_ref().map(|dates| dates.iter().filter(is_kept).cloned().collect()),
                    ..event.clone()
                }
            }),
            Scope::All => None,
        }
    }

    /// Changes the chosen repetitions. The change sees the event as if it began with the chosen one, as users do.
    pub fn change(&self, change: impl FnOnce(EventContent) -> Result<EventContent>) -> Result<EventContent> {
        let content = self.changed(change)?;
        // The other repetitions move as far as the chosen one, and long ones may end after the last day.
        is_storable(&content.dtstart, &()).map_err(|_| AppError::invalid_field("scope", Reason::InvalidValue))?;
        is_storable(&content.dtend, &()).map_err(|_| AppError::invalid_field("endDate", Reason::OutOfRange))?;
        Ok(content)
    }

    fn changed(&self, change: impl FnOnce(EventContent) -> Result<EventContent>) -> Result<EventContent> {
        let Self { event, start, .. } = *self;
        let changed = change(EventContent {
            dtstart: start,
            dtend: start + event.duration(),
            ..event.clone()
        })?;
        let Some(rule) = &event.rrule else {
            return Ok(changed);
        };
        let has_other_rule = changed.rrule.as_ref() != Some(rule);
        if self.scope == Scope::One {
            if has_other_rule && changed.rrule.is_some() {
                return Err(AppError::invalid_field("rrule", Reason::InvalidValue));
            }
            return Ok(EventContent {
                rrule: None,
                exdate: None,
                ..changed
            });
        }

        let first = if self.is_whole_event() { event.dtstart } else { start };
        let shift = changed.dtstart - start;
        let rrule = if has_other_rule {
            changed.rrule.clone()
        } else {
            let moved = self.remaining(rule).moved(first, shift);
            Some(moved.ok_or_else(|| AppError::invalid_field("scope", Reason::InvalidValue))?)
        };
        Ok(EventContent {
            dtstart: first + shift,
            dtend: first + shift + changed.duration(),
            exdate: rrule.is_some().then(|| self.moved_exceptions(shift, changed.is_all_day)),
            rrule,
            ..changed
        })
    }

    /// The rule for the chosen repetitions. Those that were left out count as well.
    fn remaining(&self, rule: &Recurrence) -> Recurrence {
        if self.is_whole_event() {
            return rule.clone();
        }
        let earlier = self.event.all_starts().take_while(|other| *other < self.start).count();
        let earlier = u32::try_from(earlier).unwrap_or(u32::MAX);
        Recurrence {
            count: rule.count.map(|count| count.saturating_sub(earlier)),
            ..rule.clone()
        }
    }

    /// The exceptions among the chosen repetitions, written so that they leave out the same ones after those have moved.
    fn moved_exceptions(&self, shift: TimeDelta, is_all_day: bool) -> Vec<String> {
        let has_moved = !shift.is_zero() || is_all_day != self.event.is_all_day;
        let written = |text: &String| match self.event.left_out(text, self.zone) {
            Some(left_out) if !self.is_whole_event() && left_out < self.start => None,
            Some(left_out) if has_moved => Some(exception(left_out + shift, is_all_day)),
            None if !self.is_whole_event() => None,
            _ => Some(text.clone()),
        };
        self.event.exdate.iter().flatten().filter_map(written).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEOUL: Tz = Tz::Asia__Seoul;
    const NEW_YORK: Tz = Tz::America__New_York;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn event(start: &str, end: &str, rule: &str, exceptions: &[&str]) -> EventContent {
        EventContent {
            rrule: serde_json::from_str(rule).unwrap(),
            exdate: Some(exceptions.iter().map(|&exception| exception.to_owned()).collect()),
            ..EventContent::new("제목".to_owned(), at(start), at(end))
        }
    }

    fn all_day(start: &str, end: &str, rule: &str, exceptions: &[&str]) -> EventContent {
        EventContent {
            is_all_day: true,
            ..event(start, end, rule, exceptions)
        }
    }

    fn select<'a>(event: &'a EventContent, scope: Scope, date: &str) -> Selected<'a> {
        event.select(Selection { scope, date: day(date) }, SEOUL).unwrap()
    }

    fn starts(event: &EventContent) -> Vec<Timestamp> {
        event.starts(SEOUL).take(30).collect()
    }

    /// The days on which an event begins during a period.
    fn days_during(event: &EventContent, from: &str, to: &str) -> Vec<String> {
        let starts = event.starts_during(Some(at(from)), Some(at(to)), SEOUL);
        starts.map(|start| start.utc().format("%m-%d").to_string()).collect()
    }

    fn renamed(content: EventContent) -> EventContent {
        EventContent {
            summary: "새 제목".to_owned(),
            ..content
        }
    }

    fn moved_by(shift: TimeDelta) -> impl Fn(EventContent) -> Result<EventContent> {
        move |content| {
            Ok(EventContent {
                dtstart: content.dtstart + shift,
                dtend: content.dtend + shift,
                ..content
            })
        }
    }

    fn refused_field<T>(result: Result<T>) -> (String, Reason) {
        match result.err() {
            Some(AppError::ValidationError(invalid)) => (invalid.fields[0].path.clone(), invalid.fields[0].reason),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn leaves_out_repetitions_in_every_notation() {
        let left_out = |event: &EventContent, zone| -> Vec<String> {
            let every: Vec<_> = event.all_starts().collect();
            let kept: Vec<_> = event.starts(zone).collect();
            let missing = every.into_iter().filter(|start| !kept.contains(start));
            missing.map(|start| start.utc().format("%m-%d").to_string()).collect()
        };
        let daily = r#"{"freq":"DAILY","count":20}"#;
        for (exception, zone, expected) in [
            ("20260303T090000", SEOUL, &["03-03"][..]),
            ("20260303", SEOUL, &["03-03"]),
            ("20260303T000000Z", SEOUL, &["03-03"]),
            // The clocks in New York change on 8 March 2026.
            ("20260307T140000Z", NEW_YORK, &["03-07"]),
            ("20260308T130000Z", NEW_YORK, &["03-08"]),
            ("20260308T140000Z", NEW_YORK, &[]),
            ("20260303T100000", SEOUL, &[]),
            ("2026-03-03", SEOUL, &[]),
            ("soon", SEOUL, &[]),
            ("", SEOUL, &[]),
        ] {
            let timed = event("2026-03-01T09:00:00Z", "2026-03-01T10:00:00Z", daily, &[exception]);
            assert_eq!(left_out(&timed, zone), expected, "{exception} in {zone}");
        }
        for exception in ["20260303", "20260303T000000", "20260303T000000Z", "20260303T150000Z"] {
            for zone in [SEOUL, NEW_YORK] {
                let whole_days = all_day("2026-03-01", "2026-03-02", daily, &[exception]);
                assert_eq!(left_out(&whole_days, zone), ["03-03"], "{exception} in {zone}");
            }
        }
    }

    #[test]
    fn ignores_the_exceptions_of_what_does_not_repeat() {
        let holiday = all_day("2026-05-10", "2026-05-13", "null", &["20260510"]);
        assert_eq!(starts(&holiday), [at("2026-05-10")]);
    }

    #[test]
    fn finds_what_lasts_into_the_period() {
        let trip = all_day("2026-04-06", "2026-04-09", r#"{"freq":"WEEKLY"}"#, &[]);
        assert_eq!(days_during(&trip, "2026-04-29T00:00:00", "2026-05-05T23:59:59"), ["04-27", "05-04"]);
        assert_eq!(days_during(&trip, "2026-04-30T00:00:00", "2026-05-04T00:00:00"), ["05-04"]);
        assert_eq!(days_during(&trip, "2026-04-30T00:00:00", "2026-05-03T23:59:59"), [""; 0]);
        let one_day = all_day("2026-04-01", "2026-04-02", r#"{"freq":"DAILY"}"#, &[]);
        assert_eq!(
            days_during(&one_day, "2026-05-01T00:00:00", "2026-05-02T23:59:59"),
            ["05-01", "05-02"]
        );
        let moment = event("2026-04-01T00:00:00", "2026-04-01T00:00:00", r#"{"freq":"DAILY"}"#, &[]);
        assert_eq!(days_during(&moment, "2026-05-01T00:00:00", "2026-05-01T23:59:59"), ["05-01"]);
        let night = event(
            "2026-04-01T22:00:00",
            "2026-04-02T06:00:00",
            r#"{"freq":"DAILY","count":30}"#,
            &["20260429T220000"],
        );
        assert_eq!(days_during(&night, "2026-04-30T00:00:00", "2026-05-02T23:59:59"), ["04-30"]);
        assert_eq!(days_during(&night, "2026-05-01T05:59:59", "2026-05-02T23:59:59"), ["04-30"]);
        assert_eq!(days_during(&night, "2026-05-01T06:00:00", "2026-05-02T23:59:59"), [""; 0]);
    }

    #[test]
    fn only_counts_the_last_of_many_that_last_into_the_period() {
        let endless = all_day("1996-01-01", "2036-01-01", r#"{"freq":"DAILY"}"#, &["20260430"]);
        let days = days_during(&endless, "2026-05-01T00:00:00", "2026-05-31T23:59:59");
        assert_eq!(days.len(), MAX_EARLIER_STARTS + 31);
        assert_eq!((days[0].as_str(), days[MAX_EARLIER_STARTS - 1].as_str()), ("03-30", "04-29"));
        assert_eq!(
            (days[MAX_EARLIER_STARTS].as_str(), days.last().unwrap().as_str()),
            ("05-01", "05-31")
        );
    }

    #[test]
    fn selects_only_what_takes_place() {
        let weekly = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"WEEKLY","count":3}"#,
            &["20260511T000000Z"],
        );
        assert_eq!(select(&weekly, Scope::One, "2026-05-18").start, at("2026-05-18T09:00:00Z"));
        for date in ["2026-04-27", "2026-05-05", "2026-05-11", "2026-05-25", "+12026-05-04"] {
            for scope in [Scope::One, Scope::Following, Scope::All] {
                let selected = weekly.select(Selection { scope, date: day(date) }, SEOUL).map(drop);
                assert_eq!(
                    refused_field(selected),
                    ("occurrenceDate".to_owned(), Reason::InvalidValue),
                    "{date}"
                );
            }
        }
    }

    #[test]
    fn treats_what_does_not_repeat_as_a_whole() {
        let meeting = event("2026-05-04T09:00:00Z", "2026-05-04T10:00:00Z", "null", &["20260504T090000"]);
        for scope in [Scope::One, Scope::Following, Scope::All] {
            let selected = select(&meeting, scope, "2026-05-04");
            assert!(selected.is_whole_event());
            assert!(selected.rest().is_none());
            let changed = selected.change(moved_by(TimeDelta::days(1))).unwrap();
            assert_eq!(changed.dtstart, at("2026-05-05T09:00:00Z"));
            assert_eq!(changed.exdate, meeting.exdate);
        }
    }

    #[test]
    fn makes_one_repetition_an_event_of_its_own() {
        let weekly = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:30:00Z",
            r#"{"freq":"WEEKLY","count":3}"#,
            &["20260504"],
        );
        let selected = select(&weekly, Scope::One, "2026-05-11");
        let changed = selected.change(|content| Ok(renamed(content))).unwrap();
        assert_eq!(
            (changed.dtstart, changed.dtend),
            (at("2026-05-11T09:00:00Z"), at("2026-05-11T10:30:00Z"))
        );
        assert_eq!((changed.summary.as_str(), changed.rrule, changed.exdate), ("새 제목", None, None));
        let rest = selected.rest().unwrap();
        assert_eq!(rest.exdate.as_ref().unwrap(), &["20260504", "20260511T090000"]);
        assert_eq!(rest.rrule, weekly.rrule);
        assert_eq!(starts(&rest), [at("2026-05-18T09:00:00Z")]);
        assert!(select(&rest, Scope::One, "2026-05-18").rest().is_none());

        let whole_days = all_day("2026-05-04", "2026-05-05", r#"{"freq":"DAILY"}"#, &[]);
        let rest = select(&whole_days, Scope::One, "2026-05-06").rest().unwrap();
        assert_eq!(rest.exdate.unwrap(), ["20260506"]);
    }

    #[test]
    fn does_not_let_one_repetition_repeat_otherwise() {
        let weekly = event("2026-05-04T09:00:00Z", "2026-05-04T10:00:00Z", r#"{"freq":"WEEKLY"}"#, &[]);
        let selected = select(&weekly, Scope::One, "2026-05-11");
        let with_rule = |rule: &str| {
            let rrule = serde_json::from_str(rule).unwrap();
            selected.change(|content| Ok(EventContent { rrule, ..content }))
        };
        assert!(with_rule(r#"{"freq":"WEEKLY"}"#).unwrap().rrule.is_none());
        assert!(with_rule("null").unwrap().rrule.is_none());
        assert_eq!(
            refused_field(with_rule(r#"{"freq":"DAILY"}"#)),
            ("rrule".to_owned(), Reason::InvalidValue)
        );
    }

    #[test]
    fn splits_an_event_without_losing_a_repetition() {
        let timed = |rule, exceptions: &[&str]| event("2026-05-04T09:00:00Z", "2026-05-04T10:00:00Z", rule, exceptions);
        let exceptions = ["20260505T090000", "20260509T000000Z", "20260513"];
        for (series, date) in [
            (timed(r#"{"freq":"DAILY","count":12}"#, &exceptions), "2026-05-08"),
            (timed(r#"{"freq":"DAILY","count":12}"#, &exceptions), "2026-05-15"),
            (
                timed(r#"{"freq":"DAILY","until":"2026-05-14T09:00:00.000Z"}"#, &exceptions),
                "2026-05-10",
            ),
            (timed(r#"{"freq":"DAILY"}"#, &exceptions), "2026-05-06"),
            (
                timed(r#"{"freq":"WEEKLY","interval":2,"byDay":["MO","FR"],"count":9}"#, &[]),
                "2026-05-22",
            ),
            (timed(r#"{"freq":"MONTHLY","interval":3}"#, &[]), "2026-11-04"),
            (
                all_day(
                    "2026-05-04",
                    "2026-05-06",
                    r#"{"freq":"DAILY","interval":2,"count":9}"#,
                    &["20260506", "20260512"],
                ),
                "2026-05-10",
            ),
            (
                all_day("2026-05-04", "2026-05-05", r#"{"freq":"MONTHLY","byDay":["1MO"]}"#, &["20260601"]),
                "2026-07-06",
            ),
        ] {
            let selected = select(&series, Scope::Following, date);
            let (rest, following) = (selected.rest().unwrap(), selected.change(|content| Ok(renamed(content))).unwrap());
            let together = [starts(&rest), starts(&following)].concat();
            assert_eq!(together[..together.len().min(30)], starts(&series), "{:?}", series.rrule);
            assert_eq!(following.dtstart, selected.start);
            assert!(starts(&rest).iter().all(|start| *start < selected.start));
            assert_eq!((rest.duration(), following.duration()), (series.duration(), series.duration()));
        }
    }

    #[test]
    fn ends_the_first_part_right_before_the_second() {
        let timed = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"DAILY","count":5}"#,
            &["20260505T090000", "20260507T090000", "?"],
        );
        let selected = select(&timed, Scope::Following, "2026-05-06");
        let (rest, following) = (selected.rest().unwrap(), selected.change(|content| Ok(renamed(content))).unwrap());
        assert_eq!(rest.rrule.as_ref().unwrap().to_ics(false), "FREQ=DAILY;UNTIL=20260506T085959Z");
        assert_eq!(rest.exdate.unwrap(), ["20260505T090000", "?"]);
        assert_eq!(following.rrule.unwrap().count, Some(3));
        assert_eq!(following.exdate.unwrap(), ["20260507T090000"]);

        let whole_days = all_day("2026-05-04", "2026-05-05", r#"{"freq":"DAILY"}"#, &[]);
        let rest = select(&whole_days, Scope::Following, "2026-05-06").rest().unwrap();
        assert_eq!(rest.rrule.unwrap().to_ics(true), "FREQ=DAILY;UNTIL=20260505");
    }

    #[test]
    fn leaves_nothing_before_the_first_repetition() {
        let weekly = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"WEEKLY","count":4}"#,
            &["20260504T090000"],
        );
        let selected = select(&weekly, Scope::Following, "2026-05-11");
        assert!(selected.rest().is_none());
        assert_eq!(
            selected.change(|content| Ok(renamed(content))).unwrap().rrule.unwrap().count,
            Some(3)
        );
        // The rule begins on a Monday but only repeats on Wednesdays.
        let late = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"WEEKLY","byDay":["WE"]}"#,
            &[],
        );
        assert!(select(&late, Scope::Following, "2026-05-06").rest().is_none());
    }

    #[test]
    fn moves_all_repetitions_with_their_exceptions() {
        let weekly = event(
            "2026-05-05T09:00:00Z",
            "2026-05-05T09:30:00Z",
            r#"{"freq":"WEEKLY","byDay":["TU","TH"],"until":"2026-06-04T09:00:00.000Z"}"#,
            &["20260507T090000", "20260514T000000Z", "20260519"],
        );
        for (scope, shift) in [
            (Scope::All, TimeDelta::days(1)),
            (Scope::All, TimeDelta::days(-3) + TimeDelta::hours(13)),
            (Scope::Following, TimeDelta::days(5)),
            (Scope::Following, TimeDelta::minutes(-90)),
        ] {
            let selected = select(&weekly, scope, "2026-05-12");
            let changed = selected.change(moved_by(shift)).unwrap();
            let kept = starts(&weekly)
                .into_iter()
                .filter(|start| scope == Scope::All || *start >= selected.start);
            let expected: Vec<_> = kept.map(|start| start + shift).collect();
            assert_eq!(starts(&changed), expected, "{scope:?} by {shift}");
            assert_eq!(changed.duration(), weekly.duration());
        }
    }

    #[test]
    fn keeps_exceptions_as_they_are_unless_repetitions_move() {
        let weekly = event(
            "2026-05-05T09:00:00Z",
            "2026-05-05T09:30:00Z",
            r#"{"freq":"WEEKLY"}"#,
            &["20260512T000000Z", "?"],
        );
        let selected = select(&weekly, Scope::All, "2026-05-19");
        let changed = selected
            .change(|content| {
                Ok(EventContent {
                    dtend: content.dtend + TimeDelta::hours(1),
                    ..content
                })
            })
            .unwrap();
        assert_eq!((changed.dtstart, changed.dtend), (weekly.dtstart, at("2026-05-05T10:30:00Z")));
        assert_eq!((changed.exdate, changed.rrule), (weekly.exdate.clone(), weekly.rrule.clone()));

        let whole_days = selected
            .change(|content| {
                Ok(EventContent {
                    dtstart: at("2026-05-19"),
                    dtend: at("2026-05-20"),
                    is_all_day: true,
                    ..content
                })
            })
            .unwrap();
        assert_eq!(whole_days.exdate.as_ref().unwrap(), &["20260512", "?"]);
        assert_eq!(starts(&whole_days)[..3], [at("2026-05-05"), at("2026-05-19"), at("2026-05-26")]);
    }

    #[test]
    fn refuses_moves_that_no_rule_describes() {
        let first_monday = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"MONTHLY","byDay":["1MO"]}"#,
            &[],
        );
        for scope in [Scope::All, Scope::Following] {
            let selected = select(&first_monday, scope, "2026-06-01");
            let refused = refused_field(selected.change(moved_by(TimeDelta::days(1))));
            assert_eq!(refused, ("scope".to_owned(), Reason::InvalidValue));
            assert!(selected.change(moved_by(TimeDelta::hours(1))).is_ok());
        }
        assert!(
            select(&first_monday, Scope::One, "2026-06-01")
                .change(moved_by(TimeDelta::days(1)))
                .is_ok()
        );
    }

    #[test]
    fn takes_another_rule_as_it_is() {
        let weekly = event(
            "2026-05-04T09:00:00Z",
            "2026-05-04T10:00:00Z",
            r#"{"freq":"WEEKLY","count":9}"#,
            &["20260518T090000"],
        );
        let daily: Recurrence = serde_json::from_str(r#"{"freq":"DAILY","count":9}"#).unwrap();
        let selected = select(&weekly, Scope::Following, "2026-05-11");
        let changed = selected
            .change(|content| {
                Ok(EventContent {
                    rrule: Some(daily.clone()),
                    ..content
                })
            })
            .unwrap();
        assert_eq!(changed.rrule, Some(daily));
        let once = selected.change(|content| Ok(EventContent { rrule: None, ..content })).unwrap();
        assert_eq!((once.dtstart, once.exdate), (at("2026-05-11T09:00:00Z"), None));
    }
}
