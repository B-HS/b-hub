use axum::http::{HeaderMap, header::AUTHORIZATION};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde::Serialize;
use sqlx::MySqlConnection;

use super::{Account, Accounts, Verified};
use crate::{
    rbms::{error::Result, new_id},
    time::Timestamp,
    token::hash,
};

const PREFIX: &str = "rbms_";
const TOKEN_BYTES: usize = 32;
const SCHEME: &str = "bearer";
/// When a token was used is written down this often.
const LAST_USED_REFRESH_MILLIS: i64 = 60_000;

/// A token as its owner sees it later.
#[derive(Debug, Serialize)]
pub struct IssuedToken {
    pub id: String,
    pub label: String,
    /// In milliseconds since the epoch, like everything that the game and its pages are told.
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// Finds the token of a request. The game and its scripts may write the scheme in any case.
pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let header = String::from_utf8_lossy(headers.get(AUTHORIZATION)?.as_bytes());
    let (scheme, token) = header.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case(SCHEME) && !token.is_empty()).then(|| token.to_owned())
}

fn generate() -> String {
    let mut bytes = [0; TOKEN_BYTES];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    format!("{PREFIX}{}", BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

async fn insert(connection: &mut MySqlConnection, account_id: &str, label: &str) -> sqlx::Result<String> {
    let token = generate();
    sqlx::query!(
        "INSERT INTO rbms_api_token (id, account_id, token_hash, label) VALUES (?, ?, ?, ?)",
        new_id("tk_"),
        account_id,
        hash(&token),
        label
    )
    .execute(connection)
    .await?;
    Ok(token)
}

impl Accounts {
    /// Creates a token for a game that just signed in. Only its hash is stored. It works until somebody revokes it.
    pub async fn issue_token(&self, verified: &Verified, label: &str) -> Result<String> {
        let mut transaction = self.hold(verified).await?;
        let token = insert(&mut transaction, &verified.account.id, label).await?;
        transaction.commit().await?;
        Ok(token)
    }

    /// Creates a token for somebody who is signed in to the pages. If they no longer are once it exists, it has to be revoked again.
    pub async fn create_token(&self, account_id: &str, label: &str) -> Result<String> {
        let mut connection = self.database.acquire().await?;
        Ok(insert(&mut connection, account_id, label).await?)
    }

    /// Finds whose token it is. Nobody means that it was certainly revoked or never existed. A database that does not answer is an
    /// error, because the game would forget its token otherwise.
    pub async fn of_token(&self, token: &str) -> Result<Option<Account>> {
        let row = sqlx::query!(
            "SELECT token.id AS token_id, token.last_used_at, account.id, account.login_id, account.name, account.`rank`
             FROM rbms_api_token token JOIN rbms_account account ON account.id = token.account_id
             WHERE token.token_hash = ? AND token.revoked = FALSE",
            hash(token)
        );
        let Some(row) = row.fetch_optional(&self.database).await? else {
            return Ok(None);
        };
        let now = Timestamp::now().millis();
        if row.last_used_at.is_none_or(|last| now - last > LAST_USED_REFRESH_MILLIS) {
            sqlx::query!("UPDATE rbms_api_token SET last_used_at = ? WHERE id = ?", now, row.token_id)
                .execute(&self.database)
                .await?;
        }
        Ok(Some(Account {
            id: row.id,
            login_id: row.login_id,
            name: row.name,
            rank: row.rank,
        }))
    }

    /// Returns whether the token worked until now.
    pub async fn revoke_token(&self, token: &str) -> Result<bool> {
        let revoked = sqlx::query!(
            "UPDATE rbms_api_token SET revoked = TRUE WHERE token_hash = ? AND revoked = FALSE",
            hash(token)
        );
        Ok(revoked.execute(&self.database).await?.rows_affected() > 0)
    }

    pub async fn tokens(&self, account_id: &str) -> Result<Vec<IssuedToken>> {
        let rows = sqlx::query!(
            r#"SELECT id, label, created_at AS "created_at: Timestamp", last_used_at FROM rbms_api_token
               WHERE account_id = ? AND revoked = FALSE ORDER BY created_at DESC"#,
            account_id
        );
        let rows = rows.fetch_all(&self.database).await?.into_iter();
        Ok(rows
            .map(|row| IssuedToken {
                id: row.id,
                label: row.label,
                created_at: row.created_at.millis(),
                last_used_at: row.last_used_at,
            })
            .collect())
    }

    /// Returns whether the account has the token, which may have been revoked before.
    pub async fn delete_token(&self, account_id: &str, id: &str) -> Result<bool> {
        let deleted = sqlx::query!(
            "UPDATE rbms_api_token SET revoked = TRUE WHERE id = ? AND account_id = ?",
            id,
            account_id
        );
        Ok(deleted.execute(&self.database).await?.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn finds_the_token_whatever_the_case_of_the_scheme() {
        let read = |value: &'static [u8]| bearer_token(&HeaderMap::from_iter([(AUTHORIZATION, HeaderValue::from_bytes(value).unwrap())]));
        for header in [&b"Bearer rbms_a"[..], b"bearer rbms_a", b"BEARER   rbms_a "] {
            assert_eq!(read(header).as_deref(), Some("rbms_a"), "{header:?}");
        }
        for header in [&b"Basic rbms_a"[..], b"Bearer", b"Bearer  ", b"rbms_a"] {
            assert_eq!(read(header), None, "{header:?}");
        }
        assert!(read(b"Bearer \xff").is_some(), "an unreadable token is still a wrong one");
        assert_eq!(bearer_token(&HeaderMap::new()), None);
    }

    #[test]
    fn looks_like_the_tokens_of_the_original() {
        let token = generate();
        assert_eq!(token.len(), 48);
        assert!(token.starts_with("rbms_"));
        // What the original server stores for this token.
        assert_eq!(
            hash("rbms_compare-token-of-the-owner"),
            "db8e37f451b3d38f879f8478b7e30d8ef3ee16d4f37a62e022fe1e51c35ba978"
        );
    }
}
