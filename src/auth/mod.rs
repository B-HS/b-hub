//! A Rust port of the parts of better-auth 1.7 that b-hub relies on: social sign-in, sessions, linked accounts and the
//! administration of users.
//!
//! It stays compatible with the cookies, HTTP answers and database rows of the original library,
//! so sessions and unfinished sign-ins survive switching between the two servers.

mod account;
mod admin;
mod config;
mod cookie;
mod error;
mod expired;
mod limiter;
mod oauth;
mod origin;
mod provider;
mod random;
mod router;
mod session;
mod tokens;
mod user;

use std::sync::Arc;

use sqlx::MySqlPool;

pub use config::{AuthConfig, ProviderCredentials};
pub use error::AuthError;
pub use expired::{count_expired, delete_expired};
pub use oauth::{SignIn, SignInRequest};
pub use provider::ProviderId;
pub use router::router;
pub use session::{Session, SessionWithUser};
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
}
