//! Dates in formulas. What a day or an hour is depends on where the user is.

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

use crate::{
    memo::source::{DateValue, Moment},
    time::Timestamp,
};

const DAYS: [&str; 7] = ["월", "화", "수", "목", "금", "토", "일"];

/// Where the user is, and when.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub zone: Tz,
    pub now: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Months(i64),
    Days(i64),
    Minutes(i64),
}

impl Unit {
    pub fn read(name: &str) -> Option<Self> {
        Some(match name.strip_suffix('s').unwrap_or(name) {
            "year" => Self::Months(12),
            "quarter" => Self::Months(3),
            "month" => Self::Months(1),
            "week" => Self::Days(7),
            "day" => Self::Days(1),
            "hour" => Self::Minutes(60),
            "minute" => Self::Minutes(1),
            _ => return None,
        })
    }
}

impl Clock {
    /// What a clock on the wall shows.
    pub fn local(self, moment: Moment) -> NaiveDateTime {
        match moment {
            Moment::Day(day) => day.and_time(NaiveTime::MIN),
            Moment::Time(time) => time.utc().with_timezone(&self.zone).naive_local(),
        }
    }

    fn moment(self, local: NaiveDateTime) -> Option<Moment> {
        let find = |local: NaiveDateTime| self.zone.from_local_datetime(&local).earliest();
        // An hour is missing where the clocks are put forward.
        let time = find(local).or_else(|| find(local + TimeDelta::hours(1)))?;
        Timestamp::checked(time.to_utc()).ok().map(Moment::Time)
    }

    pub fn instant(self, moment: Moment) -> i64 {
        match moment {
            Moment::Time(time) => time.millis(),
            Moment::Day(day) => {
                let start = self.moment(day.and_time(NaiveTime::MIN));
                if let Some(Moment::Time(time)) = start { time.millis() } else { 0 }
            }
        }
    }

    pub fn now(self) -> Moment {
        let now = self.now.with_nanosecond(0).and_then(|now| now.with_second(0)).unwrap_or(self.now);
        Moment::Time(now.into())
    }

    pub fn today(self) -> Moment {
        Moment::Day(self.now.with_timezone(&self.zone).date_naive())
    }

    pub fn add(self, moment: Moment, count: i64, unit: Unit) -> Option<Moment> {
        let shift_days = |day: NaiveDate, count: i64| {
            let days = Days::new(count.unsigned_abs());
            if count < 0 {
                day.checked_sub_days(days)
            } else {
                day.checked_add_days(days)
            }
        };
        let shift_months = |day: NaiveDate, count: i64| {
            let months = Months::new(u32::try_from(count.unsigned_abs()).ok()?);
            if count < 0 {
                day.checked_sub_months(months)
            } else {
                day.checked_add_months(months)
            }
        };
        let local = self.local(moment);
        let day = match unit {
            Unit::Months(size) => shift_months(local.date(), count.checked_mul(size)?)?,
            Unit::Days(size) => shift_days(local.date(), count.checked_mul(size)?)?,
            Unit::Minutes(size) => {
                let time = DateTime::from_timestamp_millis(self.instant(moment))?;
                let time = time.checked_add_signed(TimeDelta::try_minutes(count.checked_mul(size)?)?)?;
                return Timestamp::checked(time).ok().map(Moment::Time);
            }
        };
        if matches!(moment, Moment::Day(_)) {
            Timestamp::checked(day.and_time(NaiveTime::MIN).and_utc()).ok()?;
            Some(Moment::Day(day))
        } else {
            self.moment(day.and_time(local.time()))
        }
    }

    /// How many whole units lie between two moments. It is negative if the first one comes first.
    pub fn between(self, one: Moment, other: Moment, unit: Unit) -> i64 {
        let (late, early) = (self.local(one), self.local(other));
        match unit {
            Unit::Months(size) => {
                let count = i64::from(late.year() - early.year()) * 12 + i64::from(late.month()) - i64::from(early.month());
                let rest = |local: NaiveDateTime| (local.day(), local.time());
                let count = if count > 0 && rest(late) < rest(early) {
                    count - 1
                } else if count < 0 && rest(late) > rest(early) {
                    count + 1
                } else {
                    count
                };
                count / size
            }
            Unit::Days(size) => (late - early).num_days() / size,
            Unit::Minutes(size) => (self.instant(one) - self.instant(other)) / 60_000 / size,
        }
    }

    pub fn write(self, date: &DateValue) -> String {
        let write = |moment: Moment| {
            let local = self.local(moment);
            match moment {
                Moment::Day(_) => local.format("%Y-%m-%d").to_string(),
                Moment::Time(_) => local.format("%Y-%m-%d %H:%M").to_string(),
            }
        };
        let from = write(date.from);
        date.to.map_or_else(|| from.clone(), |to| format!("{from} ~ {}", write(to)))
    }

    /// Writes a moment as a pattern like `YYYY-MM-DD HH:mm` says.
    pub fn format(self, moment: Moment, pattern: &str) -> String {
        const PARTS: [&str; 23] = [
            "YYYY", "MMMM", "dddd", "MMM", "ddd", "YY", "MM", "DD", "HH", "hh", "mm", "ss", "WW", "Y", "Q", "M", "D", "H", "h", "m", "s",
            "W", "A",
        ];
        let local = self.local(moment);
        let weekday = DAYS[local.weekday().num_days_from_monday() as usize];
        let mut written = String::new();
        let mut rest = pattern;
        while let Some(sign) = rest.chars().next() {
            // Letters in brackets stand for themselves.
            if let Some((literal, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
                written.push_str(literal);
                rest = after;
                continue;
            }
            let Some(part) = PARTS.iter().find(|part| rest.starts_with(**part)) else {
                written.push(sign);
                rest = &rest[sign.len_utf8()..];
                continue;
            };
            rest = &rest[part.len()..];
            let two = |number: u32| format!("{number:02}");
            let text = match *part {
                "YYYY" | "Y" => local.year().to_string(),
                "YY" => format!("{:02}", local.year() % 100),
                "Q" => local.quarter().to_string(),
                "MMMM" | "MMM" => format!("{}월", local.month()),
                "MM" => two(local.month()),
                "M" => local.month().to_string(),
                "DD" => two(local.day()),
                "D" => local.day().to_string(),
                "dddd" => format!("{weekday}요일"),
                "ddd" => weekday.to_owned(),
                "WW" => two(local.iso_week().week()),
                "W" => local.iso_week().week().to_string(),
                "HH" => two(local.hour()),
                "H" => local.hour().to_string(),
                "hh" => two(local.hour12().1),
                "h" => local.hour12().1.to_string(),
                "mm" => two(local.minute()),
                "m" => local.minute().to_string(),
                "ss" => two(local.second()),
                "s" => local.second().to_string(),
                _ => if local.hour12().0 { "오후" } else { "오전" }.to_owned(),
            };
            written.push_str(&text);
        }
        written
    }

    pub fn from_millis(millis: f64) -> Option<Moment> {
        #[expect(clippy::cast_possible_truncation, reason = "the years of a timestamp are checked")]
        Timestamp::from_millis(millis as i64).map(Moment::Time)
    }

    /// Reads a day or a moment in ISO 8601. Without a zone, it is the time where the user is.
    pub fn parse(self, text: &str) -> Option<Moment> {
        let text = text.trim();
        if let Ok(moment) = Moment::try_from(text.to_owned()) {
            let has_zone = DateTime::parse_from_rfc3339(text).is_ok();
            if matches!(moment, Moment::Day(_)) || has_zone {
                return Some(moment);
            }
        }
        let formats = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M"];
        let local = formats.iter().find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())?;
        self.moment(local)
    }
}
