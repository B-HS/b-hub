mod catalog;
mod chart_title;
mod config;
mod error;

use std::sync::Arc;

use self::catalog::Syncing;
use crate::{services::Services, user_cleanup::UserCleanup};

pub use catalog::Catalog;
pub use config::IidxConfig;
pub use error::{IidxError, answer};

#[derive(Clone)]
pub struct Iidx {
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    services: Services,
    #[allow(dead_code, reason = "the routes that use this are not written yet")]
    config: Arc<IidxConfig>,
    catalog_sync: Syncing,
}

impl Iidx {
    pub fn new(services: Services, config: IidxConfig) -> Self {
        Self {
            services,
            config: Arc::new(config),
            catalog_sync: Syncing::default(),
        }
    }
}

impl UserCleanup for Iidx {}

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
