use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use super::AuthError;

const WINDOW: Duration = Duration::from_secs(10);
const MAX_REQUESTS: u32 = 100;
const MAX_SIGN_INS: u32 = 3;
const SIGN_IN_PREFIX: &str = "/sign-in";
/// Each of these requests stores something. Those for all sites count together.
const MAX_HANDOVERS: u32 = 10;
const HANDOVER_PREFIX: &str = "/sso";
const APP_PREFIX: &str = "/app/";

/// Limits how often a client may call each endpoint.
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<(String, String), Usage>>);

struct Usage {
    count: u32,
    started_at: Instant,
}

impl Limiter {
    pub fn check(&self, client: &str, path: &str) -> Result<(), AuthError> {
        self.check_at(client, path, Instant::now())
    }

    fn check_at(&self, client: &str, path: &str, now: Instant) -> Result<(), AuthError> {
        let (path, limit) = if path.starts_with(SIGN_IN_PREFIX) {
            (path, MAX_SIGN_INS)
        } else if path.starts_with(HANDOVER_PREFIX) {
            (HANDOVER_PREFIX, MAX_HANDOVERS)
        } else if path.starts_with(APP_PREFIX) {
            (path, MAX_HANDOVERS)
        } else {
            (path, MAX_REQUESTS)
        };
        let mut clients = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        clients.retain(|_, usage| now.duration_since(usage.started_at) < WINDOW);

        let usage = clients
            .entry((client.to_owned(), path.to_owned()))
            .or_insert(Usage { count: 0, started_at: now });
        if usage.count >= limit {
            let remaining = WINDOW.saturating_sub(now.duration_since(usage.started_at));
            return Err(AuthError::TooManyRequests {
                retry_after_seconds: remaining.as_millis().div_ceil(1000).try_into().unwrap_or(WINDOW.as_secs()),
            });
        }
        usage.count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_sign_ins_per_client_and_window() {
        let limiter = Limiter::default();
        let now = Instant::now();
        for _ in 0..MAX_SIGN_INS {
            assert!(limiter.check_at("a", "/sign-in/social", now).is_ok());
        }
        assert!(matches!(
            limiter.check_at("a", "/sign-in/social", now),
            Err(AuthError::TooManyRequests { retry_after_seconds: 10 })
        ));
        assert!(limiter.check_at("b", "/sign-in/social", now).is_ok());
        assert!(limiter.check_at("a", "/get-session", now).is_ok());
        assert!(limiter.check_at("a", "/sign-in/social", now + WINDOW).is_ok());
    }

    #[test]
    fn counts_the_sites_together() {
        let limiter = Limiter::default();
        let now = Instant::now();
        for site in ["/sso/iidx", "/sso/rbms"].into_iter().cycle().take(MAX_HANDOVERS as usize) {
            assert!(limiter.check_at("a", site, now).is_ok());
        }
        assert!(limiter.check_at("a", "/sso/trip", now).is_err());
        assert!(limiter.check_at("b", "/sso/trip", now).is_ok());
    }
}
