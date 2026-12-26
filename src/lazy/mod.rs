mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::LazyConfig;
pub use error::answer;

#[derive(Clone)]
#[allow(dead_code, reason = "the routes that use these are not written yet")]
pub struct Lazy {
    services: Services,
    config: Arc<LazyConfig>,
}

impl Lazy {
    pub fn new(services: Services, config: LazyConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
        }
    }
}
