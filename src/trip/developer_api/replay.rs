//! Programs name each change with a key of their own. Sent again with the same key, a change is not made twice.

use std::collections::BTreeMap;

use chrono::TimeDelta;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, MySqlConnection, MySqlPool, query, query_scalar, types::Json};
use uuid::Uuid;

use super::{Mutation, Outcome};
use crate::{
    javascript::json,
    time::Timestamp,
    token,
    trip::{Result, Trip, TripError, error::retry, upload::release},
};

const ETAG: &str = "ETag";
/// How long a claim keeps others out.
const PROCESSING_TIME: TimeDelta = TimeDelta::minutes(10);
/// Claims that nobody finished. Requests could take them over long before.
const ABANDONED: &str = "status = 'processing' AND claimed_at < CURRENT_TIMESTAMP(3) - INTERVAL 20 MINUTE";
const OUTDATED: &str = "status = 'completed' AND completed_at < CURRENT_TIMESTAMP(3) - INTERVAL 30 DAY";
/// How many keys of each kind are removed at once.
const MAX_REMOVED: u32 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
enum Status {
    Processing,
    Completed,
}

/// How many keys are not needed anymore.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[allow(dead_code, reason = "the scheduled jobs are not part of this server yet")]
pub struct ExpiredKeys {
    pub abandoned: u64,
    pub completed: u64,
}

/// Stands for what a request asks for. It was written by the original too, and is compared for 30 days.
pub fn fingerprint(method: &str, public_path: &str, body: &Value) -> String {
    token::hash(&json::to_string(&json!({ "method": method, "path": public_path, "body": body })))
}

impl Trip {
    /// Makes a change once, and answers as the first time whenever it is asked for again. The key, the change and the answer are stored
    /// together or not at all.
    pub async fn change_once(&self, user_id: &str, token_id: &str, key: &str, mutation: &Mutation) -> Result<Outcome> {
        let (outcome, released) = retry(async || {
            let mut transaction = self.database().begin().await?;
            if let Some(outcome) = claim(&mut transaction, token_id, key, &mutation.fingerprint).await? {
                transaction.commit().await?;
                return Ok((outcome, Vec::new()));
            }
            let (outcome, released) = mutation.action.apply(&mut transaction, user_id).await?;
            let headers: BTreeMap<_, _> = outcome.etag.iter().map(|etag| (ETAG, etag)).collect();
            query!(
                "UPDATE trip_developer_api_idempotency
                 SET status = 'completed', response = ?, response_headers = ?, response_status = ?, completed_at = ?
                 WHERE token_id = ? AND idempotency_key = ?",
                Json(&outcome.data),
                Json(headers),
                outcome.status,
                Timestamp::now(),
                token_id,
                key
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok((outcome, released))
        })
        .await?;
        release(&released);
        Ok(outcome)
    }
}

/// Takes the key for this request. Returns the answer if there is one already. Others with the same key wait until this one is done.
async fn claim(connection: &mut MySqlConnection, token_id: &str, key: &str, fingerprint: &str) -> Result<Option<Outcome>> {
    let (nonce, now) = (Uuid::new_v4().to_string(), Timestamp::now());
    query!(
        "INSERT INTO trip_developer_api_idempotency (token_id, idempotency_key, request_hash, status, claim_nonce, claimed_at)
         VALUES (?, ?, ?, 'processing', ?, ?) ON DUPLICATE KEY UPDATE claim_nonce = claim_nonce",
        token_id,
        key,
        fingerprint,
        nonce,
        now
    )
    .execute(&mut *connection)
    .await?;
    let row = query!(
        r#"SELECT request_hash, claim_nonce, status AS "status: Status", response AS "response: Json<Value>", response_status,
                  response_headers AS "response_headers: Json<BTreeMap<String, String>>", claimed_at
           FROM trip_developer_api_idempotency WHERE token_id = ? AND idempotency_key = ? FOR UPDATE"#,
        token_id,
        key
    )
    .fetch_one(&mut *connection)
    .await?;
    if row.claim_nonce == nonce {
        return Ok(None);
    }
    if row.request_hash != fingerprint {
        return Err(TripError::invalid("error.idempotencyKeyConflict"));
    }
    if row.status == Status::Completed {
        return Ok(Some(Outcome {
            data: row.response.map_or(Value::Null, |response| response.0),
            status: row.response_status.and_then(|status| u16::try_from(status).ok()).unwrap_or(200),
            etag: row.response_headers.and_then(|mut headers| headers.remove(ETAG)),
        }));
    }
    if row.claimed_at >= now - PROCESSING_TIME {
        return Err(TripError::invalid("error.idempotencyInProgress"));
    }
    query!(
        "UPDATE trip_developer_api_idempotency SET claimed_at = ?, claim_nonce = ? WHERE token_id = ? AND idempotency_key = ?",
        now,
        nonce,
        token_id,
        key
    )
    .execute(connection)
    .await?;
    Ok(None)
}

/// Counts the keys that [`remove_expired_keys`] would remove if it was run until nothing is left.
#[allow(dead_code, reason = "the scheduled jobs are not part of this server yet")]
pub async fn count_expired_keys(database: &MySqlPool) -> sqlx::Result<ExpiredKeys> {
    let count = async |condition: &str| -> sqlx::Result<u64> {
        let sql = format!("SELECT COUNT(*) FROM trip_developer_api_idempotency WHERE {condition}");
        let count: i64 = query_scalar(AssertSqlSafe(sql)).fetch_one(database).await?;
        Ok(count.unsigned_abs())
    };
    Ok(ExpiredKeys {
        abandoned: count(ABANDONED).await?,
        completed: count(OUTDATED).await?,
    })
}

#[allow(dead_code, reason = "the scheduled jobs are not part of this server yet")]
pub async fn remove_expired_keys(database: &MySqlPool) -> sqlx::Result<ExpiredKeys> {
    let remove = async |condition: &str| -> sqlx::Result<u64> {
        let sql = format!("DELETE FROM trip_developer_api_idempotency WHERE {condition} LIMIT {MAX_REMOVED}");
        let removed = sqlx::query(AssertSqlSafe(sql)).execute(database).await?;
        Ok(removed.rows_affected())
    };
    Ok(ExpiredKeys {
        abandoned: remove(ABANDONED).await?,
        completed: remove(OUTDATED).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{golden, testing::TestServer};

    #[test]
    fn stands_for_requests_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/trip/request-fingerprint.json")) {
            let path = input["path"].as_str().unwrap().replace("/sites/trip", "").replace("?dry=1", "");
            assert_eq!(output, fingerprint(input["method"].as_str().unwrap(), &path, &input["body"]));
        }
    }

    #[tokio::test]
    async fn removes_keys_that_are_not_needed_anymore() {
        let server = TestServer::start("trip_expired_keys").await;
        let sql = "
            INSERT INTO trip_profile (user_id, name) VALUES ('compare-user-admin', 'a');
            INSERT INTO trip_developer_api_token (id, user_id, token_hash, token_prefix, token_last4, label, scopes)
                VALUES ('a', 'compare-user-admin', 'a', '', '', 'a', '[]');
            INSERT INTO trip_developer_api_idempotency (token_id, idempotency_key, request_hash, claim_nonce, status, claimed_at, completed_at) VALUES
                ('a', 'working', '', '', 'processing', NOW(3) - INTERVAL 19 MINUTE, NULL),
                ('a', 'abandoned', '', '', 'processing', NOW(3) - INTERVAL 21 MINUTE, NULL),
                ('a', 'recent', '', '', 'completed', NOW(3) - INTERVAL 40 DAY, NOW(3) - INTERVAL 29 DAY),
                ('a', 'outdated', '', '', 'completed', NOW(3) - INTERVAL 40 DAY, NOW(3) - INTERVAL 31 DAY);";
        sqlx::raw_sql(sql).execute(&server.database).await.unwrap();
        let expected = ExpiredKeys {
            abandoned: 1,
            completed: 1,
        };
        assert_eq!(count_expired_keys(&server.database).await.unwrap(), expected);
        assert_eq!(remove_expired_keys(&server.database).await.unwrap(), expected);
        let left = query_scalar!("SELECT idempotency_key FROM trip_developer_api_idempotency ORDER BY idempotency_key");
        assert_eq!(left.fetch_all(&server.database).await.unwrap(), ["recent", "working"]);
        assert_eq!(remove_expired_keys(&server.database).await.unwrap().abandoned, 0);
        server.stop().await;
    }
}
