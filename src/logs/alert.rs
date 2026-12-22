use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde_json::json;
use url::Url;

use super::NewLogEvent;
use crate::outbound::Outbound;

const WINDOW: Duration = Duration::from_secs(60);
const MAX_ALERTS_PER_WINDOW: usize = 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONTENT_LENGTH: usize = 1900;

/// Reports severe events to Discord, at most once a minute for each kind.
pub struct Alerter {
    webhook: Url,
    outbound: Outbound,
    sent: Mutex<HashMap<(String, String), Instant>>,
}

impl Alerter {
    pub fn new(webhook: Url, outbound: Outbound) -> Self {
        Self {
            webhook,
            outbound,
            sent: Mutex::default(),
        }
    }

    pub async fn send(&self, event: &NewLogEvent) {
        if !self.reserve(event, Instant::now()) {
            return;
        }
        let body = json!({ "content": content(event), "allowed_mentions": { "parse": [] } });
        let request = self.outbound.post(self.webhook.clone()).timeout(REQUEST_TIMEOUT).json(&body);
        if let Err(error) = request.send().await.and_then(reqwest::Response::error_for_status) {
            tracing::warn!(error = %error.without_url(), "failed to send an alert");
        }
    }

    fn reserve(&self, event: &NewLogEvent, now: Instant) -> bool {
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.retain(|_, sent_at| now.duration_since(*sent_at) < WINDOW);
        let kind = (event.service.clone(), event.error_code.clone());
        if sent.len() >= MAX_ALERTS_PER_WINDOW || sent.contains_key(&kind) {
            return false;
        }
        sent.insert(kind, now);
        true
    }
}

fn content(event: &NewLogEvent) -> String {
    let device = event.device_id.as_ref().map_or(String::new(), |id| format!(", device `{id}`"));
    let description = event.error_description.as_ref().map_or(String::new(), |text| format!("\n{text}"));
    format!(
        "**{}** `{}` (severity {}{device}){description}",
        event.service, event.error_code, event.severity
    )
    .chars()
    .take(MAX_CONTENT_LENGTH)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(code: &str) -> NewLogEvent {
        NewLogEvent {
            service: "b-hub-mail".to_owned(),
            error_code: code.to_owned(),
            ..NewLogEvent::default()
        }
    }

    #[tokio::test]
    async fn limits_repeated_and_total_alerts() {
        let alerter = Alerter::new("https://example.test".parse().unwrap(), Outbound::new(None));
        let now = Instant::now();
        assert!(alerter.reserve(&event("A"), now));
        assert!(!alerter.reserve(&event("A"), now + WINDOW / 2));
        assert!(alerter.reserve(&event("A"), now + WINDOW));

        let accepted = (0..MAX_ALERTS_PER_WINDOW * 2)
            .filter(|index| alerter.reserve(&event(&index.to_string()), now + WINDOW))
            .count();
        assert_eq!(accepted, MAX_ALERTS_PER_WINDOW - 1);
    }
}
