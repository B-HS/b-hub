//! Sends what webhooks have to hear. Everything is written down before, so nothing gets lost when a server ends or another one is away.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use chrono::TimeDelta;
use futures_util::{StreamExt, stream};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{
    Method, StatusCode,
    header::{CONTENT_TYPE, USER_AGENT},
};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{MySqlPool, types::Json};
use tokio::{select, sync::Notify, time::sleep};

use super::webhook::{Event, key_of, read_address};
use crate::{
    background::Background,
    cipher::Cipher,
    domain::Domain,
    error::{AppError, Result, retry_locked},
    logs::{Logs, NewLogEvent, Severity},
    outbound::{self, Outbound},
    rate_limit::RateLimiter,
    text::truncated,
    time::Timestamp,
};

const AGENT: &str = "hub-memo/1.0 (webhook)";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FAILURE_CHARS: usize = 255;
/// How long to wait before each time that something is sent again.
const PAUSES: [TimeDelta; 7] = [
    TimeDelta::seconds(5),
    TimeDelta::minutes(5),
    TimeDelta::minutes(30),
    TimeDelta::hours(2),
    TimeDelta::hours(5),
    TimeDelta::hours(10),
    TimeDelta::hours(24),
];
/// A webhook where nothing has arrived for so long is turned off.
const HOPELESS: TimeDelta = TimeDelta::days(5);
/// If the server ends while it sends something, that is sent again after this.
const LEASE: TimeDelta = TimeDelta::minutes(2);
const AT_ONCE: u32 = 50;
const CONCURRENT: usize = 4;
const PER_MINUTE: u32 = 60;
const TURNED_OFF: &str = "MEMO_WEBHOOK_OFF";

#[derive(Clone)]
pub struct Courier(Arc<Parts>);

struct Parts {
    database: MySqlPool,
    background: Background,
    outbound: Outbound,
    logs: Logs,
    /// Missing when no secret is configured. Then there are no webhooks.
    cipher: Option<Cipher>,
    /// The users whose webhooks somebody is looking after.
    rounds: Mutex<HashMap<String, Round>>,
    limiter: RateLimiter,
}

struct Round {
    /// Whether something has happened since the last look.
    is_called: bool,
    bell: Arc<Notify>,
}

/// Something that is being sent.
struct Parcel {
    id: String,
    webhook_id: String,
    user_id: String,
    event: String,
    payload: Json<Value>,
    attempts: u8,
    url: String,
    secret: String,
    previous_secret: Option<String>,
    previous_secret_until: Option<Timestamp>,
    failing_since: Option<Timestamp>,
    name: String,
}

/// A webhook that was just turned off because nothing arrives there.
struct TurnedOff {
    id: String,
    user_id: String,
    name: String,
    reason: &'static str,
}

enum Outcome {
    Answered(StatusCode),
    Failed(String),
}

impl Courier {
    pub fn new(database: MySqlPool, background: Background, outbound: Outbound, logs: Logs, cipher: Option<Cipher>) -> Self {
        Self(Arc::new(Parts {
            database,
            background,
            outbound,
            logs,
            cipher,
            rounds: Mutex::default(),
            limiter: RateLimiter::new(PER_MINUTE, Duration::from_mins(1)),
        }))
    }

    pub fn cipher(&self) -> Result<&Cipher> {
        self.0.cipher.as_ref().ok_or(AppError::ServiceNotConfigured)
    }

    fn rounds(&self) -> MutexGuard<'_, HashMap<String, Round>> {
        self.0.rounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks whether something that a user has just done has to be sent.
    pub fn call(&self, user_id: &str) {
        if self.0.cipher.is_none() || self.0.background.is_closing() {
            return;
        }
        match self.rounds().entry(user_id.to_owned()) {
            Entry::Occupied(mut round) => {
                round.get_mut().is_called = true;
                round.get().bell.notify_one();
            }
            Entry::Vacant(place) => {
                let bell = Arc::new(Notify::new());
                place.insert(Round {
                    is_called: false,
                    bell: bell.clone(),
                });
                let (courier, user_id) = (self.clone(), user_id.to_owned());
                self.0
                    .background
                    .spawn("memo-webhooks", async move { courier.go_round(&user_id, &bell).await });
            }
        }
    }

    /// Goes on with what another server has left behind when it ended.
    pub async fn resume(&self) -> Result<()> {
        let users = sqlx::query_scalar!(
            "SELECT DISTINCT webhook.user_id FROM memo_webhook_delivery AS delivery JOIN memo_webhook AS webhook ON webhook.id = delivery.webhook_id
             WHERE delivery.next_at IS NOT NULL AND webhook.is_active"
        );
        for user_id in users.fetch_all(&self.0.database).await? {
            self.call(&user_id);
        }
        Ok(())
    }

    /// Sends what is due and waits for what comes later, until nothing is left. Waiting costs next to nothing.
    async fn go_round(&self, user_id: &str, bell: &Notify) {
        loop {
            let next = match self.send_due(user_id).await {
                Ok(()) => self.next_time(user_id).await,
                Err(error) => Err(error),
            };
            let next = next.unwrap_or_else(|error| {
                tracing::error!(%error, "webhooks have to wait for the next change");
                None
            });
            let Some(next) = next else {
                let mut rounds = self.rounds();
                match rounds.get_mut(user_id) {
                    Some(round) if round.is_called => {
                        round.is_called = false;
                        continue;
                    }
                    _ => {
                        rounds.remove(user_id);
                        return;
                    }
                }
            };
            select! {
                () = sleep((next - Timestamp::now()).to_std().unwrap_or_default()) => {}
                () = bell.notified() => {}
                // Another server goes on with it.
                _ = self.0.background.closed_at() => return,
            }
        }
    }

    async fn next_time(&self, user_id: &str) -> Result<Option<Timestamp>> {
        let next = sqlx::query_scalar!(
            "SELECT delivery.next_at FROM memo_webhook AS webhook JOIN memo_webhook_delivery AS delivery ON delivery.webhook_id = webhook.id
             WHERE webhook.user_id = ? AND webhook.is_active AND delivery.next_at IS NOT NULL ORDER BY delivery.next_at LIMIT 1",
            user_id
        );
        Ok(next.fetch_optional(&self.0.database).await?.flatten())
    }

    /// Sends what a user has whose time has come.
    async fn send_due(&self, user_id: &str) -> Result<()> {
        let parcels = retry_locked(|| self.claim(user_id)).await?;
        let results: Vec<_> = stream::iter(parcels)
            .map(|parcel| self.deliver(parcel))
            .buffer_unordered(CONCURRENT)
            .collect()
            .await;
        // Webhooks of the same server are turned off together, and Discord hears of the same kind of event once a minute.
        self.tell(results.iter().flatten().flatten());
        results.into_iter().try_for_each(|result| result.map(drop))
    }

    /// Takes what is due, so that no other server sends it as well.
    async fn claim(&self, user_id: &str) -> sqlx::Result<Vec<Parcel>> {
        let mut transaction = self.0.database.begin().await?;
        let now = Timestamp::now();
        let parcels = sqlx::query_as!(
            Parcel,
            r#"SELECT delivery.id, delivery.webhook_id, webhook.user_id, delivery.event, delivery.payload AS "payload: Json<Value>",
                      delivery.attempts, webhook.url, webhook.secret, webhook.previous_secret, webhook.previous_secret_until,
                      webhook.failing_since, webhook.name
               FROM memo_webhook_delivery AS delivery JOIN memo_webhook AS webhook ON webhook.id = delivery.webhook_id
               WHERE delivery.next_at <= ? AND webhook.is_active AND webhook.user_id = ?
               ORDER BY delivery.next_at LIMIT ? FOR UPDATE OF delivery SKIP LOCKED"#,
            now,
            user_id,
            AT_ONCE
        )
        .fetch_all(&mut *transaction)
        .await?;
        for parcel in &parcels {
            sqlx::query!(
                "UPDATE memo_webhook_delivery SET status = 'sending', attempts = attempts + 1, next_at = ? WHERE id = ?",
                now + LEASE,
                parcel.id
            )
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(parcels)
    }

    /// Sends one thing now, because the user wants it. It begins again from the first try.
    pub async fn send_now(&self, id: &str) -> Result<()> {
        self.cipher()?;
        sqlx::query!(
            "UPDATE memo_webhook_delivery SET status = 'sending', attempts = 1, next_at = ? WHERE id = ?",
            Timestamp::now() + LEASE,
            id
        )
        .execute(&self.0.database)
        .await?;
        let parcel = sqlx::query_as!(
            Parcel,
            r#"SELECT delivery.id, delivery.webhook_id, webhook.user_id, delivery.event, delivery.payload AS "payload: Json<Value>",
                      0 AS "attempts!: u8", webhook.url, webhook.secret, webhook.previous_secret, webhook.previous_secret_until,
                      webhook.failing_since, webhook.name
               FROM memo_webhook_delivery AS delivery JOIN memo_webhook AS webhook ON webhook.id = delivery.webhook_id WHERE delivery.id = ?"#,
            id
        );
        match parcel.fetch_optional(&self.0.database).await? {
            Some(parcel) => {
                self.tell(self.deliver(parcel).await?.iter());
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Tells that webhooks were turned off, in the records and on Discord. Their addresses stay out of it, because they may be secret.
    fn tell<'a>(&self, turned_off: impl Iterator<Item = &'a TurnedOff>) {
        let turned_off: Vec<_> = turned_off.collect();
        let Some(first) = turned_off.first() else {
            return;
        };
        let lines: Vec<_> = turned_off
            .iter()
            .map(|webhook| format!("- {}: {}", webhook.name, webhook.reason))
            .collect();
        let ids: Vec<_> = turned_off.iter().map(|webhook| &webhook.id).collect();
        self.0.logs.record_later(NewLogEvent {
            service: Domain::Memo.service(),
            error_code: TURNED_OFF.to_owned(),
            error_description: Some(format!(
                "메모 웹훅이 꺼졌습니다. 웹훅 설정에서 다시 켤 수 있습니다.\n{}",
                lines.join("\n")
            )),
            severity: Severity::Error as i16,
            source: Some("server".to_owned()),
            details: Some(json!({ "userId": first.user_id, "webhookIds": ids })),
            ..NewLogEvent::default()
        });
    }

    /// Returns the webhook if this has turned it off.
    async fn deliver(&self, parcel: Parcel) -> Result<Option<TurnedOff>> {
        let usage = self.0.limiter.count(&parcel.user_id);
        if usage.is_exceeded() {
            let next_at = Timestamp::now() + TimeDelta::seconds(usage.seconds_left(Timestamp::now()));
            sqlx::query!(
                "UPDATE memo_webhook_delivery SET status = 'waiting', attempts = ?, next_at = ? WHERE id = ?",
                parcel.attempts,
                next_at,
                parcel.id
            )
            .execute(&self.0.database)
            .await?;
            return Ok(None);
        }
        let begin = Instant::now();
        let outcome = self.send(&parcel).await;
        let duration_ms = u32::try_from(begin.elapsed().as_millis()).unwrap_or(u32::MAX);
        self.note(&parcel, &outcome, duration_ms).await
    }

    async fn send(&self, parcel: &Parcel) -> Outcome {
        // The rules may have changed since the user has given the address.
        let Some(url) = read_address(&parcel.url) else {
            return Outcome::Failed("the address cannot be used".to_owned());
        };
        let body = parcel.payload.0.to_string();
        let timestamp = Timestamp::now().millis() / 1000;
        let signatures = match self.sign(parcel, timestamp, &body).await {
            Ok(signatures) => signatures,
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        let request = self
            .0
            .outbound
            .request_guarded(Method::POST, url)
            .timeout(TIMEOUT)
            .header(CONTENT_TYPE, "application/json")
            .header(USER_AGENT, AGENT)
            .header("webhook-id", &parcel.id)
            .header("webhook-timestamp", timestamp)
            .header("webhook-signature", signatures)
            .body(body);
        match outbound::deliver(request).await {
            Ok(status) => Outcome::Answered(status),
            Err(failure) => Outcome::Failed(failure),
        }
    }

    /// Signs as `Standard Webhooks` wants it, with every secret that still counts.
    async fn sign(&self, parcel: &Parcel, timestamp: i64, body: &str) -> Result<String> {
        let cipher = self.cipher()?;
        let previous = parcel.previous_secret.as_ref();
        let previous = previous.filter(|_| parcel.previous_secret_until.is_some_and(|until| until > Timestamp::now()));
        let mut signatures = Vec::new();
        for secret in [Some(&parcel.secret), previous].into_iter().flatten() {
            let secret = cipher
                .decrypt(secret)
                .await
                .map_err(|error| AppError::InternalError(error.into()))?;
            signatures.extend(key_of(&secret).map(|key| signature(&key, &parcel.id, timestamp, body)));
        }
        Ok(signatures.join(" "))
    }

    /// Writes down what has become of it, and when to try again.
    async fn note(&self, parcel: &Parcel, outcome: &Outcome, duration_ms: u32) -> Result<Option<TurnedOff>> {
        let now = Timestamp::now();
        let (status, failure) = match outcome {
            Outcome::Answered(status) => (Some(status.as_u16()), None),
            Outcome::Failed(failure) => (None, Some(truncated(failure, MAX_FAILURE_CHARS))),
        };
        let is_delivered = matches!(outcome, Outcome::Answered(status) if status.is_success());
        let pause = PAUSES
            .get(usize::from(parcel.attempts))
            .filter(|_| !is_delivered && parcel.event != Event::Ping.name());
        let state = match (is_delivered, pause) {
            (true, _) => "delivered",
            (false, Some(_)) => "waiting",
            (false, None) => "failed",
        };
        sqlx::query!(
            "UPDATE memo_webhook_delivery SET status = ?, next_at = ?, response_status = ?, failure = ?, duration_ms = ? WHERE id = ?",
            state,
            pause.map(|pause| now + *pause),
            status,
            failure,
            duration_ms,
            parcel.id
        )
        .execute(&self.0.database)
        .await?;
        if is_delivered {
            if parcel.failing_since.is_some() {
                sqlx::query!("UPDATE memo_webhook SET failing_since = NULL WHERE id = ?", parcel.webhook_id)
                    .execute(&self.0.database)
                    .await?;
            }
            return Ok(None);
        }
        sqlx::query!(
            "UPDATE memo_webhook SET failing_since = COALESCE(failing_since, ?) WHERE id = ?",
            now,
            parcel.webhook_id
        )
        .execute(&self.0.database)
        .await?;
        let reason = if matches!(outcome, Outcome::Answered(StatusCode::GONE)) {
            "받는 쪽이 없어진 주소라고 답했습니다(410)."
        } else if parcel.failing_since.is_some_and(|since| now - since > HOPELESS) {
            "5일 동안 한 번도 받지 못했습니다."
        } else {
            return Ok(None);
        };
        // Several things may be on their way at once, but only one of them turns it off.
        let updated = sqlx::query!(
            "UPDATE memo_webhook SET is_active = FALSE WHERE id = ? AND is_active",
            parcel.webhook_id
        )
        .execute(&self.0.database)
        .await?;
        self.give_up(&parcel.webhook_id).await?;
        Ok((updated.rows_affected() > 0).then(|| TurnedOff {
            id: parcel.webhook_id.clone(),
            user_id: parcel.user_id.clone(),
            name: parcel.name.clone(),
            reason,
        }))
    }

    /// Lets go of everything that a webhook was waiting for.
    pub async fn give_up(&self, webhook_id: &str) -> Result<()> {
        sqlx::query!(
            "UPDATE memo_webhook_delivery SET status = 'failed', next_at = NULL WHERE webhook_id = ? AND next_at IS NOT NULL",
            webhook_id
        )
        .execute(&self.0.database)
        .await?;
        Ok(())
    }
}

fn signature(key: &[u8], id: &str, timestamp: i64, body: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("keys of any length are valid");
    mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
    format!("v1,{}", BASE64_STANDARD.encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_the_standard() {
        // The example that the specification has.
        let key = key_of("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").unwrap();
        let signature = signature(&key, "msg_p5jXN8AQM9LWM0D4loKWxJek", 1_614_265_330, r#"{"test": 2432232314}"#);
        assert_eq!(signature, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
    }
}
