//! A Rust port of the parts of better-auth 1.7 that b-hub relies on: social sign-in, sessions, linked accounts and the
//! administration of users.
//!
//! It stays compatible with the cookies, HTTP answers and database rows of the original library,
//! so sessions and unfinished sign-ins survive switching between the two servers.

mod access;
mod account;
mod admin;
mod config;
mod cookie;
mod error;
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

use reqwest::{Method, RequestBuilder};
use sqlx::MySqlPool;
use url::Url;

pub use access::AccessControl;
pub use config::{AuthConfig, ProviderCredentials};
pub use error::AuthError;
pub use oauth::{SignIn, SignInRequest};
pub use provider::ProviderId;
pub use router::router;
pub use session::{Session, SessionWithUser};
pub use user::User;

use limiter::Limiter;

/// Starts a request to an identity provider. Lets the application decide how requests leave the server.
pub type RequestFactory = Arc<dyn Fn(Method, Url) -> RequestBuilder + Send + Sync>;

#[derive(Clone)]
pub struct Auth {
    config: Arc<AuthConfig>,
    pool: MySqlPool,
    request: RequestFactory,
    limiter: Arc<Limiter>,
}

impl Auth {
    pub fn new(config: AuthConfig, pool: MySqlPool, request: RequestFactory) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            request,
            limiter: Arc::default(),
        }
    }
}
