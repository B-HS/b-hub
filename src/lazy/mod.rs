//! What the installed applications for setting up development environments keep in step between computers.

mod catalog;
mod config;
mod error;
mod profile;
mod sign_in;
mod token;
mod user;

use std::sync::Arc;

use crate::{
    error::{AppError, Result},
    services::Services,
    time::Timestamp,
};
use token::Claims;

pub use catalog::Catalog;
pub use config::LazyConfig;
pub use error::{Failure, answer};
pub use profile::{Profile, Replacement};
pub use sign_in::{SignInFailure, address_of_app};
pub use user::LazyUser;

#[derive(Clone)]
pub struct Lazy {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    config: Arc<LazyConfig>,
}

impl Lazy {
    pub fn new(services: Services, config: LazyConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
        }
    }

    /// Makes a token for the user with a number at GitHub.
    pub fn sign_token(&self, github_id: String, login: &str) -> Result<String> {
        let claims = Claims::new(github_id, login.to_owned(), Timestamp::now());
        Ok(token::sign(&claims, self.secret()?))
    }

    /// Without the key nobody can sign in, and nobody is signed in.
    pub fn secret(&self) -> Result<&str> {
        self.config.jwt_secret.as_deref().ok_or(AppError::ServiceNotConfigured)
    }
}
