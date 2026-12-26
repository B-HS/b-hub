use serde::Serialize;
use serde_json::Value;
use sqlx::{MySqlConnection, query};

use super::{
    Result, Trip, TripError,
    error::retry,
    input::{Checked, Fields, INVALID, Input},
};
use crate::{error::is_duplicate, time::Timestamp};

const MAX_SLUG_LENGTH: usize = 64;
const SUFFIX_LENGTH: usize = 8;
const MAX_BASE_LENGTH: usize = MAX_SLUG_LENGTH - SUFFIX_LENGTH - 1;
const ATTEMPTS: usize = 5;
const SUFFIX_CHARACTERS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
/// Stands for destinations without any letter that addresses can have.
const DEFAULT_BASE: &str = "trip";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareRequest {
    is_public: bool,
    /// Missing when the trip should keep its address, or get one if it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    slug: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareSettings {
    pub slug: String,
    pub is_public: bool,
}

impl Input for ShareRequest {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let is_public = fields.flag("isPublic")?;
        let slug = fields.get("slug").map(|_| fields.text("slug", 3..=MAX_SLUG_LENGTH)).transpose()?;
        let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        if slug.as_ref().is_some_and(|slug| !slug.bytes().all(is_plain)) {
            return Err(INVALID);
        }
        Ok(Self { is_public, slug })
    }
}

impl Trip {
    /// Sets who may see a trip, and where. The unique key decides about the address, so no two trips that ask for the same one at the same
    /// time get it.
    pub async fn share(&self, trip_id: &str, request: &ShareRequest) -> Result<ShareSettings> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let current = query!("SELECT share_slug, destination FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or_else(TripError::trip_not_found)?;
            let slug = match request.slug.clone().or(current.share_slug) {
                Some(slug) => {
                    if !store(&mut transaction, trip_id, &slug, request.is_public).await? {
                        return Err(TripError::invalid("error.slugTaken"));
                    }
                    slug
                }
                None => find_free(&mut transaction, trip_id, &base(&current.destination), request.is_public).await?,
            };
            transaction.commit().await?;
            Ok(ShareSettings {
                slug,
                is_public: request.is_public,
            })
        })
        .await
    }
}

/// Tries addresses until one is free.
async fn find_free(connection: &mut MySqlConnection, trip_id: &str, base: &str, is_public: bool) -> Result<String> {
    for _ in 0..ATTEMPTS {
        let slug = format!("{base}-{}", suffix());
        if store(connection, trip_id, &slug, is_public).await? {
            return Ok(slug);
        }
    }
    Err(TripError::internal("error.slugGenerateFailed", "every address was taken"))
}

/// Returns whether the address was free. The transaction goes on if it was not, because MySQL only undoes the statement.
async fn store(connection: &mut MySqlConnection, trip_id: &str, slug: &str, is_public: bool) -> sqlx::Result<bool> {
    let stored = query!(
        "UPDATE trip_trip SET share_slug = ?, is_public = ?, updated_at = ?, revision = revision + 1 WHERE id = ?",
        slug,
        is_public,
        Timestamp::now(),
        trip_id
    )
    .execute(connection)
    .await;
    match stored {
        Ok(_) => Ok(true),
        Err(error) if is_duplicate(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Turns a destination into the readable part of an address.
fn base(destination: &str) -> String {
    let mut base = String::new();
    for char in destination.to_lowercase().chars() {
        if char.is_ascii_lowercase() || char.is_ascii_digit() {
            base.push(char);
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    base.truncate(MAX_BASE_LENGTH);
    match base.trim_matches('-') {
        "" => DEFAULT_BASE.to_owned(),
        base => base.to_owned(),
    }
}

fn suffix() -> String {
    let mut bytes = [0; SUFFIX_LENGTH];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    let character = |byte: u8| char::from(SUFFIX_CHARACTERS[usize::from(byte) % SUFFIX_CHARACTERS.len()]);
    bytes.into_iter().map(character).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_addresses_from_destinations() {
        for (destination, expected) in [
            ("Osaka, Japan", "osaka-japan"),
            ("  --Osaka--  ", "osaka"),
            ("오사카", "trip"),
            ("도쿄 Tokyo 2026", "tokyo-2026"),
            ("", "trip"),
            // The sign for kelvin has a small letter that is plain.
            ("\u{212A}yoto", "kyoto"),
        ] {
            assert_eq!(base(destination), expected, "{destination}");
        }
        assert_eq!(base(&"a".repeat(120)).len(), MAX_BASE_LENGTH);
        assert_eq!(format!("{}-{}", "a".repeat(MAX_BASE_LENGTH), suffix()).len(), MAX_SLUG_LENGTH);
        assert_eq!(
            base(&format!("{} b", "a".repeat(MAX_BASE_LENGTH - 1))),
            "a".repeat(MAX_BASE_LENGTH - 1)
        );
    }
}
