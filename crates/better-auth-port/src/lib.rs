//! A Rust port of the parts of better-auth 1.7 that b-hub relies on.
//!
//! It stays compatible with the cookies and database rows of the original library,
//! so sessions survive switching between the two servers.

mod cookie;
mod session;

use sqlx::MySqlPool;

pub use session::{Session, SessionWithUser, User};

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("session lookup failed")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone)]
pub struct AuthConfig {
    pub secret: String,
    /// Cookies carry the `__Secure-` prefix when the server is reached over HTTPS.
    pub use_secure_cookies: bool,
}

#[derive(Clone)]
pub struct Auth {
    config: AuthConfig,
    pool: MySqlPool,
}

impl Auth {
    pub fn new(config: AuthConfig, pool: MySqlPool) -> Self {
        Self { config, pool }
    }
}
