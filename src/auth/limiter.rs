use std::time::Duration;

use super::AuthError;
use crate::{rate_limit::RateLimiter, time::Timestamp};

const WINDOW: Duration = Duration::from_secs(10);
const MAX_REQUESTS: u32 = 100;
const MAX_SIGN_INS: u32 = 3;
const SIGN_IN_PREFIX: &str = "/sign-in";
/// Each of these requests stores something. Those for all sites count together.
const MAX_HANDOVERS: u32 = 10;
const HANDOVER_PREFIX: &str = "/sso";
const APP_PREFIX: &str = "/app/";

/// Limits how often a client may call each endpoint.
pub struct Limiter(RateLimiter);

impl Default for Limiter {
    fn default() -> Self {
        Self(RateLimiter::new(MAX_REQUESTS, WINDOW))
    }
}

impl Limiter {
    pub fn check(&self, client: &str, path: &str) -> Result<(), AuthError> {
        let (path, limit) = if path.starts_with(SIGN_IN_PREFIX) {
            (path, MAX_SIGN_INS)
        } else if path.starts_with(HANDOVER_PREFIX) {
            (HANDOVER_PREFIX, MAX_HANDOVERS)
        } else if path.starts_with(APP_PREFIX) {
            (path, MAX_HANDOVERS)
        } else {
            (path, MAX_REQUESTS)
        };
        let usage = self.0.count_up_to(&format!("{client} {path}"), limit);
        if usage.is_exceeded() {
            return Err(AuthError::TooManyRequests {
                retry_after_seconds: usage.seconds_left(Timestamp::now()).unsigned_abs(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_sign_ins_per_client() {
        let limiter = Limiter::default();
        for _ in 0..MAX_SIGN_INS {
            assert!(limiter.check("a", "/sign-in/social").is_ok());
        }
        assert!(matches!(
            limiter.check("a", "/sign-in/social"),
            Err(AuthError::TooManyRequests {
                retry_after_seconds: 1..=10
            })
        ));
        assert!(limiter.check("b", "/sign-in/social").is_ok());
        assert!(limiter.check("a", "/get-session").is_ok());
    }

    #[test]
    fn counts_the_sites_together() {
        let limiter = Limiter::default();
        for site in ["/sso/iidx", "/sso/rbms"].into_iter().cycle().take(MAX_HANDOVERS as usize) {
            assert!(limiter.check("a", site).is_ok());
        }
        assert!(limiter.check("a", "/sso/trip").is_err());
        assert!(limiter.check("b", "/sso/trip").is_ok());
    }
}
