mod access;
mod ai;
mod block;
mod board;
mod change;
mod cleanup;
mod comment;
mod config;
mod content;
mod day;
mod detail;
mod developer_api;
mod error;
mod explore;
mod home;
mod input;
mod invite;
mod kind;
mod lifecycle;
mod list;
mod mark;
mod member;
mod page;
mod picture;
mod place;
mod point;
mod post;
mod profile;
mod purge;
mod record;
mod report;
mod share;
mod site;
mod template;
#[cfg(test)]
mod tests;
mod upload;
mod user_state;
mod welcome;

use std::sync::Arc;

use sqlx::{MySql, MySqlConnection, MySqlPool, Transaction, query};
use tokio::sync::Mutex;

use crate::{services::Services, time::Timestamp, visits::Visits};

pub use access::Level;
pub use ai::{Applied, Conversation, Decided, Decision, KeyStatus, Model, NewJob, NewKey, Provider, QueuedJob, RetriedJob};
#[cfg(test)]
pub use ai::{JobOutcome, testing::StandIn};
pub use board::{Board, ListedBoard};
pub use change::{Change, Saved};
pub use comment::{Comment, CommentId, CommentPlace, CommentText, NewComment};
pub use config::TripConfig;
pub use content::EditedDay;
pub use day::SavedDay;
pub use detail::TripDetail;
pub use developer_api::{
    Action, ApiToken, Authorized, Conditions, DOCUMENT, IssuedToken, Mutation, NewToken, Scope, count_expired_keys, etag, fingerprint,
    remove_expired_keys,
};
pub use error::{Result, TripError, answer};
pub use explore::{Among, CardPage, Sort};
pub use home::{Home, Sitemap};
pub use input::{Checked, Fields, INVALID, Input, uuid};
pub use lifecycle::{NewTrip, TripId};
pub use list::Summary;
pub use mark::Likes;
pub use member::{Invitation, Invited, Members, read_assignable_role};
pub use page::{PAGE_SIZE, Paged};
#[cfg(test)]
pub use picture::PictureStorageConfig;
pub use picture::{EMPTY, MAX_PICTURE_BYTES, NewPicture, SavedPicture, TOO_LARGE};
pub use post::{NewPost, PostContent, PostDetail, PostFilter, PostItem, PostPlace, RemovedPost};
pub use profile::{Author, ProfileSettings, ProfileUpdate, PublicProfile, read_username};
pub use record::comparable;
pub use report::{AppliedReport, HandledReport, NewReport, Report, ReportId, ReportState};
pub use share::{ShareRequest, ShareSettings};
pub use template::Template;
pub use user_state::UserState;
pub use welcome::{Consent, PRIVACY_VERSION, TERMS_VERSION, Welcomed};

use ai::Assistant;
use developer_api::ProgramLimits;
use picture::PictureStorage;

#[derive(Clone)]
pub struct Trip {
    services: Services,
    /// Missing when nobody can upload anything.
    pictures: Option<Arc<PictureStorage>>,
    deletes_pictures: bool,
    /// The connections for work that nobody waits for.
    jobs: MySqlPool,
    /// Held while a picture is deleted, which keeps a connection until the storage answers. So that is one connection at most.
    deleting: Arc<Mutex<()>>,
    assistant: Arc<Assistant>,
    programs: Arc<ProgramLimits>,
    visits: Visits,
}

impl Trip {
    pub fn new(services: Services, jobs: MySqlPool, config: TripConfig) -> Self {
        let pictures = config
            .pictures
            .map(|pictures| Arc::new(PictureStorage::new(*pictures, services.outbound.clone())));
        Self {
            services,
            pictures,
            deletes_pictures: config.deletes_pictures,
            jobs,
            deleting: Arc::default(),
            assistant: Assistant::new(config.encryption_key.as_deref()),
            programs: Arc::default(),
            visits: Visits::default(),
        }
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
