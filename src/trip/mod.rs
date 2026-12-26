mod access;
mod ai;
mod change;
mod config;
mod content;
mod day;
mod detail;
mod developer_api;
mod error;
mod explore;
mod input;
mod kind;
mod lifecycle;
mod list;
mod mark;
mod member;
mod place;
mod profile;
mod record;
mod share;
mod template;
#[cfg(test)]
mod tests;
mod upload;
mod user_state;

use std::sync::Arc;

use sqlx::{MySql, MySqlConnection, MySqlPool, Transaction, query};

use crate::{services::Services, time::Timestamp, user_cleanup::UserCleanup};

pub use access::Level;
pub use ai::{Applied, Conversation, Decided, Decision, KeyStatus, Model, NewJob, NewKey, Provider, QueuedJob, RetriedJob};
#[cfg(test)]
pub use ai::{JobOutcome, testing::StandIn};
pub use change::{Change, Saved};
pub use config::TripConfig;
pub use content::EditedDay;
pub use day::SavedDay;
pub use detail::TripDetail;
pub use developer_api::{
    Action, ApiToken, Authorized, Conditions, DOCUMENT, IssuedToken, Mutation, NewToken, Rate, Scope, etag, fingerprint,
};
pub use error::{Result, TripError, answer};
pub use explore::{CardPage, Sort};
pub use input::{Checked, Fields, INVALID, Input, uuid};
pub use lifecycle::{NewTrip, TripId};
pub use list::Summary;
pub use mark::Likes;
pub use member::{Invitation, Invited, Members, read_assignable_role};
pub use share::{ShareRequest, ShareSettings};
pub use template::Template;
pub use user_state::UserState;

use ai::Assistant;

/// Where the application is unless the settings say otherwise.
const PUBLIC_URL: &str = "https://trip.gumyo.net";

#[derive(Clone)]
pub struct Trip {
    services: Services,
    /// The origin of the pages that belong to the application.
    origin: Arc<str>,
    assistant: Arc<Assistant>,
}

impl Trip {
    pub fn new(services: Services, config: TripConfig) -> Self {
        let origin = config
            .public_url
            .map_or_else(|| PUBLIC_URL.to_owned(), |url| url.origin().ascii_serialization());
        Self {
            services,
            origin: origin.into(),
            assistant: Assistant::new(config.encryption_key.as_deref()),
        }
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    fn database(&self) -> &MySqlPool {
        &self.services.database
    }

    /// Begins to read a state of the database that does not change until everything was read.
    async fn snapshot(&self) -> sqlx::Result<Transaction<'static, MySql>> {
        self.database()
            .begin_with("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
            .await
    }
}

/// Makes other changes to a trip wait. This comes before every other lock, so that no two transactions wait for each other.
async fn lock(connection: &mut MySqlConnection, trip_id: &str) -> Result<()> {
    query!("SELECT id FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
        .fetch_optional(connection)
        .await?
        .map(|_| ())
        .ok_or_else(TripError::trip_not_found)
}

/// Notes that the content of a trip has changed. Programs and proposals compare the revision before they save.
async fn touch(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<Timestamp> {
    let now = Timestamp::now();
    query!(
        "UPDATE trip_trip SET revision = revision + 1, updated_at = ? WHERE id = ?",
        now,
        trip_id
    )
    .execute(connection)
    .await?;
    Ok(now)
}

impl UserCleanup for Trip {}
