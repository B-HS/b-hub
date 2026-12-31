//! What the weather was like somewhere. Apple knows it, and its contract lets nobody keep that for longer than a moment.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use chrono::TimeDelta;
use garde::Validate;
use moka::sync::Cache;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    config::AppleKey,
    error::{AppError, InvalidField, Result},
    extract::Reason,
    outbound::{Outbound, describe},
    time::Timestamp,
};

const ADDRESS: &str = "https://weatherkit.apple.com/api/v1/weather/en";
const TOKEN_LASTS: TimeDelta = TimeDelta::hours(1);
/// A token that ends while Apple reads it is of no use.
const TOKEN_ENDS_EARLY: TimeDelta = TimeDelta::minutes(5);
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

struct Signer {
    key: EcdsaKeyPair,
    names: AppleKey,
    service_id: String,
    token: Mutex<Option<(String, Timestamp)>>,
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
            let signer = Signer::new(names, service_id);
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

impl Signer {
    fn new(names: AppleKey, service_id: String) -> Option<Self> {
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &content_of(&names.private_key)?).ok()?;
        Some(Self {
            key,
            names,
            service_id,
            token: Mutex::default(),
        })
    }

    /// Goes on with the last token as long as it lasts.
    fn token(&self, now: Timestamp) -> String {
        let mut known = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, end)) = &*known
            && now + TOKEN_ENDS_EARLY < *end
        {
            return token.clone();
        }
        let end = now + TOKEN_LASTS;
        let token = self.sign(now, end);
        *known = Some((token.clone(), end));
        token
    }

    fn sign(&self, now: Timestamp, end: Timestamp) -> String {
        let AppleKey { team_id, key_id, .. } = &self.names;
        let header = json!({ "alg": "ES256", "kid": key_id, "id": format!("{team_id}.{}", self.service_id) });
        let claims = json!({ "iss": team_id, "iat": now.millis() / 1000, "exp": end.millis() / 1000, "sub": self.service_id });
        let [header, claims] = [header, claims].map(|part| BASE64_URL_SAFE_NO_PAD.encode(part.to_string()));
        let signed = format!("{header}.{claims}");
        let signature = self.key.sign(&SystemRandom::new(), signed.as_bytes()).expect("the key can sign");
        format!("{signed}.{}", BASE64_URL_SAFE_NO_PAD.encode(signature.as_ref()))
    }
}

/// Reads a key as the file from Apple has it. Settings have only one line, so its lines may also be joined, or parted by `\n`.
fn content_of(key: &str) -> Option<Vec<u8>> {
    let content: String = key
        .replace("\\n", "\n")
        .replace("-----BEGIN PRIVATE KEY-----", "")
        .replace("-----END PRIVATE KEY-----", "")
        .split_whitespace()
        .collect();
    BASE64_STANDARD.decode(content).ok()
}

/// A key that nobody else has, as Apple writes it.
#[cfg(test)]
pub fn new_apple_key() -> AppleKey {
    let content = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
    let content = BASE64_STANDARD.encode(content.as_ref());
    AppleKey {
        team_id: "TEAM".to_owned(),
        key_id: "KEY".to_owned(),
        private_key: format!("-----BEGIN PRIVATE KEY-----\\n{content}\\n-----END PRIVATE KEY-----"),
    }
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    #[test]
    fn signs_as_apple_wants_it() {
        let signer = Signer::new(new_apple_key(), "net.example.weather".to_owned()).unwrap();
        let now = Timestamp::now();
        let token = signer.token(now);
        assert_eq!(signer.token(now + TimeDelta::minutes(50)), token);
        assert_ne!(signer.token(now + TimeDelta::minutes(56)), token);

        let (signed, signature) = token.rsplit_once('.').unwrap();
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap();
        let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, signer.key.public_key().as_ref());
        public.verify(signed.as_bytes(), &signature).unwrap();
        let parts: Vec<Value> = signed
            .split('.')
            .map(|part| serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap())
            .collect();
        assert_eq!(parts[0], json!({ "alg": "ES256", "kid": "KEY", "id": "TEAM.net.example.weather" }));
        let start = now.millis() / 1000;
        assert_eq!(
            parts[1],
            json!({ "iss": "TEAM", "iat": start, "exp": start + 3600, "sub": "net.example.weather" })
        );
    }

    #[test]
    fn reads_no_other_keys() {
        for wrong in ["", "nonsense", "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----"] {
            let key = AppleKey {
                private_key: wrong.to_owned(),
                ..new_apple_key()
            };
            assert!(Signer::new(key, String::new()).is_none(), "{wrong}");
        }
    }
}
