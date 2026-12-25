use std::{fmt, ops::RangeInclusive, str::FromStr};

use chrono::{Datelike, NaiveTime, TimeDelta};
use chrono_tz::Asia::Seoul;
use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use sqlx::{MySql, QueryBuilder};

use super::{Lang, Vendor};
use crate::{
    extract::{comma_separated, optional},
    like,
    time::Timestamp,
};

const DEFAULT_LIMIT: u8 = 20;
const MAX_LIMIT: u8 = 50;
const MAX_FILTER_SOURCES: usize = 200;
const MAX_KEYWORD_LENGTH: usize = 100;
/// Asks for the articles of all sources that belong to no company.
const NO_VENDOR: &str = "none";
/// The years that MySQL can compare a date with.
pub const STORABLE_YEARS: RangeInclusive<i32> = 1000..=9999;

/// Which articles to list, and which page of them.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ArticleFilter {
    #[serde(default, deserialize_with = "vendor")]
    pub vendor: Option<Vendor>,
    #[serde(default, deserialize_with = "optional")]
    #[garde(custom(required_without(self.vendor)))]
    lang: Option<Lang>,
    #[serde(default, deserialize_with = "comma_separated")]
    #[garde(length(max = MAX_FILTER_SOURCES))]
    source_ids: Vec<i64>,
    #[serde(default, deserialize_with = "optional")]
    period: Option<Period>,
    #[garde(inner(length(chars, max = MAX_KEYWORD_LENGTH)))]
    q: Option<String>,
    #[serde(flatten)]
    #[garde(dive)]
    pub paging: Paging,
}

/// Which page of a list of articles to read.
#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct Paging {
    #[serde(default, deserialize_with = "optional")]
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u8>,
    #[serde(default, deserialize_with = "optional")]
    cursor: Option<Cursor>,
}

#[derive(Clone, Copy, Debug, strum::EnumString)]
enum Period {
    #[strum(serialize = "today")]
    Today,
    #[strum(serialize = "3d")]
    ThreeDays,
    #[strum(serialize = "7d")]
    SevenDays,
}

/// The last article of a page. The next page starts right after it, even when new articles have arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub sort_at: Timestamp,
    pub id: i64,
}

#[derive(Debug, thiserror::Error)]
#[error("invalid cursor")]
pub struct InvalidCursor;

fn vendor<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vendor>, D::Error> {
    let name: Option<String> = optional(deserializer)?;
    let name = name.filter(|name| name != NO_VENDOR);
    name.map(|name| name.parse()).transpose().map_err(D::Error::custom)
}

/// Only the articles of a company are listed in all languages at once.
fn required_without(vendor: Option<Vendor>) -> impl FnOnce(&Option<Lang>, &()) -> garde::Result {
    move |lang, ()| {
        if vendor.is_none() && lang.is_none() {
            return Err(garde::Error::new("required without a vendor"));
        }
        Ok(())
    }
}

impl ArticleFilter {
    pub fn keyword(&self) -> Option<&str> {
        self.q.as_deref().map(str::trim).filter(|keyword| !keyword.is_empty())
    }

    /// Adds the conditions and the order. The sources of a company have to be looked up beforehand, because joining
    /// them by the company would sort all of its articles.
    pub fn push_to(&self, query: &mut QueryBuilder<MySql>, company_sources: Option<&[i64]>, now: Timestamp) {
        if let Some(sources) = company_sources {
            query.push(" WHERE a.source_id IN ");
            push_ids(query, sources);
        } else {
            query.push(" WHERE s.vendor IS NULL");
        }
        if let Some(lang) = self.lang {
            query.push(" AND a.lang = ").push_bind(lang);
        }
        if !self.source_ids.is_empty() {
            query.push(" AND a.source_id IN ");
            push_ids(query, &self.source_ids);
        }
        if let Some(period) = self.period {
            let (start, end) = period.bounds(now);
            query.push(" AND a.sort_at >= ").push_bind(start);
            if let Some(end) = end {
                query.push(" AND a.sort_at < ").push_bind(end);
            }
        }
        if let Some(keyword) = self.keyword() {
            let pattern = like::containing(keyword);
            query
                .push(" AND (a.title_original LIKE ")
                .push_bind(pattern.clone())
                .push(" OR a.title_translated_ko LIKE ")
                .push_bind(pattern)
                .push(")");
        }
        self.paging.push_to(query);
    }
}

impl Paging {
    pub fn limit(&self) -> u8 {
        self.limit.unwrap_or(DEFAULT_LIMIT)
    }

    /// Adds the condition of the cursor and the order. One more article than asked for tells if there is another page.
    pub fn push_to(&self, query: &mut QueryBuilder<MySql>) {
        if let Some(Cursor { sort_at, id }) = self.cursor {
            query
                .push(" AND a.sort_at <= ")
                .push_bind(sort_at)
                .push(" AND (a.sort_at < ")
                .push_bind(sort_at)
                .push(" OR a.id < ")
                .push_bind(id)
                .push(")");
        }
        query
            .push(" ORDER BY a.sort_at DESC, a.id DESC LIMIT ")
            .push_bind(u32::from(self.limit()) + 1);
    }
}

pub fn push_ids(query: &mut QueryBuilder<MySql>, ids: &[i64]) {
    query.push("(");
    let mut list = query.separated(", ");
    for id in ids {
        list.push_bind(*id);
    }
    query.push(")");
}

impl Period {
    /// The instant a period starts at, and the one it has ended at. Days are those of Korea.
    fn bounds(self, now: Timestamp) -> (Timestamp, Option<Timestamp>) {
        match self {
            Self::Today => {
                let time = now.utc().with_timezone(&Seoul).time();
                let midnight = now - (time - NaiveTime::MIN);
                (midnight, Some(midnight + TimeDelta::days(1)))
            }
            Self::ThreeDays => (now - TimeDelta::days(3), None),
            Self::SevenDays => (now - TimeDelta::days(7), None),
        }
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}_{}", self.sort_at.millis(), self.id)
    }
}

impl FromStr for Cursor {
    type Err = InvalidCursor;

    fn from_str(text: &str) -> Result<Self, InvalidCursor> {
        let (millis, id) = text.split_once('_').ok_or(InvalidCursor)?;
        let millis = millis.parse().map_err(|_| InvalidCursor)?;
        let sort_at = Timestamp::from_millis(millis)
            .filter(|sort_at| STORABLE_YEARS.contains(&sort_at.utc().year()))
            .ok_or(InvalidCursor)?;
        let id = id.parse().map_err(|_| InvalidCursor)?;
        Ok(Self { sort_at, id })
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_days_at_midnight_in_korea() {
        for (now, start, end) in [
            ("2026-07-01T14:59:59Z", "2026-06-30T15:00:00Z", "2026-07-01T15:00:00Z"),
            ("2026-07-01T15:00:00Z", "2026-07-01T15:00:00Z", "2026-07-02T15:00:00Z"),
        ] {
            let bounds = Period::Today.bounds(now.parse().unwrap());
            assert_eq!(bounds, (start.parse().unwrap(), Some(end.parse().unwrap())), "{now}");
        }
    }

    #[test]
    fn counts_other_periods_back_from_now() {
        let now = "2026-07-08T01:02:03.004Z".parse().unwrap();
        assert_eq!(Period::ThreeDays.bounds(now), ("2026-07-05T01:02:03.004Z".parse().unwrap(), None));
        assert_eq!(Period::SevenDays.bounds(now), ("2026-07-01T01:02:03.004Z".parse().unwrap(), None));
    }

    #[test]
    fn reads_the_cursors_it_writes() {
        for (sort_at, id, text) in [
            ("2026-12-24T03:00:00.000Z", 1234, "1798081200000_1234"),
            ("2026-11-03T00:00:00.500Z", i64::MAX, "1793664000500_9223372036854775807"),
            ("1969-12-31T23:59:59.999Z", 1, "-1_1"),
            ("9999-12-31T23:59:59.999Z", 1, "253402300799999_1"),
        ] {
            let sort_at = sort_at.parse().unwrap();
            let cursor = Cursor { sort_at, id };
            assert_eq!(cursor.to_string(), text);
            assert_eq!(text.parse::<Cursor>().unwrap(), cursor);
        }
    }

    #[test]
    fn rejects_other_cursors() {
        for text in [
            "",
            "_",
            "1",
            "1_",
            "_1",
            "1_a",
            "a_1",
            "1_2_3",
            "1|2",
            "1.5_1",
            " 1_1",
            "1_9223372036854775808",
            "9223372036854775807_1",
            "253402300800000_1",
            "-99999999999999_1",
        ] {
            assert!(text.parse::<Cursor>().is_err(), "{text}");
        }
    }
}
