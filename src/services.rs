use sqlx::MySqlPool;

use crate::{ai::Keys, background::Background, logs::Logs, outbound::Outbound};

/// What the hub lends to an application. The database has connections of its own for it, which run out without troubling the others.
#[derive(Clone)]
pub struct Services {
    pub database: MySqlPool,
    pub background: Background,
    pub outbound: Outbound,
    pub logs: Logs,
    /// The keys of users for the services that answer questions.
    pub ai_keys: Keys,
}
