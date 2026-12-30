use std::{ops::RangeInclusive, str::FromStr};

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, SecondsFormat, SubsecRound, TimeDelta, TimeZone, Timelike, Utc};
use chrono_tz::{Asia::Seoul, Tz};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

const MILLISECOND_DIGITS: u16 = 3;
/// The years that the database understands. It fails on all others.
const YEARS: RangeInclusive<i32> = 0..=9999;
const LOCAL_FORMATS: [&str; 3] = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M"];
/// Leap seconds have this many nanoseconds and more.
const NANOSECONDS: u32 = 1_000_000_000;

/// A UTC instant with millisecond precision, written as `2026-01-01T00:00:00.000Z` in every response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, sqlx::Type)]
#[sqlx(transparent)]
pub struct Timestamp(DateTime<Utc>);

#[derive(Debug, thiserror::Error)]
#[error("invalid date")]
pub struct InvalidTimestamp;

impl Timestamp {
    pub fn now() -> Self {
        Self::from(Utc::now())
    }

    /// Drops the fraction of the second, which most columns cannot store.
    pub fn whole_second(self) -> Self {
        Self(self.0.trunc_subsecs(0))
    }

    /// Refuses years and leap seconds that the database does not understand. Everything that a request names has to be checked.
    pub fn checked(instant: DateTime<Utc>) -> Result<Self, InvalidTimestamp> {
        if YEARS.contains(&instant.year()) && instant.nanosecond() < NANOSECONDS {
            Ok(instant.into())
        } else {
            Err(InvalidTimestamp)
        }
    }

    pub fn from_millis(millis: i64) -> Option<Self> {
        Self::checked(DateTime::from_timestamp_millis(millis)?).ok()
    }

    pub fn millis(self) -> i64 {
        self.0.timestamp_millis()
    }

    pub fn utc(self) -> DateTime<Utc> {
        self.0
    }

    /// The same instant on the clocks of Korea.
    pub fn in_seoul(self) -> DateTime<Tz> {
        self.0.with_timezone(&Seoul)
    }

    /// What a clock shows somewhere at this moment.
    pub fn clock_in(self, zone: Tz) -> NaiveDateTime {
        self.0.with_timezone(&zone).naive_local()
    }
}

/// When a clock somewhere shows a time, and the first moment if it does so twice. An hour that the clock skips begins when it goes on.
pub fn moment_at(local: NaiveDateTime, zone: Tz) -> Option<DateTime<Utc>> {
    let find = |local: NaiveDateTime| zone.from_local_datetime(&local).earliest();
    let moment = find(local).or_else(|| find(local + TimeDelta::hours(1)))?;
    Some(moment.to_utc())
}

impl From<DateTime<Utc>> for Timestamp {
    fn from(value: DateTime<Utc>) -> Self {
        Self(value.trunc_subsecs(MILLISECOND_DIGITS))
    }
}

impl std::ops::Add<TimeDelta> for Timestamp {
    type Output = Self;

    fn add(self, delta: TimeDelta) -> Self {
        Self(self.0 + delta)
    }
}

impl std::ops::Sub<TimeDelta> for Timestamp {
    type Output = Self;

    fn sub(self, delta: TimeDelta) -> Self {
        Self(self.0 - delta)
    }
}

impl std::ops::Sub for Timestamp {
    type Output = TimeDelta;

    fn sub(self, other: Self) -> TimeDelta {
        self.0 - other.0
    }
}

/// Accepts RFC 3339 instants. Dates and times without an offset are read as UTC. Years and leap seconds that the database does not know
/// are refused.
impl FromStr for Timestamp {
    type Err = InvalidTimestamp;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Ok(instant) = DateTime::parse_from_rfc3339(text) {
            return Self::checked(instant.to_utc());
        }
        let local = LOCAL_FORMATS
            .iter()
            .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
            .or_else(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0));
        Self::checked(local.ok_or(InvalidTimestamp)?.and_utc())
    }
}

impl std::fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0.to_rfc3339_opts(SecondsFormat::Millis, true))
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Clients send either an ISO 8601 string or milliseconds since the epoch.
impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Input {
            Millis(i64),
            Text(String),
        }

        match Input::deserialize(deserializer)? {
            Input::Millis(millis) => Self::from_millis(millis).ok_or(InvalidTimestamp),
            Input::Text(text) => text.parse(),
        }
        .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_supported_notation() {
        for text in [
            r#""2026-01-02T03:04:05.000Z""#,
            r#""2026-01-02T12:04:05+09:00""#,
            r#""2026-01-02T03:04:05""#,
            "1767323045000",
        ] {
            let timestamp: Timestamp = serde_json::from_str(text).unwrap();
            assert_eq!(timestamp.to_string(), "2026-01-02T03:04:05.000Z", "{text}");
        }
        assert_eq!("2026-01-02".parse::<Timestamp>().unwrap().to_string(), "2026-01-02T00:00:00.000Z");
        assert!("yesterday".parse::<Timestamp>().is_err());
    }

    #[test]
    fn refuses_what_the_database_cannot_store() {
        for text in [
            r#""0000-01-01""#,
            r#""0000-01-01T00:00:00Z""#,
            r#""9999-12-31T23:59:59.999""#,
            "-62167219200000",
            "253402300799999",
        ] {
            assert!(serde_json::from_str::<Timestamp>(text).is_ok(), "{text}");
        }
        for text in [
            r#""-0001-12-31""#,
            r#""+10000-01-01""#,
            r#""+262142-12-31T00:00""#,
            r#""9999-12-31T23:59:59-00:01""#,
            r#""0000-01-01T00:00:00+00:01""#,
            "-62167219200001",
            "253402300800000",
            "9223372036854775807",
            r#""2026-12-31T23:59:60Z""#,
            r#""2026-12-31 23:59:60.999""#,
        ] {
            assert!(serde_json::from_str::<Timestamp>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn follows_clocks_that_are_put_forward_and_back() {
        let berlin = chrono_tz::Europe::Berlin;
        let moment = |local: &str| moment_at(local.parse().unwrap(), berlin).map(Timestamp::from);
        for (local, expected, shown) in [
            ("2026-07-01T12:00:00", "2026-07-01T10:00:00.000Z", "2026-07-01T12:00:00"),
            // The clocks go from two to three.
            ("2026-03-29T02:30:00", "2026-03-29T01:30:00.000Z", "2026-03-29T03:30:00"),
            // They show this twice.
            ("2026-10-25T02:30:00", "2026-10-25T00:30:00.000Z", "2026-10-25T02:30:00"),
        ] {
            let moment = moment(local).unwrap();
            assert_eq!(moment.to_string(), expected, "{local}");
            assert_eq!(moment.clock_in(berlin), shown.parse().unwrap(), "{local}");
        }
    }

    #[test]
    fn always_writes_three_fraction_digits() {
        let timestamp = Timestamp::from(DateTime::from_timestamp_nanos(1_767_323_045_120_999_999));
        assert_eq!(serde_json::to_string(&timestamp).unwrap(), r#""2026-01-02T03:04:05.120Z""#);
    }
}
