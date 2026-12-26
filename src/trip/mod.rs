mod config;
mod error;

use std::sync::Arc;

use crate::{services::Services, user_cleanup::UserCleanup};

pub use config::TripConfig;
pub use error::answer;

#[derive(Clone)]
#[allow(dead_code, reason = "the routes that use these are not written yet")]
pub struct Trip {
    services: Services,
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

impl UserCleanup for Trip {}
