use std::{
    convert::Infallible,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use axum::{
    extract::Request,
    http::HeaderValue,
    middleware::Next,
    response::{IntoResponse, IntoResponseParts, Response, ResponseParts},
};
use chrono::TimeDelta;
use moka::sync::Cache;

use crate::{error::AppError, time::Timestamp};

const MAX_TRACKED_CLIENTS: u64 = 100_000;
const MINUTE: Duration = Duration::from_mins(1);
const DAY: Duration = Duration::from_hours(24);

/// The quotas of everything that is limited.
pub struct RateLimits {
    /// For addresses that anyone may open.
    pub public: RateLimiter,
    /// Pages show many badges at once, and GitHub asks for those of all its visitors.
    pub badges: RateLimiter,
    pub ai: RateLimiter,
    pub mail: RateLimiter,
    pub blog_search: RateLimiter,
    pub comments_per_minute: RateLimiter,
    pub comments_per_day: RateLimiter,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            public: RateLimiter::new(60, MINUTE),
            badges: RateLimiter::new(300, MINUTE),
            ai: RateLimiter::new(30, MINUTE),
            mail: RateLimiter::new(20, MINUTE),
            blog_search: RateLimiter::new(30, MINUTE),
            comments_per_minute: RateLimiter::new(5, MINUTE),
            comments_per_day: RateLimiter::new(50, DAY),
        }
    }
}

/// Counts the requests of each client in fixed windows of time.
pub struct RateLimiter {
    limit: u32,
    lifetime: TimeDelta,
    windows: Cache<String, Arc<Window>>,
}

struct Window {
    requests: AtomicU32,
    resets_at: Timestamp,
}

/// How much of its quota a client has used, including the current request.
#[derive(Clone, Copy, Debug)]
pub struct Usage {
    limit: u32,
    requests: u32,
    resets_at: Timestamp,
}

impl RateLimiter {
    fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            lifetime: TimeDelta::from_std(window).expect("windows are short"),
            windows: Cache::builder().max_capacity(MAX_TRACKED_CLIENTS).time_to_live(window).build(),
        }
    }

    pub fn count(&self, client: &str) -> Usage {
        let window = self.windows.get_with_by_ref(client, || {
            Arc::new(Window {
                requests: AtomicU32::new(0),
                resets_at: Timestamp::now() + self.lifetime,
            })
        });
        Usage {
            limit: self.limit,
            requests: window.requests.fetch_add(1, Ordering::Relaxed) + 1,
            resets_at: window.resets_at,
        }
    }
}

impl Usage {
    pub fn is_exceeded(&self) -> bool {
        self.requests > self.limit
    }

    /// Answers a request, unless its client has used up the quota.
    pub async fn enforce(self, request: Request, next: Next) -> Response {
        let response = if self.is_exceeded() {
            AppError::RateLimitExceeded.into_response()
        } else {
            next.run(request).await
        };
        (self, response).into_response()
    }
}

impl IntoResponseParts for Usage {
    type Error = Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Result<ResponseParts, Infallible> {
        let headers = [
            ("x-ratelimit-limit", i64::from(self.limit)),
            ("x-ratelimit-remaining", i64::from(self.limit.saturating_sub(self.requests))),
            ("x-ratelimit-reset", self.resets_at.millis()),
        ];
        for (name, value) in headers {
            parts.headers_mut().insert(name, HeaderValue::from(value));
        }
        Ok(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_every_client_on_its_own() {
        let limiter = RateLimiter::new(2, MINUTE);
        assert!(!limiter.count("a").is_exceeded());
        assert!(!limiter.count("a").is_exceeded());
        assert!(limiter.count("a").is_exceeded());
        assert!(!limiter.count("b").is_exceeded());
    }

    #[test]
    fn starts_over_when_the_window_ends() {
        let limiter = RateLimiter::new(1, Duration::from_millis(20));
        assert!(!limiter.count("a").is_exceeded());
        assert!(limiter.count("a").is_exceeded());
        std::thread::sleep(Duration::from_millis(40));
        assert!(!limiter.count("a").is_exceeded());
    }
}
