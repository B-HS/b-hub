mod config;
mod error;

use std::sync::Arc;

use crate::services::Services;

pub use config::IidxConfig;
pub use error::answer;

#[derive(Clone)]
pub struct Iidx {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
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
