//! The server of the site for records of beatmania IIDX. `docs/memory/iidx.md` tells how accounts and guards work.

mod account;
mod block;
mod board;
mod catalog;
mod chart_title;
mod config;
mod error;
pub mod extract;
mod file;
mod import;
pub mod limits;
mod page;
mod preference;
mod profile;
mod record;
pub mod sign_in;
mod site;
mod sitemap;
#[cfg(test)]
pub mod testing;
mod text;

use std::sync::Arc;

use tokio::sync::Semaphore;

use self::{catalog::Syncing, limits::Limits};
use crate::{services::Services, storage::Storage};

pub use account::{Account, Accounts, LinkedAccount, Verified, input, manage_accounts};
pub use block::BlockList;
pub use board::{Activity, Comment, CommentList, Edit, MAX_POST_BYTES, NewComment, NewPost, Post, PostList, check_id};
pub use catalog::{Catalog, CatalogSource};
pub use config::{ExtensionOrigins, IidxConfig};
pub use error::{IidxError, Result, answer};
pub use file::{MAX_UPLOAD_BYTES, Purpose, Upload, UploadedFile, read_key};
pub use import::{Import, ImportStatus, Imported, MAX_IMPORT_BYTES};
pub use page::read_page;
pub use preference::{Display, Preferences};
pub use profile::{Identity, MyProfile, Profile, ProfileInput, ProfileRecords, UserList};
pub use record::{Checker, Record, RecordInput};
pub use site::SessionUser;
pub use sitemap::Sitemap;

#[derive(Clone)]
pub struct Iidx {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    /// Where the uploaded pictures are.
    storage: Storage,
    /// As many files as may arrive at once.
    uploads: Arc<Semaphore>,
    pub limits: Arc<Limits>,
    pub accounts: Accounts,
    extension_origins: ExtensionOrigins,
    catalog_sync: Syncing,
}

impl Iidx {
    pub fn new(services: Services, config: IidxConfig) -> Self {
        let limits = Arc::<Limits>::default();
        Self {
            storage: Storage::new(config.storage, String::new(), services.outbound.clone()),
            uploads: Arc::new(Semaphore::new(file::MAX_CONCURRENT_UPLOADS)),
            accounts: Accounts::new(services.database.clone(), limits.clone()),
            extension_origins: config.extension_origins,
            services,
            limits,
            catalog_sync: Syncing::default(),
        }
    }

    /// Finds out who an account is, and gives it a profile if it has none.
    pub async fn identify(&self, account: &Account) -> Result<Identity> {
        profile::identify(&self.services.database, &account.id).await
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::TestServer;

    #[tokio::test]
    async fn accounts_outlive_the_user_of_the_hub() {
        let server = TestServer::start("iidx_accounts").await;
        let run = async |statement: &'static str| sqlx::query(statement).execute(&server.database).await;
        // Addresses that only look alike belong to different people.
        run("INSERT INTO iidx_account (id, user_id, email, name, created_at, updated_at) VALUES
            ('1', 'test-user-editor', 'player@example.test', 'One', NOW(3), NOW(3)),
            ('2', NULL, 'pláyer@example.test', 'Two', NOW(3), NOW(3)),
            ('3', NULL, NULL, 'Three', NOW(3), NOW(3))")
        .await
        .unwrap();
        run("INSERT INTO iidx_profile (account_id, handle, created_at, updated_at)
            SELECT id, CONCAT('player_', id), created_at, updated_at FROM iidx_account")
        .await
        .unwrap();
        let second = run("UPDATE iidx_account SET user_id = 'test-user-editor' WHERE id = '2'").await;
        assert!(second.unwrap_err().as_database_error().unwrap().is_unique_violation());

        let rules = sqlx::query_as(
            "SELECT CONSTRAINT_NAME, DELETE_RULE FROM information_schema.REFERENTIAL_CONSTRAINTS
            WHERE CONSTRAINT_SCHEMA = DATABASE() AND TABLE_NAME LIKE 'iidx%' AND REFERENCED_TABLE_NAME = 'user'",
        );
        let rules: Vec<(String, String)> = rules.fetch_all(&server.database).await.unwrap();
        assert_eq!(rules, [("iidx_account_user_id_user_id_fk".to_owned(), "SET NULL".to_owned())]);

        run("DELETE FROM iidx_account WHERE id = '1'").await.unwrap();
        let left: Vec<String> = sqlx::query_scalar("SELECT account_id FROM iidx_profile ORDER BY account_id")
            .fetch_all(&server.database)
            .await
            .unwrap();
        assert_eq!(left, ["2", "3"]);
        server.stop().await;
    }
}
