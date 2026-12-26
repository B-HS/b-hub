use url::Url;

use crate::config::{ConfigError, optional};

/// The settings of this application. All of them are optional, so that only what needs a missing one is unavailable. The hub starts
/// without the application when one of them cannot be read.
#[derive(Debug, Default)]
pub struct LazyConfig {
    /// Where visitors find the application. Addresses are made with it, because requests can claim any host.
    pub public_url: Option<Url>,
}

impl LazyConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            public_url: optional("LAZY_PUBLIC_URL")?,
        })
    }
}
