mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::RbmsConfig;
pub use error::answer;

#[derive(Clone)]
pub struct Rbms {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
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
