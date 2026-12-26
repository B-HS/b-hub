use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{MySqlConnection, query_scalar};

use crate::{
    error::AppError,
    javascript::text,
    trip::{
        Checked, Fields, INVALID, Input, Level, NewTrip, Result, Template, TripError,
        access::find_role,
        lifecycle::{insert_from_template, insert_new, remove_rows, replace},
        touch,
    },
};

/// The language of the kinds of entries that a trip begins with, since programs do not say which one their users speak.
const LOCALE: &str = "en";
/// A body with one of these describes a whole trip instead of its beginning.
const TEMPLATE_FIELDS: [&str; 8] = [
    "sidebarNote",
    "flights",
    "lodgings",
    "sidebarLinks",
    "scheduleKinds",
    "days",
    "bookings",
    "infoSections",
];
/// Proxies mark the tag of an answer like this when they compress it.
const WEAK_MARK: &str = "W/";

/// A change that a program asks for.
pub struct Mutation {
    /// Tells the request from others with the same key.
    pub fingerprint: String,
    pub action: Action,
}

pub enum Action {
    Create {
        body: Value,
    },
    Replace {
        trip_id: String,
        conditions: Conditions,
        body: Value,
    },
    Remove {
        trip_id: String,
        conditions: Conditions,
    },
}

/// What a program has to send along before it changes a trip that exists.
#[derive(Default)]
pub struct Conditions {
    /// Says in a word what is going to happen.
    pub confirmation: Option<String>,
    /// The tag of the trip as the program knows it.
    pub if_match: Option<String>,
}

/// What a program is answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub data: Value,
    pub status: u16,
    pub etag: Option<String>,
}

/// The tag of a trip after so many changes.
pub fn etag(revision: impl Into<i64>) -> String {
    let hash = Sha256::digest(format!("revision:{}", revision.into()));
    format!("\"{}\"", BASE64_URL_SAFE_NO_PAD.encode(hash))
}

impl Conditions {
    fn confirm(&self, expected: &str) -> Result<()> {
        let confirmation = self.confirmation.as_deref().map_or_default(text::trim);
        if confirmation.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(TripError::invalid("error.confirmationRequired"))
        }
    }

    fn match_revision(&self, revision: i32) -> Result<()> {
        let tag = self.if_match.as_deref().filter(|tag| !tag.is_empty());
        let tag = tag.ok_or_else(|| TripError::new(AppError::PreconditionRequired, "error.ifMatchRequired"))?;
        if tag.strip_prefix(WEAK_MARK).unwrap_or(tag) == etag(revision) {
            Ok(())
        } else {
            Err(stale())
        }
    }
}

fn stale() -> TripError {
    TripError::new(AppError::PreconditionFailed, "error.staleResource")
}

impl Action {
    /// Makes the change and returns the keys of uploads that are not shown anymore as well. What is wrong first is what the program hears
    /// about, so the order of these checks matters.
    pub async fn apply(&self, connection: &mut MySqlConnection, user_id: &str) -> Result<(Outcome, Vec<String>)> {
        match self {
            Self::Create { body } => {
                let id = if TEMPLATE_FIELDS.iter().any(|field| body.get(field).is_some()) {
                    insert_from_template(connection, user_id, &read_whole(body)?).await?
                } else {
                    insert_new(connection, user_id, &NewTrip::read(body)?, LOCALE).await?
                };
                let outcome = Outcome {
                    data: json!({ "id": id }),
                    status: 201,
                    etag: None,
                };
                Ok((outcome, Vec::new()))
            }
            Self::Replace { trip_id, conditions, body } => {
                conditions.confirm("replace")?;
                let revision = find_owned(connection, trip_id, user_id).await?;
                conditions.match_revision(revision)?;
                let template = read_whole(body)?;
                lock_revision(connection, trip_id, revision).await?;
                let released = replace(connection, trip_id, &template).await?;
                touch(connection, trip_id).await?;
                let outcome = Outcome {
                    data: json!({ "id": trip_id }),
                    status: 200,
                    etag: Some(etag(revision + 1)),
                };
                Ok((outcome, released))
            }
            Self::Remove { trip_id, conditions } => {
                conditions.confirm("delete")?;
                let revision = find_owned(connection, trip_id, user_id).await?;
                conditions.match_revision(revision)?;
                lock_revision(connection, trip_id, revision).await?;
                let released = remove_rows(connection, trip_id).await?;
                let outcome = Outcome {
                    data: json!({ "id": trip_id, "deleted": true }),
                    status: 200,
                    etag: None,
                };
                Ok((outcome, released))
            }
        }
    }
}

/// Reads a whole trip. Unlike in the editor, it has to lead somewhere.
fn read_whole(body: &Value) -> Checked<Template> {
    let destinations = Fields::of(body)?.get("destinations").and_then(Value::as_array);
    if destinations.is_none_or(Vec::is_empty) {
        return Err(INVALID);
    }
    Template::read(body)
}

/// Finds the revision of a trip that the user owns.
async fn find_owned(connection: &mut MySqlConnection, trip_id: &str, user_id: &str) -> Result<i32> {
    let role = find_role(connection, trip_id, user_id).await?;
    if !role.ok_or_else(TripError::trip_not_found)?.allows(Level::Own) {
        return Err(AppError::Forbidden.into());
    }
    Ok(query_scalar!("SELECT revision FROM trip_trip WHERE id = ?", trip_id)
        .fetch_one(connection)
        .await?)
}

/// Makes other changes wait, and notices one that was made in the meantime.
async fn lock_revision(connection: &mut MySqlConnection, trip_id: &str, expected: i32) -> Result<()> {
    let revision = query_scalar!("SELECT revision FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
        .fetch_optional(connection)
        .await?;
    if revision.ok_or_else(TripError::trip_not_found)? == expected {
        Ok(())
    } else {
        Err(stale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn tags_revisions_like_the_original() {
        for (revision, tag) in golden::cases(include_str!("../../../tools/compare/golden/trip/revision-etag.json")) {
            assert_eq!(tag, etag(revision.as_i64().unwrap()), "{revision}");
        }
    }

    #[test]
    fn takes_the_tag_that_a_proxy_has_weakened() {
        let matches = |tag: Option<String>| {
            let conditions = Conditions {
                if_match: tag,
                ..Conditions::default()
            };
            conditions.match_revision(3).map_err(|error| error.message())
        };
        assert_eq!(matches(Some(etag(3))), Ok(()));
        assert_eq!(matches(Some(format!("W/{}", etag(3)))), Ok(()));
        for tag in [
            etag(4),
            "*".to_owned(),
            etag(3).replace('"', ""),
            format!("{}, {}", etag(3), etag(4)),
        ] {
            assert_eq!(matches(Some(tag)), Err("error.staleResource"));
        }
        for tag in [None, Some(String::new())] {
            assert_eq!(matches(tag), Err("error.ifMatchRequired"));
        }
    }
}
