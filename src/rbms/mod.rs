//! The server of the rhythm game and of its pages. `docs/memory/rbms.md` tells which file is whose.

mod account;
pub mod ai;
#[allow(dead_code, reason = "the routes that use these are not written yet")]
mod analysis;
pub mod browse;
pub mod build;
pub mod chart;
mod config;
pub mod course;
pub mod dan;
pub mod dashboard;
mod error;
pub mod extract;
pub mod folder;
pub mod limits;
mod number;
mod origin;
mod player;
pub mod rating;
pub mod replay;
mod response;
pub mod rival;
pub mod room;
pub mod score;
pub mod setting;
mod site;
#[allow(dead_code, unused_imports, reason = "the routes that use this are not written yet")]
mod synthesis;
mod table;
#[cfg(test)]
pub mod testing;
mod ticket;
pub mod trace;
mod training;

use std::sync::Arc;

use ai::Ai;
use browse::leaderboard::Leaderboard;
use limits::Limits;
use rating::Ratings;
use room::Room;
use serde::Serialize;
use sqlx::MySqlPool;
use table::Tables;

use crate::{services::Services, token::generate_short};

pub use account::{Account, Accounts, Caller, IssuedToken, LinkedAccount, NewAccount, Verified, bearer_token, change_account_link, input};
pub use config::RbmsConfig;
pub use course::{award_dans_again, store_bundled_courses};
#[allow(unused_imports, reason = "the routes that name a field themselves are not written yet")]
pub use error::{Code, RbmsError, Result, answer};
pub use origin::{address, check_origin, require_json, require_own_page};
pub use player::PlayerProfile;
pub use response::Paged;
pub use table::{RefreshOptions, TableInput, TableRecords, TableSummary, copy_large_changes};
pub use ticket::{Ticket, TicketSigner, Unavailable};

const SERVER_NAME: &str = "rbms-ir";
const SERVER_VERSION: &str = "0.1.0";
const IR_COMPAT: &str = "superset-1";
const API_VERSION: u32 = 1;
/// The random part of a new id, which fits into the columns together with a prefix.
const ID_LENGTH: usize = 30;

#[derive(Clone)]
pub struct Rbms {
    services: Services,
    pub config: Arc<RbmsConfig>,
    pub limits: Arc<Limits>,
    pub room: Arc<Room>,
    pub accounts: Accounts,
    pub ai: Ai,
    /// Or why nobody gets tickets into the match server.
    pub tickets: Arc<Result<TicketSigner, Unavailable>>,
    tables: Tables,
    ratings: Ratings,
    leaderboard: Leaderboard,
}

/// What the game asks for every few seconds to find out whether the server is there.
#[derive(Serialize)]
pub struct ServerInfo {
    name: &'static str,
    version: String,
    ir_compat: &'static str,
    capabilities: Capabilities,
}

/// What the game only tries when the server lists it.
#[derive(Serialize)]
struct Capabilities {
    ranking: bool,
    player_best: bool,
    rivals: bool,
    courses: bool,
    replays: bool,
    tables: bool,
    settings_sync: bool,
    folders: bool,
    accounts: bool,
    lr2ir_compat: bool,
    traces: bool,
    online_match: bool,
}

#[derive(Serialize)]
pub struct VersionInfo {
    api_version: u32,
    server: String,
    commit: Option<String>,
}

impl Rbms {
    pub fn new(services: Services, config: RbmsConfig) -> Self {
        let limits = Arc::<Limits>::default();
        let tickets = TicketSigner::new(&config);
        if let Err(Unavailable::MatchServerInvalid) = tickets {
            tracing::warn!("the settings of the match server cannot be used");
        }
        Self {
            accounts: Accounts::new(services.database.clone(), limits.clone()),
            ai: Ai::new(&services, &config),
            tickets: Arc::new(tickets),
            services,
            config: Arc::new(config),
            limits,
            room: Arc::default(),
            tables: Tables::default(),
            ratings: Ratings::default(),
            leaderboard: Leaderboard::default(),
        }
    }

    /// The same application with other connections, such as those for work that takes longer than requests may.
    pub fn with_database(&self, database: MySqlPool) -> Self {
        let mut other = self.clone();
        other.services.database = database;
        other
    }

    pub fn info(&self) -> ServerInfo {
        ServerInfo {
            name: SERVER_NAME,
            version: self.version(),
            ir_compat: IR_COMPAT,
            capabilities: Capabilities {
                ranking: true,
                player_best: true,
                rivals: true,
                courses: true,
                replays: true,
                tables: true,
                settings_sync: true,
                folders: true,
                accounts: true,
                lr2ir_compat: false,
                traces: true,
                online_match: self.tickets.is_ok(),
            },
        }
    }

    pub fn version_info(&self) -> VersionInfo {
        VersionInfo {
            api_version: API_VERSION,
            server: self.version(),
            commit: self.config.rules_version.clone(),
        }
    }

    fn version(&self) -> String {
        self.config.server_version.clone().unwrap_or_else(|| SERVER_VERSION.to_owned())
    }
}

/// Creates an id whose prefix tells what it belongs to, such as `sc_` for a score.
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}{:.ID_LENGTH$}", generate_short())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_ids_like_the_original() {
        let id = new_id("tk_");
        assert_eq!(id.len(), 33);
        assert!(id.starts_with("tk_") && id[3..].bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(id, new_id("tk_"));
    }
}
