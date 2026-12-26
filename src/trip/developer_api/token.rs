use std::sync::LazyLock;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sqlx::{query, query_as, query_scalar, types::Json};
use uuid::Uuid;

use crate::{
    error::AppError,
    javascript::text::is_whitespace,
    time::Timestamp,
    token,
    trip::{Checked, Fields, INVALID, Input, Result, Trip, TripError, error::retry, input::Issue},
};

const PREFIX: &str = "trip_pat_";
/// How much of a token lists show, so that its owner recognizes it.
const SHOWN_LENGTH: usize = PREFIX.len() + 8;
const LAST_LENGTH: usize = 4;
const RANDOM_BYTES: usize = 32;
const MAX_LABEL_LENGTH: usize = 80;
/// Tokens that were revoked do not count.
const MAX_PER_USER: i64 = 20;

static INSTANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T(?:[01][0-9]|2[0-3]):[0-5][0-9]:[0-5][0-9](?:\.[0-9]+)?Z$").expect("the pattern is valid")
});

const SCOPES_INVALID: Issue = Issue("error.invalidApiTokenScopes");
const EXPIRY_INVALID: Issue = Issue("error.invalidApiTokenExpiry");

/// What a program may do. None of them includes another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
pub enum Scope {
    #[strum(serialize = "trips:read")]
    ReadTrips,
    #[strum(serialize = "trips:write")]
    WriteTrips,
    #[strum(serialize = "token:inspect")]
    InspectToken,
}

/// A token as its owner sees it later. The whole token is not stored.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiToken {
    pub id: String,
    pub token_prefix: String,
    pub token_last4: String,
    pub label: String,
    pub scopes: Json<Vec<String>>,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

/// A token at the only moment at which it can be shown.
#[derive(Debug, Serialize)]
pub struct IssuedToken {
    #[serde(flatten)]
    listed: ApiToken,
    token: String,
}

#[derive(Debug)]
pub struct NewToken {
    label: String,
    scopes: Vec<String>,
    expires_at: Option<Timestamp>,
}

/// The token of a request together with whom it acts for.
#[derive(Debug)]
pub struct Authorized {
    pub token: ApiToken,
    pub user_id: String,
}

impl Input for NewToken {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let label = fields.text("label", 1..=MAX_LABEL_LENGTH)?;
        let named = fields.get("scopes").and_then(Value::as_array).filter(|scopes| !scopes.is_empty());
        let named = named.ok_or(INVALID)?.iter().map(|scope| scope.as_str().ok_or(INVALID));
        let named: Vec<_> = named.collect::<Checked<_>>()?;
        let expires_at = match fields.get("expiresAt") {
            None | Some(Value::Null) => None,
            Some(value) => Some(instant(value.as_str().ok_or(INVALID)?)?),
        };

        let mut scopes: Vec<String> = Vec::new();
        for scope in named {
            if scope.parse::<Scope>().is_err() {
                return Err(SCOPES_INVALID);
            }
            if !scopes.iter().any(|known| known == scope) {
                scopes.push(scope.to_owned());
            }
        }
        if expires_at.is_some_and(|expires_at| expires_at <= Timestamp::now()) {
            return Err(EXPIRY_INVALID);
        }
        Ok(Self { label, scopes, expires_at })
    }
}

/// Reads an instant in UTC.
fn instant(text: &str) -> Checked<Timestamp> {
    let written = text.strip_suffix('Z').filter(|_| INSTANT.is_match(text));
    written.and_then(|text| text.parse().ok()).ok_or(INVALID)
}

fn generate() -> String {
    let mut bytes = [0; RANDOM_BYTES];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    format!("{PREFIX}{}", BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

impl Authorized {
    pub fn require(&self, scope: Scope) -> Result<()> {
        let name: &str = scope.into();
        if self.token.scopes.iter().any(|granted| granted == name) {
            Ok(())
        } else {
            Err(TripError::new(AppError::Forbidden, "error.apiTokenScopeRequired"))
        }
    }
}

impl Trip {
    /// Lists the tokens of a user from the latest, with those that no longer work.
    pub async fn api_tokens(&self, user_id: &str) -> Result<Vec<ApiToken>> {
        let tokens = query_as!(
            ApiToken,
            r#"SELECT id, token_prefix, token_last4, label, scopes AS "scopes: Json<Vec<String>>", expires_at, last_used_at, revoked_at,
                      created_at
               FROM trip_developer_api_token WHERE user_id = ? ORDER BY created_at DESC, id"#,
            user_id
        );
        Ok(tokens.fetch_all(self.database()).await?)
    }

    pub async fn issue_api_token(&self, user_id: &str, new: NewToken) -> Result<IssuedToken> {
        let token = generate();
        let listed = ApiToken {
            id: Uuid::new_v4().to_string(),
            token_prefix: token[..SHOWN_LENGTH].to_owned(),
            token_last4: token[token.len() - LAST_LENGTH..].to_owned(),
            label: new.label,
            scopes: Json(new.scopes),
            expires_at: new.expires_at,
            last_used_at: None,
            revoked_at: None,
            created_at: Timestamp::now(),
        };
        retry(async || {
            let mut transaction = self.database().begin().await?;
            // Requests of the same user wait for each other here, so that together they cannot exceed the limit either.
            query!("SELECT user_id FROM trip_profile WHERE user_id = ? FOR UPDATE", user_id)
                .fetch_one(&mut *transaction)
                .await?;
            let count = query_scalar!(
                "SELECT COUNT(*) FROM trip_developer_api_token WHERE user_id = ? AND revoked_at IS NULL",
                user_id
            )
            .fetch_one(&mut *transaction)
            .await?;
            if count >= MAX_PER_USER {
                return Err(TripError::invalid("error.apiTokenLimit"));
            }
            query!(
                "INSERT INTO trip_developer_api_token (id, user_id, token_hash, token_prefix, token_last4, label, scopes, expires_at, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                listed.id,
                user_id,
                token::hash(&token),
                listed.token_prefix,
                listed.token_last4,
                listed.label,
                listed.scopes,
                listed.expires_at,
                listed.created_at
            )
            .execute(&mut *transaction)
            .await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(IssuedToken { listed, token })
    }

    pub async fn revoke_api_token(&self, user_id: &str, id: &str) -> Result<()> {
        let revoked = query!(
            "UPDATE trip_developer_api_token SET revoked_at = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
            Timestamp::now(),
            id,
            user_id
        );
        if revoked.execute(self.database()).await?.rows_affected() == 0 {
            return Err(TripError::not_found("error.apiTokenNotFound"));
        }
        Ok(())
    }

    /// Finds whom a program acts for. Nobody is told why a token does not work, which also happens while its owner is banned here or in
    /// the hub.
    pub async fn authorize_program(&self, authorization: Option<&str>) -> Result<Authorized> {
        let refusal = || TripError::new(AppError::Unauthorized, "error.invalidApiToken");
        let token = authorization.and_then(bearer).ok_or_else(refusal)?;
        let now = Timestamp::now();
        let row = query!(
            r#"SELECT token.id, token.user_id, token.token_prefix, token.token_last4, token.label,
                      token.scopes AS "scopes: Json<Vec<String>>", token.expires_at, token.last_used_at, token.revoked_at, token.created_at
               FROM trip_developer_api_token AS token
               JOIN trip_profile AS profile ON profile.user_id = token.user_id
               JOIN user AS owner ON owner.id = token.user_id
               WHERE token.token_hash = ? AND token.revoked_at IS NULL AND (token.expires_at IS NULL OR token.expires_at > ?)
                     AND NOT (profile.banned AND (profile.ban_expires IS NULL OR profile.ban_expires >= ?))
                     AND NOT (COALESCE(owner.banned, FALSE) AND (owner.ban_expires IS NULL OR owner.ban_expires >= ?))"#,
            token::hash(token),
            now,
            now,
            now
        )
        .fetch_optional(self.database())
        .await?
        .ok_or_else(refusal)?;

        let (database, id) = (self.database().clone(), row.id.clone());
        self.services.background.write("trip token usage", async move {
            query!("UPDATE trip_developer_api_token SET last_used_at = ? WHERE id = ?", now, id)
                .execute(&database)
                .await?;
            Ok(())
        });
        Ok(Authorized {
            user_id: row.user_id,
            token: ApiToken {
                id: row.id,
                token_prefix: row.token_prefix,
                token_last4: row.token_last4,
                label: row.label,
                scopes: row.scopes,
                expires_at: row.expires_at,
                last_used_at: row.last_used_at,
                revoked_at: row.revoked_at,
                created_at: row.created_at,
            },
        })
    }
}

/// Finds a token of this application in the header. The scheme may be written in capitals.
fn bearer(authorization: &str) -> Option<&str> {
    let (scheme, token) = authorization.split_once(' ')?;
    let is_token = token.starts_with(PREFIX) && !token.contains(is_whitespace);
    (scheme.eq_ignore_ascii_case("bearer") && is_token).then_some(token)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn finds_tokens_of_this_application() {
        for scheme in ["Bearer", "bearer", "BEARER"] {
            assert_eq!(bearer(&format!("{scheme} trip_pat_a")), Some("trip_pat_a"));
        }
        for refused in [
            "",
            "Bearer",
            "trip_pat_a",
            "Basic trip_pat_a",
            "Bearer  trip_pat_a",
            "Bearer trip_pat_a x",
            "Bearer trip_pat_a\u{a0}",
            "Bearer TRIP_PAT_a",
            "Bearer other_token",
        ] {
            assert_eq!(bearer(refused), None, "{refused}");
        }
    }

    #[test]
    fn makes_tokens_that_nobody_guesses() {
        let token = generate();
        assert!(token.starts_with(PREFIX));
        assert_eq!(token.len(), PREFIX.len() + 43);
        assert_ne!(token, generate());
    }

    #[test]
    fn reads_new_tokens() {
        let read = |label: Value, scopes: Value, expires_at: Value| {
            let new = NewToken::read(&json!({ "label": label, "scopes": scopes, "expiresAt": expires_at }));
            new.map(|new| (new.label, new.scopes.join(" "), new.expires_at.map(|instant| instant.to_string())))
        };
        let scopes = || json!(["trips:read", "token:inspect", "trips:read"]);
        for (written, stored) in [
            (Value::Null, None),
            (json!("2036-01-02T03:04:05Z"), Some("2036-01-02T03:04:05.000Z")),
            (json!("2036-01-02T03:04:05.6789Z"), Some("2036-01-02T03:04:05.678Z")),
        ] {
            let expected = ("CI".to_owned(), "trips:read token:inspect".to_owned(), stored.map(str::to_owned));
            assert_eq!(read(json!(" CI "), scopes(), written), Ok(expected));
        }
        for (label, scopes, expires_at, issue) in [
            (json!(" "), scopes(), Value::Null, INVALID),
            (json!("a".repeat(81)), scopes(), Value::Null, INVALID),
            (json!(1), scopes(), Value::Null, INVALID),
            (json!("a"), Value::Null, Value::Null, INVALID),
            (json!("a"), json!([]), Value::Null, INVALID),
            (json!("a"), json!([1]), Value::Null, INVALID),
            (json!("a"), json!(["trips:read", "admin"]), Value::Null, SCOPES_INVALID),
            (json!("a"), json!(["admin"]), json!("soon"), INVALID),
            (json!("a"), scopes(), json!("1970-01-01T00:00:00Z"), EXPIRY_INVALID),
        ] {
            assert_eq!(read(label, scopes, expires_at), Err(issue));
        }
        for text in [
            "2036-01-02",
            "2036-01-02T03:04:05",
            "2036-01-02T03:04:05+00:00",
            "2036-01-02T03:04:05z",
            "2036-01-02t03:04:05Z",
            "2036-01-02 03:04:05Z",
            "2036-02-30T03:04:05Z",
            "2036-01-02T24:00:00Z",
            "2036-01-02T03:04Z",
            "2036-01-02T3:04:05Z",
            "2036-01-02T03:04:Z",
            "2036-01-02T03:04:05.Z",
            "2036-01-02T03:04:60Z",
        ] {
            assert_eq!(read(json!("a"), scopes(), json!(text)), Err(INVALID), "{text}");
        }
    }
}
