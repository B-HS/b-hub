use garde::Validate;
use rrule::{RRule, RRuleSet, Tz, Unvalidated};
use serde::{Deserialize, Serialize};

use crate::{extract::Reason, time::Timestamp};

const MAX_OCCURRENCES: u16 = 10_000;
const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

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

    /// Finds when the repetitions of an event begin between two instants, both included.
    /// Rules that contradict themselves do not repeat at all.
    pub fn occurrences(&self, first: Timestamp, from: Timestamp, to: Timestamp) -> Vec<Timestamp> {
        let first = first.utc().with_timezone(&Tz::UTC);
        let rule = self
            .to_ics(false)
            .parse::<RRule<Unvalidated>>()
            .and_then(|rule| rule.validate(first));
        match rule {
            Ok(rule) => RRuleSet::new(first)
                .rrule(rule)
                .after(from.utc().with_timezone(&Tz::UTC))
                .before(to.utc().with_timezone(&Tz::UTC))
                .all(MAX_OCCURRENCES)
                .dates
                .into_iter()
                .map(|date| date.to_utc().into())
                .collect(),
            Err(error) => {
                tracing::debug!(%error, "a recurrence rule cannot be expanded");
                [Timestamp::from(first.to_utc())]
                    .into_iter()
                    .filter(|date| (from..=to).contains(date))
                    .collect()
            }
        }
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
    fn expands_only_the_requested_range() {
        let weekly = rule(r#"{"freq":"WEEKLY","byDay":["MO","WE"]}"#);
        let dates = weekly.occurrences(at("2026-01-05T09:00:00Z"), at("2026-02-01T00:00:00Z"), at("2026-02-09T09:00:00Z"));
        assert_eq!(
            dates,
            [at("2026-02-02T09:00:00Z"), at("2026-02-04T09:00:00Z"), at("2026-02-09T09:00:00Z")]
        );
    }

    #[test]
    fn stops_at_the_end_of_the_rule() {
        let daily = rule(r#"{"freq":"DAILY","count":3}"#);
        let dates = daily.occurrences(at("2026-01-01T00:00:00Z"), at("2025-01-01T00:00:00Z"), at("2027-01-01T00:00:00Z"));
        assert_eq!(dates.len(), 3);
        let ended = rule(r#"{"freq":"DAILY","until":"2026-01-02T00:00:00.000Z"}"#);
        assert_eq!(
            ended
                .occurrences(at("2026-01-01T00:00:00Z"), at("2026-01-01T00:00:00Z"), at("2027-01-01T00:00:00Z"))
                .len(),
            2
        );
    }
}
