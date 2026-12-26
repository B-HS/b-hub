mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::LazyConfig;
pub use error::answer;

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
}
