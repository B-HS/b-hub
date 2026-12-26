use std::sync::Arc;

use futures_util::{FutureExt, future::BoxFuture};
use sqlx::MySqlConnection;

/// Work that must not happen unless the user is really gone, such as deleting files. It must not take long.
pub type AfterDeletion = Box<dyn FnOnce() + Send>;

/// What an application does before the database deletes everything that belongs to a user.
pub trait UserCleanup: Send + Sync {
    /// Runs in the transaction that deletes the user, who is already locked. Everything that is left then goes with the user.
    fn clean_up<'a>(
        &'a self,
        transaction: &'a mut MySqlConnection,
        user_id: &'a str,
    ) -> BoxFuture<'a, sqlx::Result<Option<AfterDeletion>>> {
        let _ = (transaction, user_id);
        async { Ok(None) }.boxed()
    }
}

/// What all applications do before a user is deleted.
#[derive(Clone, Default)]
pub struct UserCleanups(Arc<[Box<dyn UserCleanup>]>);

impl UserCleanups {
    pub fn new(cleanups: Vec<Box<dyn UserCleanup>>) -> Self {
        Self(cleanups.into())
    }

    /// Returns what is left to do once the transaction is committed.
    pub async fn run(&self, transaction: &mut MySqlConnection, user_id: &str) -> sqlx::Result<Vec<AfterDeletion>> {
        let mut left = Vec::new();
        for cleanup in self.0.iter() {
            left.extend(cleanup.clean_up(transaction, user_id).await?);
        }
        Ok(left)
    }
}

pub fn finish(left: Vec<AfterDeletion>) {
    for work in left {
        work();
    }
}
