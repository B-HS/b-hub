use url::Url;

use crate::config::{ConfigError, optional};

/// The settings of this application. All of them are optional, so that only what needs a missing one is unavailable. The hub starts
/// without the application when one of them cannot be read.
#[derive(Default)]
pub struct LazyConfig {
    /// Where visitors find the application. Addresses are made with it, because requests can claim any host.
    pub public_url: Option<Url>,
    /// Signs the tokens of the installed applications. Those that the former server handed out only work with the same one.
    pub jwt_secret: Option<String>,
}

impl LazyConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            public_url: optional("LAZY_PUBLIC_URL")?,
            jwt_secret: optional("LAZY_JWT_SECRET")?,
        })
    }
}
