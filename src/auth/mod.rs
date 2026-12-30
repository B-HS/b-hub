//! A Rust port of the parts of better-auth 1.7 that b-hub relies on: social sign-in, sessions, linked accounts and the
//! administration of users.
//!
//! It stays compatible with the cookies, HTTP answers and database rows of the original library,
//! so sessions and unfinished sign-ins survive switching between the two servers.

mod account;
mod admin;
mod app;
mod config;
mod cookie;
mod error;
mod expired;
mod limiter;
mod oauth;
mod one_time;
mod origin;
mod provider;
mod random;
mod router;
mod session;
mod sso;
mod tokens;
mod user;

use std::sync::Arc;

use sqlx::MySqlPool;

pub use config::{AuthConfig, ProviderCredentials};
pub use cookie::HostCookie;
pub use error::AuthError;
pub use expired::{Expired, GRACE as EXPIRED_GRACE, count_expired, delete_expired};
pub use oauth::{SignIn, SignInRequest};
pub use origin::is_separate_site;
pub use provider::{ProviderId, merged_scopes};
pub use router::router;
pub use router::set_cookies;
pub use session::{Lookup, SESSION_LIFETIME, SESSION_LIFETIME_DELTA, SESSION_UPDATE_AGE, Session, SessionWithUser, is_fresh};
pub use sso::{Departure, HandedOver, INTERNAL_ERROR, Return, STATE_MISMATCH, SsoFailure, TOO_MANY_REQUESTS, redirect, with_error};
pub use user::User;

use crate::outbound::Outbound;
use limiter::Limiter;

#[derive(Clone)]
pub struct Auth {
    config: Arc<AuthConfig>,
    pool: MySqlPool,
    outbound: Outbound,
    limiter: Arc<Limiter>,
}

impl Auth {
    pub fn new(config: AuthConfig, pool: MySqlPool, outbound: Outbound) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            outbound,
            limiter: Arc::default(),
        }
    }

    /// The same as before, except for what is done before a user is deleted.
    #[cfg(test)]
    pub fn with_cleanups(self, user_cleanups: crate::user_cleanup::UserCleanups) -> Self {
        let config = AuthConfig {
            user_cleanups,
            ..AuthConfig::clone(&self.config)
        };
        Self::new(config, self.pool, self.outbound)
    }
}

#[cfg(test)]
pub mod tests;
