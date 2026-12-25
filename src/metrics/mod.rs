mod archive;
mod device;
mod log;
mod token;

use mongodb::{Client, Collection, options::ClientOptions};
use sqlx::MySqlPool;
use std::time::Duration;

use crate::{background::Background, storage::Storage};

pub use archive::Archived;
pub use device::Device;
pub use log::{LogFilter, LogRecord, Point, Report, SeriesQuery};
pub use token::{MetricsToken, NewMetricsToken, Scope, TokenSummary};

use device::DeviceDocument;
use log::LogDocument;

const DATABASE: &str = "metrics";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_CONNECTIONS: u32 = 5;

/// Collects what the monitoring agents report. Tokens live in MySQL, reports in MongoDB.
pub struct Metrics {
    database: MySqlPool,
    logs: Collection<LogDocument>,
    devices: Collection<DeviceDocument>,
    storage: Storage,
    background: Background,
}

impl Metrics {
    pub async fn connect(uri: &str, database: MySqlPool, storage: Storage, background: Background) -> mongodb::error::Result<Self> {
        let mut options = ClientOptions::parse(uri).await?;
        options.connect_timeout.get_or_insert(CONNECT_TIMEOUT);
        options.server_selection_timeout.get_or_insert(CONNECT_TIMEOUT);
        options.max_pool_size = Some(MAX_CONNECTIONS);
        let metrics = Client::with_options(options)?.database(DATABASE);
        Ok(Self {
            database,
            logs: metrics.collection("metrics_logs"),
            devices: metrics.collection("metrics_devices"),
            storage,
            background,
        })
    }
}
