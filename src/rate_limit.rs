use std::{
    collections::HashMap,
    convert::Infallible,
    hash::Hash,
    net::{IpAddr, Ipv6Addr},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use axum::{
    extract::Request,
    http::{HeaderValue, header::RETRY_AFTER},
    middleware::Next,
    response::{IntoResponse, IntoResponseParts, Response, ResponseParts},
};
use chrono::TimeDelta;
use moka::sync::Cache;
use strum::IntoEnumIterator;

use crate::{
    api_limit::DEFAULT_PER_MINUTE,
    error::AppError,
    extract::{ForwardedFor, Requester},
    time::Timestamp,
};

const MAX_TRACKED_CLIENTS: u64 = 100_000;
const MINUTE: Duration = Duration::from_mins(1);
const TEN_MINUTES: Duration = Duration::from_mins(10);
const DAY: Duration = Duration::from_hours(24);
const LIMIT_HEADER: &str = "x-ratelimit-limit";
const MILLIS_PER_SECOND: i64 = 1000;
/// The part of an IPv6 address that names the network.
const IPV6_NETWORK: u128 = u128::MAX << 64;

/// The quotas of everything that is limited.
pub struct RateLimits {
    /// For addresses that anyone may open.
    pub public: RateLimiter,
    /// Pages show many badges at once, and GitHub asks for those of all its visitors.
    pub badges: RateLimiter,
    pub ai: RateLimiter,
    pub mail: RateLimiter,
    /// For older messages, which clients ask for in one batch after the other.
    pub mail_history: RateLimiter,
    /// Clients send what they have changed all the time, but several changes at once.
    pub memo_changes: RateLimiter,
    /// Editors send what was written about once a second.
    pub memo_updates: RateLimiter,
    /// Published pages and their pictures. One server asks for all visitors.
    pub memo_public: RateLimiter,
    /// Answers to forms, which anybody may send.
    pub memo_forms: RateLimiter,
    /// Questions about memos, which cost whoever asks them something.
    pub memo_asks: RateLimiter,
    /// Apple only answers so many questions a month.
    pub memo_weather: RateLimiter,
    pub blog_search: RateLimiter,
    pub trender_search: RateLimiter,
    pub luck: RateLimiter,
    pub comments_per_minute: RateLimiter,
    pub comments_per_day: RateLimiter,
    /// For the programs of each user, whose limits differ.
    pub programs: RateLimiter,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            public: RateLimiter::new(60, MINUTE),
            badges: RateLimiter::new(300, MINUTE),
            ai: RateLimiter::new(30, MINUTE),
            mail: RateLimiter::new(20, MINUTE),
            mail_history: RateLimiter::new(120, MINUTE),
            memo_changes: RateLimiter::new(120, MINUTE),
            memo_updates: RateLimiter::new(300, MINUTE),
            memo_public: RateLimiter::new(600, MINUTE),
            memo_forms: RateLimiter::new(20, TEN_MINUTES),
            memo_asks: RateLimiter::new(20, MINUTE),
            memo_weather: RateLimiter::new(30, MINUTE),
            blog_search: RateLimiter::new(30, MINUTE),
            trender_search: RateLimiter::new(30, MINUTE),
            luck: RateLimiter::new(120, MINUTE),
            comments_per_minute: RateLimiter::new(5, MINUTE),
            comments_per_day: RateLimiter::new(50, DAY),
            programs: RateLimiter::new(DEFAULT_PER_MINUTE, MINUTE),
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

/// What the requests from an address are counted by. All IPv6 addresses of one network count as the same client.
pub fn client_key(address: &str) -> String {
    match address.parse::<IpAddr>().map(|address| address.to_canonical()) {
        Ok(IpAddr::V6(address)) => Ipv6Addr::from_bits(address.to_bits() & IPV6_NETWORK).to_string(),
        Ok(address) => address.to_string(),
        Err(_) => address.to_owned(),
    }
}

impl RateLimiter {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            lifetime: TimeDelta::from_std(window).expect("windows are short"),
            windows: Cache::builder().max_capacity(MAX_TRACKED_CLIENTS).time_to_live(window).build(),
        }
    }

    pub fn count(&self, client: &str) -> Usage {
        self.count_up_to(client, self.limit)
    }

    /// Counts a request of a client that has a limit of its own.
    pub fn count_up_to(&self, client: &str, limit: u32) -> Usage {
        let window = self.windows.get_with_by_ref(client, || {
            Arc::new(Window {
                requests: AtomicU32::new(0),
                resets_at: Timestamp::now() + self.lifetime,
            })
        });
        Usage {
            limit,
            requests: window.requests.fetch_add(1, Ordering::Relaxed) + 1,
            resets_at: window.resets_at,
        }
    }
}

impl RateLimiter {
    #[cfg(test)]
    pub fn forget(&self) {
        self.windows.invalidate_all();
    }

    /// Takes back what a request was counted for, as for a password that turned out to be right.
    pub fn give_back(&self, client: &str, usage: Usage) {
        // By now another window may have begun, which never counted the request.
        if let Some(window) = self.windows.get(client).filter(|window| window.resets_at == usage.resets_at) {
            window.requests.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// What an application counts together, with a quota for each.
pub trait Quota: Copy + Eq + Hash + IntoEnumIterator {
    /// Wrong passwords for an account.
    const WRONG_PASSWORD: Self;
    /// The same from a single address, which runs out long before the other one does.
    const WRONG_PASSWORD_OF_CLIENT: Self;

    /// How many requests are allowed in a window, and how long that is.
    fn quota(self) -> (u32, Duration);
}

/// The quotas of an application.
pub struct Quotas<Q>(HashMap<Q, RateLimiter>);

/// A password that counts as a wrong one until it turns out not to be. Requests that arrive together could not be told apart otherwise.
pub struct PasswordAttempt<'a, Q> {
    quotas: &'a Quotas<Q>,
    counted: Vec<(Q, String, Usage)>,
}

impl<Q: Quota> PasswordAttempt<'_, Q> {
    pub fn forget(self) {
        for (quota, key, usage) in self.counted {
            self.quotas.0[&quota].give_back(&key, usage);
        }
    }
}

impl<Q: Quota> Default for Quotas<Q> {
    fn default() -> Self {
        let limiters = Q::iter().map(|quota| {
            let (requests, window) = quota.quota();
            (quota, RateLimiter::new(requests, window))
        });
        Self(limiters.collect())
    }
}

impl<Q: Quota> Quotas<Q> {
    /// Counts something of whatever the key stands for. If it was too much, it returns how many seconds are left.
    pub fn use_up(&self, quota: Q, key: &str) -> Result<Usage, u64> {
        let usage = self.0[&quota].count(key);
        if usage.is_exceeded() {
            Err(usage.seconds_left(Timestamp::now()).unsigned_abs())
        } else {
            Ok(usage)
        }
    }

    /// Counts a password for an account before it is checked. If there were too many wrong ones, it returns how many seconds are left.
    pub fn use_up_password(&self, account: &str, client: &ForwardedFor) -> Result<PasswordAttempt<'_, Q>, u64> {
        let mut attempt = PasswordAttempt {
            quotas: self,
            counted: Vec::new(),
        };
        let of_client = format!("{account} {}", client_key(client.address()));
        for (quota, key) in [(Q::WRONG_PASSWORD_OF_CLIENT, of_client), (Q::WRONG_PASSWORD, account.to_owned())] {
            match self.use_up(quota, &key) {
                Ok(usage) => attempt.counted.push((quota, key, usage)),
                Err(seconds) => {
                    attempt.forget();
                    return Err(seconds);
                }
            }
        }
        Ok(attempt)
    }
}

impl Usage {
    pub fn is_exceeded(&self) -> bool {
        self.requests > self.limit
    }

    pub fn limit(&self) -> u32 {
        self.limit
    }

    pub fn remaining(&self) -> u32 {
        self.limit.saturating_sub(self.requests)
    }

    /// When counting begins anew.
    pub fn resets_at(&self) -> Timestamp {
        self.resets_at
    }

    /// Picks the quota that a client has to wait for the longest. If it has to wait for neither, that is the second one.
    pub fn stricter(self, other: Self) -> Self {
        if self.is_exceeded() && !(other.is_exceeded() && other.resets_at > self.resets_at) {
            self
        } else {
            other
        }
    }

    /// Answers a request, unless its client has used up the quota.
    pub async fn enforce(self, request: Request, next: Next) -> Response {
        if self.is_exceeded() {
            self.refusal(Timestamp::now())
        } else {
            (self, next.run(request).await).into_response()
        }
    }

    /// The same for a request that has shown already whom it is from, so that nobody has to look it up again.
    pub async fn enforce_for(self, requester: Requester, mut request: Request, next: Next) -> Response {
        request.extensions_mut().insert(requester);
        self.enforce(request, next).await
    }

    /// How long a client has to wait, in whole seconds that are never too short.
    pub fn seconds_left(&self, now: Timestamp) -> i64 {
        let remaining = (self.resets_at - now).num_milliseconds().max(1);
        remaining.saturating_add(MILLIS_PER_SECOND - 1) / MILLIS_PER_SECOND
    }

    /// Tells how much is left, unless the answer already tells it about a quota that is closer to the request.
    pub fn describe(self, response: Response) -> Response {
        if response.headers().contains_key(LIMIT_HEADER) {
            response
        } else {
            (self, response).into_response()
        }
    }

    pub fn refusal(self, now: Timestamp) -> Response {
        let retry_after = [(RETRY_AFTER, HeaderValue::from(self.seconds_left(now)))];
        (self, retry_after, AppError::RateLimitExceeded).into_response()
    }
}

impl IntoResponseParts for Usage {
    type Error = Infallible;

    fn into_response_parts(self, mut parts: ResponseParts) -> Result<ResponseParts, Infallible> {
        let headers = [
            (LIMIT_HEADER, i64::from(self.limit)),
            ("x-ratelimit-remaining", i64::from(self.remaining())),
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
    use axum::http::StatusCode;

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
    fn a_changed_limit_counts_what_was_sent_before() {
        let limiter = RateLimiter::new(2, MINUTE);
        assert!(!limiter.count_up_to("a", 3).is_exceeded());
        assert!(!limiter.count_up_to("a", 3).is_exceeded());
        assert!(limiter.count_up_to("a", 2).is_exceeded());
        assert!(!limiter.count_up_to("a", 4).is_exceeded());
    }

    #[test]
    fn only_counts_what_is_not_given_back() {
        let limiter = RateLimiter::new(1, Duration::from_millis(20));
        for _ in 0..3 {
            let usage = limiter.count("a");
            assert!(!usage.is_exceeded());
            limiter.give_back("a", usage);
        }
        let earlier = limiter.count("a");
        std::thread::sleep(Duration::from_millis(40));
        limiter.give_back("a", earlier);
        assert!(!limiter.count("a").is_exceeded());
        limiter.give_back("a", earlier);
        assert!(limiter.count("a").is_exceeded());
    }

    #[test]
    fn counts_the_addresses_of_a_network_together() {
        for (address, expected) in [
            ("203.0.113.1", "203.0.113.1"),
            ("::ffff:203.0.113.1", "203.0.113.1"),
            ("2001:db8:1:2:3:4:5:6", "2001:db8:1:2::"),
            ("2001:DB8:1:2::1", "2001:db8:1:2::"),
            ("2001:db8:1:3::1", "2001:db8:1:3::"),
            ("unknown", "unknown"),
            ("", ""),
        ] {
            assert_eq!(client_key(address), expected, "{address}");
        }
    }

    #[test]
    fn says_how_long_to_wait() {
        let now = Timestamp::now();
        let wait = |remaining: TimeDelta| {
            let usage = Usage {
                limit: 1,
                requests: 2,
                resets_at: now + remaining,
            };
            let response = usage.refusal(now);
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(response.headers()["x-ratelimit-remaining"], "0");
            response.headers()[RETRY_AFTER].to_str().unwrap().to_owned()
        };
        assert_eq!(wait(TimeDelta::milliseconds(59_001)), "60");
        assert_eq!(wait(TimeDelta::seconds(59)), "59");
        assert_eq!(wait(TimeDelta::days(1)), "86400");
        assert_eq!(wait(TimeDelta::zero()), "1");
        assert_eq!(wait(TimeDelta::seconds(-5)), "1");
    }

    #[test]
    fn makes_clients_wait_for_the_last_of_two_quotas() {
        let now = Timestamp::now();
        let usage = |limit, requests, seconds| Usage {
            limit,
            requests,
            resets_at: now + TimeDelta::seconds(seconds),
        };
        for (first, second, expected) in [
            (usage(5, 5, 60), usage(50, 50, 9000), 50),
            (usage(5, 6, 60), usage(50, 50, 9000), 5),
            (usage(5, 5, 60), usage(50, 51, 9000), 50),
            (usage(5, 6, 60), usage(50, 51, 9000), 50),
            (usage(5, 6, 60), usage(50, 51, 10), 5),
        ] {
            assert_eq!(first.stricter(second).limit, expected, "{first:?} {second:?}");
        }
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
