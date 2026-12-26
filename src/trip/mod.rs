mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::TripConfig;
pub use error::answer;

#[derive(Clone)]
pub struct Trip {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    config: Arc<TripConfig>,
}

impl Trip {
    pub fn new(services: Services, config: TripConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
        }
    }
}
