mod config;
mod error;

use std::sync::Arc;

use crate::{services::Services, user_cleanup::UserCleanup};

pub use config::IidxConfig;
pub use error::answer;

#[derive(Clone)]
#[allow(dead_code, reason = "the routes that use these are not written yet")]
pub struct Iidx {
    services: Services,
    config: Arc<IidxConfig>,
}

impl Iidx {
    pub fn new(services: Services, config: IidxConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
        }
    }
}

impl UserCleanup for Iidx {}
