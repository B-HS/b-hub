use std::{sync::LazyLock, time::Duration};

use axum::http::{HeaderMap, HeaderName, header::RETRY_AFTER};
use chrono::DateTime;
use regex::{Captures, Regex};
use reqwest::{RequestBuilder, header::CONTENT_TYPE};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{Answer, Failure, FailureKind, Shape, Tokens};
use crate::{
    javascript::{json, text},
    time::Timestamp,
};

const MAX_REQUEST_ID_LENGTH: usize = 128;
const MAX_ERROR_TYPE_LENGTH: usize = 64;
const MAX_WAIT_SECONDS: u64 = 86_400;
const MILLISECONDS_PER_SECOND: i64 = 1000;
const MODEL_NOT_FOUND: [&str; 2] = ["not_found_error", "model_not_found"];

/// Every escape in a JSON text. One that is half of a character without the other half is captured.
static ESCAPES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\\(?:u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}|(u[dD][89a-fA-F][0-9a-fA-F]{2})|.)")
        .expect("the expression is valid")
});
static REQUEST_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._:-]+$").expect("the expression is valid"));
static ERROR_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._-]+$").expect("the expression is valid"));

/// An answer of a service before anybody looked into it.
pub struct Reply {
    status: u16,
    request_id: Option<String>,
    retry_after_seconds: Option<u64>,
    /// Missing if this is no JSON.
    body: Option<Value>,
}

/// Sends a request and reads the answer. Why that failed is not told, because the reason may have the address or a header in it.
/// Requests are not redirected, so that a key never gets to another server.
async fn send(request: RequestBuilder, timeout: Duration, request_id: Option<HeaderName>) -> Option<Reply> {
    let response = request.timeout(timeout).send().await.ok()?;
    let status = response.status();
    if status.is_redirection() {
        return None;
    }
    let read = |name: HeaderName| header(response.headers(), &name).map(str::to_owned);
    let (request_id, wait) = (request_id.and_then(read), read(RETRY_AFTER));
    let body = response.bytes().await.ok()?;
    let body = String::from_utf8_lossy(&body);
    Some(Reply {
        status: status.as_u16(),
        request_id: request_id.and_then(|id| token(&id, &REQUEST_ID, MAX_REQUEST_ID_LENGTH)),
        retry_after_seconds: wait.and_then(|wait| parse_wait(&wait, Timestamp::now())),
        body: read_json(body.trim_start_matches('\u{feff}')),
    })
}

/// Reads JSON that a service or a model wrote. Half of a character is no reason to lose all the rest, but there is no way to keep it.
pub fn read_json(text: &str) -> Option<Value> {
    let whole = ESCAPES.replace_all(text, |escape: &Captures<'_>| match escape.get(1) {
        Some(_) => r"\ufffd".to_owned(),
        None => escape[0].to_owned(),
    });
    serde_json::from_str(&whole).ok()
}

fn header<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// Sends a request, and finds out what went wrong unless it succeeded.
pub async fn call(
    request: RequestBuilder,
    timeout: Duration,
    request_id: Option<HeaderName>,
    describe: fn(&Reply) -> Failure,
) -> Result<Reply, Failure> {
    let reply = send(request, timeout, request_id).await.ok_or(FailureKind::Unavailable)?;
    if (200..300).contains(&reply.status) {
        Ok(reply)
    } else {
        Err(describe(&reply))
    }
}

/// Adds a body that is written like the original server does.
pub fn with_json(request: RequestBuilder, body: &Value) -> RequestBuilder {
    request.header(CONTENT_TYPE, "application/json").body(json::to_string(body))
}

impl Reply {
    pub fn status(&self) -> u16 {
        self.status
    }

    /// Reads the parts of the body that somebody needs. Of several values with the same name the last one counts.
    pub fn read<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_value(self.body.clone()?).ok()
    }

    pub fn failure(&self, kind: FailureKind) -> Failure {
        Failure {
            request_id: self.request_id.clone(),
            http_status: Some(self.status),
            ..kind.into()
        }
    }

    /// Describes an answer that was no success. Some services only tell in the body that there is no money left.
    pub fn refusal(&self, error_type: Option<&str>, is_out_of_quota: bool) -> Failure {
        let error_type = error_type.and_then(|name| token(name, &ERROR_TYPE, MAX_ERROR_TYPE_LENGTH));
        Failure {
            retry_after_seconds: self.retry_after_seconds,
            provider_error_type: error_type.clone(),
            ..self.failure(classify(self.status, error_type.as_deref(), is_out_of_quota))
        }
    }

    /// Reads what a model wrote. Whatever a service promises, only an answer in the right form counts.
    pub fn answer(&self, shape: &Shape, written: Option<Value>, tokens: Tokens) -> Answer {
        let output = written.and_then(|value| shape.read(value));
        Answer {
            output: output.ok_or_else(|| self.failure(FailureKind::InvalidOutput)),
            tokens: Some(tokens),
        }
    }

    /// A failure that cost tokens.
    pub fn failed_answer(&self, kind: FailureKind, tokens: Tokens) -> Answer {
        Answer {
            output: Err(self.failure(kind)),
            tokens: Some(tokens),
        }
    }
}

fn classify(status: u16, error_type: Option<&str>, is_out_of_quota: bool) -> FailureKind {
    match status {
        401 => FailureKind::InvalidKey,
        403 => FailureKind::Forbidden,
        402 => FailureKind::Quota,
        400 | 429 if is_out_of_quota => FailureKind::Quota,
        429 => FailureKind::RateLimited,
        404 => FailureKind::ModelUnavailable,
        _ if error_type.is_some_and(|name| MODEL_NOT_FOUND.contains(&name)) => FailureKind::ModelUnavailable,
        408 | 500.. => FailureKind::Unavailable,
        _ => FailureKind::BadRequest,
    }
}

/// Keeps what looks like a name. Anything else could be a part of the request.
fn token(value: &str, pattern: &Regex, max_length: usize) -> Option<String> {
    let value = text::trim(value);
    (value.len() <= max_length && pattern.is_match(value)).then(|| value.to_owned())
}

/// Reads how long to wait, which is told in seconds or as a time.
fn parse_wait(value: &str, now: Timestamp) -> Option<u64> {
    let value = text::trim(value);
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        // More digits than a number can have are no number in the original.
        let is_finite = value.parse::<f64>().is_ok_and(f64::is_finite);
        return is_finite.then(|| value.parse().unwrap_or(MAX_WAIT_SECONDS).min(MAX_WAIT_SECONDS));
    }
    let then = DateTime::parse_from_rfc2822(value)
        .or_else(|_| DateTime::parse_from_rfc3339(value))
        .ok()?;
    let milliseconds = then.timestamp_millis() - now.millis();
    let seconds = milliseconds.div_euclid(MILLISECONDS_PER_SECOND) + i64::from(milliseconds.rem_euclid(MILLISECONDS_PER_SECOND) > 0);
    Some(u64::try_from(seconds).unwrap_or_default().min(MAX_WAIT_SECONDS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn reads_how_long_to_wait_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-retry-after.json")) {
            let now = Timestamp::from_millis(input["now"].as_i64().unwrap()).unwrap();
            assert_eq!(output.as_u64(), parse_wait(input["value"].as_str().unwrap(), now), "{input}");
        }
        let now = Timestamp::from_millis(1).unwrap();
        assert_eq!(parse_wait("Thu, 01 Jan 1970 00:00:02 GMT", now), Some(2));
    }

    #[test]
    fn replaces_only_half_characters() {
        for (text, expected) in [
            (r#""\ud83d\ude00 \n \u00e9""#, "😀 \n é"),
            (r#""a\ud83db""#, "a\u{fffd}b"),
            (r#""\uDE00\uD83D""#, "\u{fffd}\u{fffd}"),
            (r#""\ud83d\ud83d\ude00""#, "\u{fffd}😀"),
            (r#""\ud83d\n""#, "\u{fffd}\n"),
            (r#""\\ud83d""#, r"\ud83d"),
        ] {
            assert_eq!(read_json(text), Some(expected.into()), "{text}");
        }
        for text in ["", r#""\ud83""#, r#""\ud83d"#, "{"] {
            assert_eq!(read_json(text), None, "{text}");
        }
    }

    #[test]
    fn keeps_only_names() {
        for value in ["", "has space", "semi;colon", "two\nlines", &"a".repeat(MAX_REQUEST_ID_LENGTH + 1)] {
            assert_eq!(token(value, &REQUEST_ID, MAX_REQUEST_ID_LENGTH), None, "{value}");
        }
        assert_eq!(token(" req_1:2 ", &REQUEST_ID, MAX_REQUEST_ID_LENGTH).as_deref(), Some("req_1:2"));
        assert_eq!(token("a:b", &ERROR_TYPE, MAX_ERROR_TYPE_LENGTH), None);
        let longest = "a".repeat(MAX_REQUEST_ID_LENGTH);
        assert_eq!(token(&longest, &REQUEST_ID, MAX_REQUEST_ID_LENGTH), Some(longest));
    }
}
