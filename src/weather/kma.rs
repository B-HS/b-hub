//! A client for the forecast API of the Korea Meteorological Administration.

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, FixedOffset, TimeDelta, Timelike, Utc};
use garde::Validate;
use moka::{Expiry, future::Cache};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::grid::Grid;
use crate::{
    error::{AppError, Result},
    outbound::Outbound,
    time::Timestamp,
};

const BASE_URL: &str = "http://apis.data.go.kr/1360000/VilageFcstInfoService_2.0";
const KST_OFFSET_SECONDS: i32 = 9 * 60 * 60;
const SUCCESS_CODE: &str = "00";
const NO_DATA_CODE: &str = "03";
const MAX_ATTEMPTS: u32 = 3;
const RETRY_DELAY: Duration = Duration::from_secs(1);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const NO_DATA_LIFETIME: Duration = Duration::from_secs(30);
const MIN_LIFETIME: Duration = Duration::from_secs(30);
const MAX_CACHED_ANSWERS: u64 = 2000;

/// The kinds of announcements, each published on its own schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ForecastKind {
    Current,
    UltraShort,
    ShortTerm,
}

/// The announcement a request asks for, in Korean local time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Announcement {
    pub date: String,
    pub time: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub category: String,
    #[serde(default)]
    pub obsr_value: String,
    #[serde(default)]
    pub fcst_date: String,
    #[serde(default)]
    pub fcst_time: String,
    #[serde(default)]
    pub fcst_value: String,
}

pub struct Kma {
    api_key: String,
    outbound: Outbound,
    observations: Cache<(ForecastKind, Announcement, Grid), Answer<Observation>>,
    versions: Cache<(String, Announcement), Answer<Value>>,
}

#[derive(Clone)]
struct Answer<T> {
    /// Missing when the service has no data.
    items: Option<Arc<[T]>>,
    expires_at: Timestamp,
}

impl<T> Answer<T> {
    fn new(items: Option<Vec<T>>, lifetime: Duration) -> Self {
        let lifetime = if items.is_some() { lifetime } else { NO_DATA_LIFETIME };
        Self {
            items: items.map(Arc::from),
            expires_at: Timestamp::now() + TimeDelta::from_std(lifetime).expect("announcements are hours apart at most"),
        }
    }
}

struct AnswerLifetime;

impl<K, T> Expiry<K, Answer<T>> for AnswerLifetime {
    fn expire_after_create(&self, _: &K, answer: &Answer<T>, _: std::time::Instant) -> Option<Duration> {
        Some((answer.expires_at - Timestamp::now()).to_std().unwrap_or_default())
    }
}

/// Which of the kept forecasts are meant. Whatever is left out may be anything.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct CacheQuery {
    nx: Option<i32>,
    ny: Option<i32>,
    kind: Option<ForecastKind>,
}

impl CacheQuery {
    fn matches(&self, kind: ForecastKind, grid: Grid) -> bool {
        self.nx.is_none_or(|x| x == grid.x) && self.ny.is_none_or(|y| y == grid.y) && self.kind.is_none_or(|wanted| wanted == kind)
    }
}

/// The forecasts that are kept in memory until the next announcement.
#[derive(Serialize)]
pub struct ForecastCache {
    capacity: u64,
    entries: Vec<CachedForecast>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CachedForecast {
    kind: ForecastKind,
    nx: i32,
    ny: i32,
    base_date: String,
    base_time: String,
    expires_at: Timestamp,
    is_no_data: bool,
}

#[derive(Deserialize)]
struct Envelope<T> {
    response: ResponseBody<T>,
}

#[derive(Deserialize)]
struct ResponseBody<T> {
    header: ResponseHeader,
    body: Option<Body<T>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResponseHeader {
    result_code: String,
    #[serde(default)]
    result_msg: String,
}

#[derive(Deserialize)]
struct Body<T> {
    items: Items<T>,
}

#[derive(Deserialize)]
struct Items<T> {
    item: Vec<T>,
}

enum Failure {
    /// Trying again may help.
    Temporary(String),
    Permanent(String),
}

impl ForecastKind {
    fn operation(self) -> &'static str {
        match self {
            Self::Current => "getUltraSrtNcst",
            Self::UltraShort => "getUltraSrtFcst",
            Self::ShortTerm => "getVilageFcst",
        }
    }

    fn row_count(self) -> &'static str {
        match self {
            Self::Current => "10",
            Self::UltraShort => "60",
            Self::ShortTerm => "1000",
        }
    }

    /// The hours of a day with an announcement, the minute it is dated, and the minute it becomes available.
    fn schedule(self) -> (u32, u32, u32) {
        match self {
            Self::Current => (1, 0, 40),
            Self::UltraShort => (1, 30, 45),
            Self::ShortTerm => (3, 0, 10),
        }
    }

    /// Returns the latest available announcement and how long it stays the latest.
    fn latest(self, now: DateTime<Utc>) -> (Announcement, Duration) {
        let (interval_hours, dated_minute, available_minute) = self.schedule();
        let offset = FixedOffset::east_opt(KST_OFFSET_SECONDS).expect("the offset is within a day");
        let now = now.with_timezone(&offset);
        let available_for = now - TimeDelta::minutes(i64::from(available_minute));
        let first_hour = interval_hours - 1;
        let hours_since = (available_for.hour() + interval_hours - first_hour) % interval_hours;
        let announced = (available_for - TimeDelta::hours(i64::from(hours_since)))
            .with_minute(dated_minute)
            .expect("every hour has this minute");

        let hour_start =
            available_for - TimeDelta::minutes(i64::from(available_for.minute())) - TimeDelta::seconds(i64::from(available_for.second()));
        let next = hour_start + TimeDelta::hours(i64::from(interval_hours - hours_since)) + TimeDelta::minutes(i64::from(available_minute));
        let announcement = Announcement {
            date: announced.format("%Y%m%d").to_string(),
            time: announced.format("%H%M").to_string(),
        };
        (announcement, (next - now).to_std().unwrap_or_default().max(MIN_LIFETIME))
    }
}

impl Kma {
    pub fn new(api_key: String, outbound: Outbound) -> Self {
        Self {
            api_key,
            outbound,
            observations: Cache::builder()
                .max_capacity(MAX_CACHED_ANSWERS)
                .expire_after(AnswerLifetime)
                .build(),
            versions: Cache::builder()
                .max_capacity(MAX_CACHED_ANSWERS)
                .expire_after(AnswerLifetime)
                .build(),
        }
    }

    /// Fetches the latest announcement for a cell. Concurrent requests for the same one share a single call.
    pub async fn observations(&self, kind: ForecastKind, grid: Grid) -> Result<(Announcement, Arc<[Observation]>)> {
        let (announcement, lifetime) = kind.latest(Utc::now());
        let (x, y) = (grid.x.to_string(), grid.y.to_string());
        let parameters = [
            ("numOfRows", kind.row_count()),
            ("pageNo", "1"),
            ("dataType", "JSON"),
            ("base_date", &announcement.date),
            ("base_time", &announcement.time),
            ("nx", &x),
            ("ny", &y),
        ];
        let answer = self
            .observations
            .try_get_with(
                (kind, announcement.clone(), grid),
                self.fetch(kind.operation(), &parameters, lifetime),
            )
            .await;
        Ok((announcement, into_items(answer)?))
    }

    pub async fn version(&self, file_type: &str) -> Result<Value> {
        let (announcement, lifetime) = ForecastKind::ShortTerm.latest(Utc::now());
        let base = format!("{}{}", announcement.date, announcement.time);
        let parameters = [
            ("numOfRows", "1"),
            ("pageNo", "1"),
            ("dataType", "JSON"),
            ("ftype", file_type),
            ("basedatetime", &base),
        ];
        let answer = self
            .versions
            .try_get_with(
                (file_type.to_owned(), announcement),
                self.fetch("getFcstVersion", &parameters, lifetime),
            )
            .await;
        into_items(answer)?.first().cloned().ok_or(AppError::WeatherDataNotFound)
    }

    /// Lists the forecasts that need not be fetched again. What the service says about its versions is not among them.
    pub fn cache(&self) -> ForecastCache {
        let kept = self.observations.iter().map(|(key, answer)| {
            let (kind, announcement, grid) = key.as_ref();
            CachedForecast {
                kind: *kind,
                nx: grid.x,
                ny: grid.y,
                base_date: announcement.date.clone(),
                base_time: announcement.time.clone(),
                expires_at: answer.expires_at,
                is_no_data: answer.items.is_none(),
            }
        });
        let mut entries: Vec<_> = kept.collect();
        entries.sort_by(|a, b| {
            let place = |entry: &CachedForecast| (entry.kind, entry.nx, entry.ny);
            place(a).cmp(&place(b)).then_with(|| b.expires_at.cmp(&a.expires_at))
        });
        ForecastCache {
            capacity: MAX_CACHED_ANSWERS,
            entries,
        }
    }

    /// Forgets forecasts, so that they are fetched when somebody asks for them again. Returns how many there were.
    pub async fn forget(&self, query: &CacheQuery) -> usize {
        let keys: Vec<_> = self
            .observations
            .iter()
            .map(|(key, _)| key)
            .filter(|key| query.matches(key.0, key.2))
            .collect();
        let mut forgotten = 0;
        for key in keys {
            forgotten += usize::from(self.observations.remove(key.as_ref()).await.is_some());
        }
        forgotten
    }

    async fn fetch<T: DeserializeOwned>(
        &self,
        operation: &str,
        parameters: &[(&str, &str)],
        lifetime: Duration,
    ) -> Result<Answer<T>, String> {
        let mut attempt = 1;
        loop {
            match self.request(operation, parameters).await {
                Ok(items) => return Ok(Answer::new(items, lifetime)),
                Err(Failure::Temporary(_)) if attempt < MAX_ATTEMPTS => tokio::time::sleep(RETRY_DELAY * attempt).await,
                Err(Failure::Temporary(reason) | Failure::Permanent(reason)) => return Err(reason),
            }
            attempt += 1;
        }
    }

    async fn request<T: DeserializeOwned>(&self, operation: &str, parameters: &[(&str, &str)]) -> Result<Option<Vec<T>>, Failure> {
        let temporary = |error: reqwest::Error| Failure::Temporary(error.without_url().to_string());
        let response = self
            .outbound
            .get(format!("{BASE_URL}/{operation}"))
            .query(&[("serviceKey", &self.api_key)])
            .query(parameters)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(temporary)?;

        let status = response.status();
        if status.is_client_error() {
            return Err(Failure::Permanent(format!("HTTP {}", status.as_u16())));
        }
        if !status.is_success() {
            return Err(Failure::Temporary(format!("HTTP {}", status.as_u16())));
        }

        let Envelope { response } = response.json::<Envelope<T>>().await.map_err(temporary)?;
        match (response.header.result_code.as_str(), response.body) {
            (SUCCESS_CODE, Some(body)) => Ok(Some(body.items.item)),
            (SUCCESS_CODE, None) => Err(Failure::Temporary("the response has no body".to_owned())),
            (NO_DATA_CODE, _) => Ok(None),
            _ => Err(Failure::Permanent(response.header.result_msg)),
        }
    }
}

fn into_items<T>(answer: Result<Answer<T>, Arc<String>>) -> Result<Arc<[T]>> {
    let answer = answer.map_err(|reason| AppError::WeatherKmaApiError(reason.to_string()))?;
    answer.items.ok_or(AppError::WeatherDataNotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps a forecast for each of these cells, without data for those with an `x` of zero.
    async fn keep(kma: &Kma, cells: &[(ForecastKind, i32, i32)]) {
        for (kind, x, y) in cells {
            let (announcement, lifetime) = kind.latest(Utc::now());
            let answer = Answer::new((*x > 0).then(Vec::new), lifetime);
            kma.observations.insert((*kind, announcement, Grid { x: *x, y: *y }), answer).await;
        }
    }

    fn cells(kma: &Kma) -> Vec<(ForecastKind, i32, i32)> {
        kma.cache().entries.iter().map(|entry| (entry.kind, entry.nx, entry.ny)).collect()
    }

    #[tokio::test]
    async fn forgets_only_the_forecasts_that_are_meant() {
        use ForecastKind::{Current, ShortTerm, UltraShort};

        let all = [(Current, 1, 1), (Current, 1, 2), (UltraShort, 1, 1), (ShortTerm, 2, 1)];
        for (nx, ny, kind, kept) in [
            (None, None, None, &[][..]),
            (Some(1), None, None, &[(ShortTerm, 2, 1)]),
            (None, Some(1), None, &[(Current, 1, 2)]),
            (None, None, Some(Current), &[(UltraShort, 1, 1), (ShortTerm, 2, 1)]),
            (
                Some(1),
                Some(1),
                Some(Current),
                &[(Current, 1, 2), (UltraShort, 1, 1), (ShortTerm, 2, 1)],
            ),
            (Some(3), None, None, &all),
        ] {
            let kma = Kma::new(String::new(), Outbound::new(None));
            keep(&kma, &all).await;
            assert_eq!(cells(&kma), all);
            assert_eq!(kma.forget(&CacheQuery { nx, ny, kind }).await, all.len() - kept.len());
            assert_eq!(cells(&kma), kept, "{nx:?} {ny:?} {kind:?}");
        }
    }

    #[tokio::test]
    async fn keeps_missing_forecasts_only_for_a_moment() {
        let kma = Kma::new(String::new(), Outbound::new(None));
        keep(&kma, &[(ForecastKind::Current, 0, 1), (ForecastKind::Current, 1, 1)]).await;
        let soon = Timestamp::now() + TimeDelta::from_std(NO_DATA_LIFETIME).unwrap();
        let entries = kma.cache().entries;
        assert!(entries[0].is_no_data && entries[0].expires_at <= soon);
        assert!(!entries[1].is_no_data);
        assert_eq!(serde_json::to_value(&entries[0]).unwrap()["kind"], "current");
        assert_eq!(serde_json::to_value(ForecastKind::UltraShort).unwrap(), "ultra-short");
    }

    fn latest(kind: ForecastKind, korean_time: &str) -> (String, u64) {
        let now = DateTime::parse_from_rfc3339(&format!("{korean_time}+09:00")).unwrap().to_utc();
        let (announcement, lifetime) = kind.latest(now);
        (format!("{} {}", announcement.date, announcement.time), lifetime.as_secs() / 60)
    }

    #[test]
    fn follows_the_hourly_schedules() {
        assert_eq!(
            latest(ForecastKind::Current, "2026-01-02T09:39:00"),
            ("20260102 0800".to_owned(), 1)
        );
        assert_eq!(
            latest(ForecastKind::Current, "2026-01-02T09:40:00"),
            ("20260102 0900".to_owned(), 60)
        );
        assert_eq!(
            latest(ForecastKind::Current, "2026-01-02T00:10:00"),
            ("20260101 2300".to_owned(), 30)
        );
        assert_eq!(
            latest(ForecastKind::UltraShort, "2026-01-02T09:44:00"),
            ("20260102 0830".to_owned(), 1)
        );
        assert_eq!(
            latest(ForecastKind::UltraShort, "2026-01-02T09:45:00"),
            ("20260102 0930".to_owned(), 60)
        );
    }

    #[test]
    fn follows_the_three_hour_schedule() {
        assert_eq!(
            latest(ForecastKind::ShortTerm, "2026-01-02T02:09:00"),
            ("20260101 2300".to_owned(), 1)
        );
        assert_eq!(
            latest(ForecastKind::ShortTerm, "2026-01-02T02:10:00"),
            ("20260102 0200".to_owned(), 180)
        );
        assert_eq!(
            latest(ForecastKind::ShortTerm, "2026-01-02T04:59:00"),
            ("20260102 0200".to_owned(), 11)
        );
        assert_eq!(
            latest(ForecastKind::ShortTerm, "2026-01-02T23:30:00"),
            ("20260102 2300".to_owned(), 160)
        );
    }
}
