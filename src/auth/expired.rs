use chrono::TimeDelta;
use serde::Serialize;
use sqlx::{MySqlPool, QueryBuilder};

use super::AuthError;
use crate::time::Timestamp;

/// How long rows are kept after they stopped counting, so that somebody can still find out why.
pub const GRACE: TimeDelta = TimeDelta::days(1);
/// How many rows of a table one run deletes at most.
const MAX_ROWS: u32 = 50_000;
const BATCH_SIZE: usize = 1000;
const SESSIONS: &str = "session";
/// What sign-ins that began have to come back with.
const VERIFICATIONS: &str = "verification";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expired {
    sessions_deleted: u64,
    verifications_deleted: u64,
}

pub async fn count_expired(database: &MySqlPool) -> Result<Expired, AuthError> {
    Ok(Expired {
        sessions_deleted: count(database, SESSIONS).await?,
        verifications_deleted: count(database, VERIFICATIONS).await?,
    })
}

/// Deletes sessions and unfinished sign-ins that nobody can use any more.
pub async fn delete_expired(database: &MySqlPool) -> Result<Expired, AuthError> {
    Ok(Expired {
        sessions_deleted: delete(database, SESSIONS).await?,
        verifications_deleted: delete(database, VERIFICATIONS).await?,
    })
}

async fn count(database: &MySqlPool, table: &'static str) -> sqlx::Result<u64> {
    let mut query = QueryBuilder::new("SELECT COUNT(*) FROM ");
    query.push(table).push(" WHERE expires_at < ").push_bind(Timestamp::now() - GRACE);
    let count: i64 = query.build_query_scalar().fetch_one(database).await?;
    Ok(count.unsigned_abs())
}

/// Finds the rows before it deletes them, because a deletion without an index locks everything that it looks at. Sign-ins would wait.
async fn delete(database: &MySqlPool, table: &'static str) -> sqlx::Result<u64> {
    let expired_before = Timestamp::now() - GRACE;
    let mut query = QueryBuilder::new("SELECT id FROM ");
    query
        .push(table)
        .push(" WHERE expires_at < ")
        .push_bind(expired_before)
        .push(" LIMIT ")
        .push_bind(MAX_ROWS);
    let ids: Vec<String> = query.build_query_scalar().fetch_all(database).await?;
    let mut deleted = 0;
    for batch in ids.chunks(BATCH_SIZE) {
        let mut query = QueryBuilder::new("DELETE FROM ");
        query
            .push(table)
            .push(" WHERE expires_at < ")
            .push_bind(expired_before)
            .push(" AND id IN (");
        let mut list = query.separated(", ");
        for id in batch {
            list.push_bind(id);
        }
        query.push(")");
        deleted += query.build().persistent(false).execute(database).await?.rows_affected();
    }
    Ok(deleted)
}
