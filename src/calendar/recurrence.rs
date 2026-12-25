use chrono::{Datelike, TimeDelta};
use garde::Validate;
use rrule::{RRule, RRuleSet, Tz, Unvalidated};
use serde::{Deserialize, Serialize};

use super::closest_storable;
use crate::{extract::Reason, time::Timestamp};

/// In the order of a week as rules see it.
const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
const DAYS_PER_WEEK: i64 = 7;
/// Leap years follow the same pattern again after 400 years.
const LEAP_YEAR_CYCLE: TimeDelta = TimeDelta::days(400 * 365 + 97);
/// How many repetitions show whether months and years of different lengths matter to a rule, however long its interval is.
const COMPARED_REPETITIONS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr, strum::EnumString)]
#[serde(rename_all = "UPPERCASE")]
#[strum(serialize_all = "UPPERCASE")]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// How an event repeats, following the rules of iCalendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Recurrence {
    pub freq: Frequency,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(range(min = 1)))]
    pub interval: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(range(min = 1)))]
    pub count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(inner(custom(names_weekday))))]
    pub by_day: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(inner(range(min = 1, max = 12))))]
    pub by_month: Option<Vec<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(inner(range(min = 1, max = 31))))]
    pub by_month_day: Option<Vec<i8>>,
}

/// Whether a text names a weekday, optionally with its position in the month, such as `MO` or `-1FR`.
pub fn is_weekday(text: &str) -> bool {
    let Some((position, weekday)) = text.len().checked_sub(2).and_then(|split| text.split_at_checked(split)) else {
        return false;
    };
    let position = position.strip_prefix(['+', '-']).unwrap_or(position);
    WEEKDAYS.contains(&weekday) && (position.is_empty() && text.len() == 2 || matches!(position, "1" | "2" | "3" | "4" | "5"))
}

/// The place of a weekday in the week. Those with a position in the month have none.
fn position_of(weekday: &str) -> Option<i64> {
    (0..).zip(WEEKDAYS).find(|(_, name)| *name == weekday).map(|(position, _)| position)
}

fn weekday_at(position: i64) -> String {
    let position = usize::try_from(position.rem_euclid(DAYS_PER_WEEK)).expect("the remainder is small");
    WEEKDAYS[position].to_owned()
}

fn names_weekday(text: &str, _: &()) -> garde::Result {
    if is_weekday(text) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Recurrence {
    /// Writes the rule as the value of an `RRULE` property.
    pub fn to_ics(&self, is_all_day: bool) -> String {
        let join = |numbers: Vec<String>| numbers.join(",");
        let mut parts = vec![format!("FREQ={}", <&str>::from(self.freq))];
        if let Some(interval) = self.interval.filter(|interval| *interval > 1) {
            parts.push(format!("INTERVAL={interval}"));
        }
        if let Some(count) = self.count.filter(|count| *count > 0) {
            parts.push(format!("COUNT={count}"));
        }
        if let Some(until) = self.until {
            let format = if is_all_day { "%Y%m%d" } else { "%Y%m%dT%H%M%SZ" };
            parts.push(format!("UNTIL={}", until.utc().format(format)));
        }
        let days: Vec<_> = self.by_day.iter().flatten().filter(|day| is_weekday(day)).cloned().collect();
        if !days.is_empty() {
            parts.push(format!("BYDAY={}", join(days)));
        }
        if let Some(months) = self.by_month.as_ref().filter(|months| !months.is_empty()) {
            parts.push(format!("BYMONTH={}", join(months.iter().map(u8::to_string).collect())));
        }
        if let Some(days) = self.by_month_day.as_ref().filter(|days| !days.is_empty()) {
            parts.push(format!("BYMONTHDAY={}", join(days.iter().map(i8::to_string).collect())));
        }
        parts.join(";")
    }

    /// Finds when the repetitions of an event begin, in order. Rules that contradict themselves do not repeat at all.
    pub fn starts(&self, first: Timestamp) -> impl Iterator<Item = Timestamp> + use<> {
        let start = first.utc().with_timezone(&Tz::UTC);
        let rule = self
            .to_ics(false)
            .parse::<RRule<Unvalidated>>()
            .and_then(|rule| rule.validate(start))
            .inspect_err(|error| tracing::debug!(%error, "a recurrence rule cannot be expanded"));
        let only = rule.is_err().then_some(first);
        rule.into_iter()
            .flat_map(move |rule| IntoIterator::into_iter(&RRuleSet::new(start).rrule(rule).limit()))
            .map(|date| date.to_utc().into())
            .chain(only)
    }

    /// Whether another rule makes an event that begins later or earlier repeat like this one, with every repetition moved by the same time.
    fn repeats_alike(&self, other: &Self, first: Timestamp, shift: TimeDelta) -> bool {
        let last = first + LEAP_YEAR_CYCLE;
        let expected = self.starts(first).take_while(|start| *start <= last).map(|start| start + shift);
        let found = other.starts(first + shift).take_while(|start| *start <= last + shift);
        found.take(COMPARED_REPETITIONS).eq(expected.take(COMPARED_REPETITIONS))
    }

    /// Makes an event that begins at another time repeat as often as before, with every repetition moved by the same time.
    /// Returns nothing when no rule does that, as with the first Monday of a month that moves to the day before.
    pub fn moved(&self, first: Timestamp, shift: TimeDelta) -> Option<Self> {
        let moved = Self {
            until: self.until.map(|until| closest_storable(until + shift)),
            ..self.clone()
        };
        let days = ((first + shift).utc().date_naive() - first.utc().date_naive()).num_days();
        if days == 0 {
            return Some(moved);
        }
        if self.by_month.iter().flatten().next().is_some() || self.by_month_day.iter().flatten().next().is_some() {
            return None;
        }
        // Counts from the Monday of the week in which the event begins, so that later weeks have higher numbers.
        let destinations: Option<Vec<i64>> = self.by_day.iter().flatten().map(|day| Some(position_of(day)? + days)).collect();
        let destinations = destinations?;
        // Without a weekday these repeat on the day of the month on which they begin, but months are not equally long.
        if destinations.is_empty() && matches!(self.freq, Frequency::Monthly | Frequency::Yearly) {
            return self.repeats_alike(&moved, first, shift).then_some(moved);
        }
        let has_gaps = self.interval.is_some_and(|interval| interval > 1);
        if has_gaps && !destinations.is_empty() && self.freq != Frequency::Daily {
            let week_of = |day: i64| day.div_euclid(DAYS_PER_WEEK);
            let week = week_of(i64::from(first.utc().weekday().num_days_from_monday()) + days);
            if self.freq != Frequency::Weekly || destinations.iter().any(|day| week_of(*day) != week) {
                return None;
            }
        }
        Some(Self {
            by_day: self.by_day.is_some().then(|| destinations.into_iter().map(weekday_at).collect()),
            ..moved
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn rule(json: &str) -> Recurrence {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn recognizes_weekdays() {
        for day in ["MO", "1MO", "-1FR", "+5SU"] {
            assert!(is_weekday(day), "{day}");
        }
        for day in ["", "M", "XX", "0MO", "6MO", "--1MO", "-MO", "1", "월요"] {
            assert!(!is_weekday(day), "{day}");
        }
    }

    #[test]
    fn points_to_the_wrong_part_of_a_rule() {
        for (json, paths) in [
            (r#"{"freq":"DAILY","interval":1,"count":1}"#, &[][..]),
            (r#"{"freq":"DAILY","interval":0,"count":0}"#, &["count", "interval"]),
            (r#"{"freq":"WEEKLY","byDay":["MO","XX"]}"#, &["by_day[1]"]),
            (r#"{"freq":"YEARLY","byMonth":[1,12],"byMonthDay":[1,31]}"#, &[]),
            (
                r#"{"freq":"YEARLY","byMonth":[0,13],"byMonthDay":[0,32,-1]}"#,
                &[
                    "by_month[0]",
                    "by_month[1]",
                    "by_month_day[0]",
                    "by_month_day[1]",
                    "by_month_day[2]",
                ],
            ),
        ] {
            let report = rule(json).validate().err();
            let mut found: Vec<_> = report
                .iter()
                .flat_map(garde::Report::iter)
                .map(|(path, _)| path.to_string())
                .collect();
            found.sort_unstable();
            assert_eq!(found, paths, "{json}");
        }
    }

    #[test]
    fn writes_rules() {
        let rule = rule(
            r#"{"freq":"WEEKLY","interval":2,"count":5,"until":"2026-03-01T00:00:00.000Z","byDay":["MO","-1FR"],"byMonth":[1],"byMonthDay":[2,3]}"#,
        );
        assert_eq!(
            rule.to_ics(false),
            "FREQ=WEEKLY;INTERVAL=2;COUNT=5;UNTIL=20260301T000000Z;BYDAY=MO,-1FR;BYMONTH=1;BYMONTHDAY=2,3"
        );
        assert!(rule.to_ics(true).contains("UNTIL=20260301;"));
    }

    #[test]
    fn repeats_without_an_end() {
        let weekly = rule(r#"{"freq":"WEEKLY","byDay":["MO","WE"]}"#);
        let mut starts = weekly.starts(at("2026-01-05T09:00:00Z"));
        assert_eq!(starts.next(), Some(at("2026-01-05T09:00:00Z")));
        assert_eq!(starts.next(), Some(at("2026-01-07T09:00:00Z")));
        assert_eq!(starts.nth(20_000).unwrap().utc().format("%a %H:%M").to_string(), "Mon 09:00");
    }

    #[test]
    fn stops_at_the_end_of_the_rule() {
        let first = at("2026-01-01T00:00:00Z");
        for (json, count) in [
            (r#"{"freq":"DAILY","count":3}"#, 3),
            (r#"{"freq":"DAILY","until":"2026-01-02T00:00:00.000Z"}"#, 2),
        ] {
            assert_eq!(rule(json).starts(first).count(), count, "{json}");
        }
    }

    #[test]
    fn takes_place_once_when_the_rule_contradicts_itself() {
        let ended = rule(r#"{"freq":"DAILY","until":"2025-01-01T00:00:00.000Z"}"#);
        let first = at("2026-01-01T00:00:00Z");
        assert_eq!(ended.starts(first).collect::<Vec<_>>(), [first]);
    }

    /// Moves the rule and compares what it repeats with the old repetitions, each moved by the same time.
    fn moves_every_repetition(json: &str, first: &str, shift: TimeDelta) -> bool {
        const COMPARED: usize = 60;
        let (rule, first) = (rule(json), at(first));
        let Some(moved) = rule.moved(first, shift) else {
            return false;
        };
        let expected: Vec<_> = rule.starts(first).map(|start| start + shift).take(COMPARED).collect();
        let found: Vec<_> = moved.starts(first + shift).take(COMPARED).collect();
        assert_eq!(found, expected, "{json} from {first} by {shift}");
        true
    }

    #[test]
    fn moves_every_repetition_alike() {
        const MONDAY: &str = "2026-01-05T09:00:00Z";
        for json in [
            r#"{"freq":"DAILY","interval":3,"count":40}"#,
            r#"{"freq":"DAILY","interval":2,"byDay":["MO","SU"]}"#,
            r#"{"freq":"WEEKLY","until":"2026-04-06T09:00:00.000Z"}"#,
            r#"{"freq":"WEEKLY","interval":2,"byDay":["MO"]}"#,
            r#"{"freq":"WEEKLY","byDay":["MO","TU","SU"],"byMonth":[]}"#,
            r#"{"freq":"MONTHLY","byDay":["MO","WE"]}"#,
        ] {
            for days in -15..=15 {
                assert!(
                    moves_every_repetition(json, MONDAY, TimeDelta::days(days) + TimeDelta::hours(5)),
                    "{json} {days}"
                );
            }
        }
    }

    /// Finds by how many days, up to half a month in both directions, a rule can move.
    fn possible_moves(json: &str, first: &str) -> Vec<i64> {
        (-15..=15)
            .filter(|days| moves_every_repetition(json, first, TimeDelta::days(*days)))
            .collect()
    }

    #[test]
    fn only_moves_to_days_that_all_months_have() {
        const MONTHLY: &str = r#"{"freq":"MONTHLY"}"#;
        const YEARLY: &str = r#"{"freq":"YEARLY"}"#;
        let within = |range: std::ops::RangeInclusive<i64>| range.collect::<Vec<_>>();
        for (json, first, days) in [
            (MONTHLY, "2027-01-05T09:00:00Z", within(-4..=15)),
            (MONTHLY, "2027-03-28T09:00:00Z", within(-15..=0)),
            (MONTHLY, "2027-01-30T09:00:00Z", vec![0]),
            (MONTHLY, "2027-01-31T09:00:00Z", vec![0]),
            (
                r#"{"freq":"MONTHLY","byDay":[],"byMonth":[],"byMonthDay":[]}"#,
                "2027-01-01T09:00:00Z",
                within(0..=15),
            ),
            // July and August both have 31 days. January and March have as well, but February is between them.
            (r#"{"freq":"MONTHLY","count":2}"#, "2027-07-31T09:00:00Z", within(-15..=15)),
            (r#"{"freq":"MONTHLY","count":2}"#, "2027-01-31T09:00:00Z", within(-2..=0)),
            (
                r#"{"freq":"MONTHLY","until":"2027-03-15T09:00:00.000Z"}"#,
                "2027-01-31T09:00:00Z",
                within(-2..=0),
            ),
            (YEARLY, "2027-12-31T09:00:00Z", within(-15..=15)),
            (YEARLY, "2027-03-01T09:00:00Z", within(0..=15)),
            (YEARLY, "2027-02-28T09:00:00Z", within(-15..=0)),
            (YEARLY, "2028-02-29T09:00:00Z", vec![0]),
            // Odd years are never leap years, but every hundredth year may be one.
            (r#"{"freq":"YEARLY","interval":2}"#, "2027-03-01T09:00:00Z", within(-15..=15)),
            (r#"{"freq":"YEARLY","interval":100}"#, "2100-03-01T09:00:00Z", within(0..=15)),
        ] {
            assert_eq!(possible_moves(json, first), days, "{json} from {first}");
        }
    }

    #[test]
    fn ends_no_later_than_the_last_time_that_can_be_stored() {
        for json in [
            r#"{"freq":"DAILY","until":"9999-12-31T00:00:00.000Z"}"#,
            r#"{"freq":"MONTHLY","until":"9999-12-31T23:59:59.000Z"}"#,
        ] {
            assert!(moves_every_repetition(json, "2026-01-05T09:00:00Z", TimeDelta::days(1)), "{json}");
            let moved = rule(json).moved(at("2026-01-05T09:00:00Z"), TimeDelta::days(1)).unwrap();
            assert_eq!(moved.until, Some(at("9999-12-31T23:59:59Z")), "{json}");
        }
        let ended = rule(r#"{"freq":"DAILY","until":"2025-01-01T00:00:00.000Z"}"#);
        let moved = ended
            .moved(at("2026-01-01T00:00:00Z"), at("0000-03-01") - at("2026-01-01"))
            .unwrap();
        assert_eq!(moved.until, Some(at("0000-01-01")));
    }

    #[test]
    fn only_moves_within_the_day_when_the_rule_names_days() {
        for (json, first) in [
            (r#"{"freq":"MONTHLY","byDay":["1MO"]}"#, "2026-01-05T09:00:00Z"),
            (r#"{"freq":"WEEKLY","byDay":["MO"],"byMonth":[1]}"#, "2026-01-05T09:00:00Z"),
            (r#"{"freq":"MONTHLY","byMonthDay":[5]}"#, "2026-01-05T09:00:00Z"),
            (r#"{"freq":"MONTHLY","interval":2,"byDay":["MO"]}"#, "2026-01-05T09:00:00Z"),
            (r#"{"freq":"WEEKLY","interval":2,"byDay":["MO","SU"]}"#, "2026-01-05T09:00:00Z"),
        ] {
            assert!(moves_every_repetition(json, first, TimeDelta::hours(14)), "{json}");
            assert!(!moves_every_repetition(json, first, TimeDelta::hours(15)), "{json}");
        }
        // Moving by whole weeks keeps the days of both weeks together.
        let alternating = r#"{"freq":"WEEKLY","interval":2,"byDay":["MO","SU"]}"#;
        assert!(moves_every_repetition(alternating, "2026-01-05T09:00:00Z", TimeDelta::days(-7)));
    }
}
