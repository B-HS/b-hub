mod alert;
mod device_key;
mod event;
mod purge;

use std::sync::Arc;

use sqlx::MySqlPool;
use url::Url;

use alert::Alerter;

pub use device_key::DeviceKeySummary;
pub use event::{EventFilter, LogEvent, NewLogEvent, Severity};
pub use purge::{PurgedEvents, PurgedRecords};

/// Stores log events and the keys of the devices that send them.
#[derive(Clone)]
pub struct Logs {
    database: MySqlPool,
    alerter: Option<Arc<Alerter>>,
}

impl Logs {
    pub fn new(database: MySqlPool, webhook: Option<Url>) -> Self {
        Self {
            database,
            alerter: webhook.map(|webhook| Arc::new(Alerter::new(webhook))),
        }
    }
}
