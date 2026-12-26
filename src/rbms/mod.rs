mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::RbmsConfig;
pub use error::answer;

#[derive(Clone)]
#[allow(dead_code, reason = "the routes that use these are not written yet")]
pub struct Rbms {
    services: Services,
    config: Arc<RbmsConfig>,
}

impl Rbms {
    pub fn new(services: Services, config: RbmsConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
        }
    }
}
