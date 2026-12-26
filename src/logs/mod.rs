mod alert;
mod device_key;
mod event;
mod purge;
mod request;

use std::sync::Arc;

use sqlx::MySqlPool;
use url::Url;

use alert::Alerter;
use request::WaitingRequests;

use crate::{background::Background, outbound::Outbound};

pub use device_key::DeviceKeySummary;
pub use event::{EventCount, EventFilter, EventGroup, LogEvent, NewLogEvent, Severity};
pub use purge::{Purge, PurgedEvents, PurgedRecords};
pub use request::{HourlyRequests, NewRequest};

/// Stores log events, the keys of the devices that send them, and the requests to the API.
#[derive(Clone)]
pub struct Logs {
    database: MySqlPool,
    background: Background,
    alerter: Option<Arc<Alerter>>,
    requests: Arc<WaitingRequests>,
}

impl Logs {
    pub fn new(database: MySqlPool, background: Background, outbound: Outbound, webhook: Option<Url>) -> Self {
        Self {
            database,
            background,
            alerter: webhook.map(|webhook| Arc::new(Alerter::new(webhook, outbound))),
            requests: Arc::default(),
        }
    }

    /// The same records through other connections, so that scheduled work does not use up those of requests.
    pub fn with_database(&self, database: MySqlPool) -> Self {
        Self { database, ..self.clone() }
    }
}
