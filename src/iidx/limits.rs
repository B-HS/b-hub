//! How often somebody may ask for something that costs much or that others could be harmed with.

use std::{collections::HashMap, time::Duration};

use strum::{EnumIter, IntoEnumIterator};

use super::error::{IidxError, Result};
use crate::{
    extract::ForwardedFor,
    rate_limit::{RateLimiter, Usage, client_key},
    time::Timestamp,
};

const TEN_SECONDS: Duration = Duration::from_secs(10);
const MINUTE: Duration = Duration::from_mins(1);
const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

/// What is counted together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, EnumIter)]
pub enum Limit {
    // For each address.
    /// Signing in and linking an account.
    SignIn,
    SignUp,
    /// Creating accounts, each of which takes the time of a password.
    NewAccount,
    /// Looking up and ending a session. They count apart, with their name in the key.
    Session,

    // For each user of the hub.
    ChangeAccount,

    // For each account.
    WrongPassword,
    /// The same from a single address, which runs out long before the other one does. The key also has the address.
    WrongPasswordOfClient,
}

impl Limit {
    const fn quota(self) -> (u32, Duration) {
        match self {
            Self::SignIn | Self::SignUp => (3, TEN_SECONDS),
            Self::NewAccount => (10, DAY),
            Self::Session => (100, TEN_SECONDS),
            Self::ChangeAccount => (5, MINUTE),
            Self::WrongPassword => (200, HOUR),
            Self::WrongPasswordOfClient => (20, HOUR),
        }
    }
}

pub struct Limits(HashMap<Limit, RateLimiter>);

/// A password that counts as a wrong one until it turns out not to be. Requests that arrive together could not be told apart otherwise.
pub struct PasswordAttempt<'a> {
    limits: &'a Limits,
    counted: Vec<(Limit, String, Usage)>,
}

impl PasswordAttempt<'_> {
    pub fn forget(self) {
        for (limit, key, usage) in self.counted {
            self.limits.0[&limit].give_back(&key, usage);
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        let limiters = Limit::iter().map(|limit| {
            let (requests, window) = limit.quota();
            (limit, RateLimiter::new(requests, window))
        });
        Self(limiters.collect())
    }
}

impl Limits {
    /// Counts something of whatever the key stands for. If it was too much, it returns how many seconds are left.
    fn use_up(&self, limit: Limit, key: &str) -> Result<Usage, u64> {
        let usage = self.0[&limit].count(key);
        if usage.is_exceeded() {
            Err(usage.seconds_left(Timestamp::now()).unsigned_abs())
        } else {
            Ok(usage)
        }
    }

    pub fn count(&self, limit: Limit, key: &str) -> Result<()> {
        self.use_up(limit, key).map(drop).map_err(IidxError::RateLimited)
    }

    /// Counts a request by the address that it came from.
    pub fn count_client(&self, limit: Limit, client: &ForwardedFor) -> Result<()> {
        self.count(limit, &client_key(client.address()))
    }

    /// Counts a request about a session. The servers of the pages ask without naming a visitor, and would share the quota of one.
    pub fn count_session(&self, action: &str, client: &ForwardedFor) -> Result<()> {
        if client.0.is_none() {
            return Ok(());
        }
        self.count(Limit::Session, &format!("{action} {}", client_key(client.address())))
    }

    /// Counts a password for an account before it is checked, and refuses it if there were too many wrong ones.
    pub fn count_password(&self, account: &str, client: &ForwardedFor) -> Result<PasswordAttempt<'_>> {
        let mut attempt = PasswordAttempt {
            limits: self,
            counted: Vec::new(),
        };
        let of_client = format!("{account} {}", client_key(client.address()));
        for (limit, key) in [
            (Limit::WrongPasswordOfClient, of_client),
            (Limit::WrongPassword, account.to_owned()),
        ] {
            match self.use_up(limit, &key) {
                Ok(usage) => attempt.counted.push((limit, key, usage)),
                Err(seconds) => {
                    attempt.forget();
                    return Err(IidxError::TooManyAttempts(seconds));
                }
            }
        }
        Ok(attempt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(address: &str) -> ForwardedFor {
        ForwardedFor(Some(address.to_owned()))
    }

    #[test]
    fn a_single_address_cannot_use_up_the_attempts_for_an_account() {
        let limits = Limits::default();
        let attempts = |address: &str, number: u32| {
            (0..number)
                .filter(|_| limits.count_password("owner", &client(address)).is_ok())
                .count()
        };
        for _ in 0..30 {
            limits.count_password("owner", &client("203.0.113.1")).ok().unwrap().forget();
        }
        // All addresses of a network are the same client.
        assert_eq!(attempts("2001:db8:1:2::1", 15), 15);
        assert_eq!(attempts("2001:db8:1:2::2", 15), 5);
        for number in 1..=9 {
            assert_eq!(attempts(&format!("203.0.113.{number}"), 25), 20, "{number}");
        }
        assert_eq!(attempts("203.0.113.10", 1), 0);
        assert!(limits.count_password("other", &client("203.0.113.10")).is_ok());
    }

    #[test]
    fn counts_what_asks_about_sessions_apart() {
        let limits = Limits::default();
        let visitor = client("203.0.113.1");
        let allowed = |action: &str, client: &ForwardedFor| (0..150).filter(|_| limits.count_session(action, client).is_ok()).count();
        assert_eq!(allowed("get-session", &visitor), 100);
        assert_eq!(allowed("sign-out", &visitor), 100);
        assert_eq!(allowed("get-session", &ForwardedFor(None)), 150);
    }
}
