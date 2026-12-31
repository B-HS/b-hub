//! What the weather was like somewhere. Apple knows it, and its contract lets nobody keep that for longer than a moment.

use std::{sync::Arc, time::Duration};

use chrono::TimeDelta;
use garde::Validate;
use moka::sync::Cache;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};

use crate::{
    apple::Signer,
    config::AppleKey,
    error::{AppError, InvalidField, Result},
    extract::Reason,
    outbound::{Outbound, describe},
    time::Timestamp,
};

const ADDRESS: &str = "https://weatherkit.apple.com/api/v1/weather/en";
/// The clocks of devices are not all the same.
const AHEAD: TimeDelta = TimeDelta::minutes(5);
const REMEMBERED: u64 = 200;
const REMEMBERED_FOR: Duration = Duration::from_mins(10);
/// Places that are about a kilometer apart have the same weather.
const PER_DEGREE: f64 = 100.0;
const MILLIS_PER_HOUR: i64 = 60 * 60 * 1000;
/// When it may be worth asking again.
const PAUSE: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Weather(Arc<Parts>);

struct Parts {
    outbound: Outbound,
    /// Missing when nobody has given the hub a key.
    signer: Option<Signer>,
    known: Cache<Spot, Conditions>,
}

/// About where and when.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Spot {
    latitude: i64,
    longitude: i64,
    hour: i64,
}

/// In the body and not in the address, so that no log has it.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct WeatherQuery {
    #[garde(range(min = -90.0, max = 90.0))]
    latitude: f64,
    #[garde(range(min = -180.0, max = 180.0))]
    longitude: f64,
    /// Now, if it is missing.
    #[garde(skip)]
    at: Option<Timestamp>,
}

#[derive(Debug, Serialize)]
pub struct WeatherThen {
    at: Timestamp,
    #[serde(flatten)]
    conditions: Conditions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase"))]
struct Conditions {
    /// As Apple calls it.
    #[serde(rename(deserialize = "conditionCode"))]
    condition: String,
    /// In degrees Celsius.
    temperature: f64,
    #[serde(rename(deserialize = "daylight"))]
    is_daylight: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    current_weather: Option<Conditions>,
}

impl Weather {
    pub fn new(outbound: Outbound, key: Option<AppleKey>, service_id: Option<String>) -> Self {
        let signer = key.zip(service_id).and_then(|(names, service_id)| {
            let signer = Signer::new(names, Some(service_id));
            if signer.is_none() {
                tracing::error!("APPLE_PRIVATE_KEY is no key, so there is no weather");
            }
            signer
        });
        let known = Cache::builder().max_capacity(REMEMBERED).time_to_live(REMEMBERED_FOR).build();
        Self(Arc::new(Parts { outbound, signer, known }))
    }

    pub async fn at(&self, query: &WeatherQuery) -> Result<WeatherThen> {
        let now = Timestamp::now();
        let at = query.at.unwrap_or(now);
        if at > now + AHEAD {
            return Err(AppError::invalid_fields(vec![InvalidField::new(
                "at".to_owned(),
                Reason::OutOfRange,
            )]));
        }
        let signer = self.0.signer.as_ref().ok_or(AppError::ServiceUnavailable(PAUSE))?;
        let spot = Spot::of(query, at);
        if let Some(conditions) = self.0.known.get(&spot) {
            return Ok(WeatherThen { at, conditions });
        }
        let conditions = self.ask(signer, spot, at.min(now)).await?.ok_or(AppError::MemoWeatherMissing)?;
        self.0.known.insert(spot, conditions.clone());
        Ok(WeatherThen { at, conditions })
    }

    /// Returns nothing when Apple does not know.
    async fn ask(&self, signer: &Signer, spot: Spot, at: Timestamp) -> Result<Option<Conditions>> {
        let [latitude, longitude] = spot.degrees();
        let request = self
            .0
            .outbound
            .request_guarded(Method::GET, format!("{ADDRESS}/{latitude}/{longitude}"))
            .query(&[("dataSets", "currentWeather"), ("currentAsOf", &at.whole_second().to_string())])
            .bearer_auth(signer.token(Timestamp::now()));
        let failed = |reason: String| {
            tracing::warn!(reason, "Apple does not tell the weather");
            AppError::ServiceUnavailable(PAUSE)
        };
        let answer = request.send().await.map_err(|error| failed(describe(error)))?;
        match answer.status() {
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => {
                let answer: Answer = answer.json().await.map_err(|error| failed(describe(error)))?;
                Ok(answer.current_weather)
            }
            status => Err(failed(status.to_string())),
        }
    }
}

impl Spot {
    #[allow(clippy::cast_possible_truncation, reason = "degrees are small")]
    fn of(query: &WeatherQuery, at: Timestamp) -> Self {
        let near = |degrees: f64| (degrees * PER_DEGREE).round() as i64;
        Self {
            latitude: near(query.latitude),
            longitude: near(query.longitude),
            hour: at.millis().div_euclid(MILLIS_PER_HOUR),
        }
    }

    #[allow(clippy::cast_precision_loss, reason = "degrees are small")]
    fn degrees(self) -> [f64; 2] {
        [self.latitude, self.longitude].map(|degrees| degrees as f64 / PER_DEGREE)
    }
}
