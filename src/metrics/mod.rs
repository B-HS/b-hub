mod archive;
mod device;
mod log;
mod token;

use sqlx::MySqlPool;

use crate::{background::Background, storage::Storage};

pub use device::Device;
pub use log::{LogFilter, LogRecord, Point, Report, SeriesQuery};
pub use token::{MetricsToken, NewMetricsToken, Scope, TokenSummary};

/// Collects what the monitoring agents report.
pub struct Metrics {
    database: MySqlPool,
    storage: Storage,
    background: Background,
}

impl Metrics {
    pub fn new(database: MySqlPool, storage: Storage, background: Background) -> Self {
        Self {
            database,
            storage,
            background,
        }
    }
}
