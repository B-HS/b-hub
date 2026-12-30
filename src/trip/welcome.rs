use serde::Serialize;
use serde_json::Value;
use sqlx::{MySqlConnection, query};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    error::retry,
    input::{Checked, Fields, INVALID, Input, Issue},
    profile::read_username,
};
use crate::{
    error::{AppError, is_duplicate},
    time::Timestamp,
};

/// The versions of the documents that the site shows. Nobody gets a profile while the pages name others, and whoever has agreed to older
/// ones can only look until they agree again.
pub const TERMS_VERSION: &str = "2026-12-27";
pub const PRIVACY_VERSION: &str = "2026-12-28";

/// Names at the hub can be longer than the column.
const MAX_NAME_LENGTH: usize = 255;

/// What somebody sends who has agreed to the current documents and picked a name.
#[derive(Debug)]
pub struct Welcome {
    username: String,
}

/// What somebody sends who has agreed to the current documents.
#[derive(Debug)]
pub struct Consent;

#[derive(Debug, Serialize)]
pub struct Welcomed {
    /// Only missing for somebody who had a profile without one before.
    username: Option<String>,
}

impl Input for Consent {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let version = |name: &str| {
            let version = fields.get(name).and_then(Value::as_str);
            version.filter(|version| !version.is_empty()).ok_or(INVALID)
        };
        if (version("termsVersion")?, version("privacyVersion")?) == (TERMS_VERSION, PRIVACY_VERSION) {
            Ok(Self)
        } else {
            Err(Issue("auth.errors.CONSENT_VERSION_MISMATCH"))
        }
    }
}

impl Input for Welcome {
    fn read(value: &Value) -> Checked<Self> {
        let username = read_username(Fields::of(value)?)?;
        Consent::read(value).map(|Consent| Self { username })
    }
}

impl Trip {
    /// Makes the profile of a user of the hub and records what they agreed to. Somebody who has a profile already keeps it, as when the
    /// form is sent twice, and only agrees to the documents that are new to them.
    pub async fn welcome_user(&self, user_id: &str, welcome: &Welcome) -> Result<Welcomed> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            // Whoever sends the form twice waits here for themselves.
            let user = query!("SELECT name, image FROM user WHERE id = ? FOR UPDATE", user_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(AppError::Unauthorized)?;
            let profile = query!("SELECT username FROM trip_profile WHERE user_id = ?", user_id)
                .fetch_optional(&mut *transaction)
                .await?;
            let now = Timestamp::now();
            let username = if let Some(profile) = profile {
                profile.username
            } else {
                let inserted = query!(
                    "INSERT INTO trip_profile (user_id, name, username, display_username, image, created_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?)",
                    user_id,
                    user.name.chars().take(MAX_NAME_LENGTH).collect::<String>(),
                    welcome.username,
                    welcome.username,
                    user.image,
                    now,
                    now
                )
                .execute(&mut *transaction)
                .await;
                match inserted {
                    Err(error) if is_duplicate(&error) => return Err(TripError::invalid("error.usernameTaken")),
                    inserted => inserted?,
                };
                Some(welcome.username.clone())
            };
            record_consent(&mut transaction, user_id, now).await?;
            transaction.commit().await?;
            Ok(Welcomed { username })
        })
        .await
    }
}

impl Trip {
    /// Records that somebody with a profile has agreed to the current documents.
    pub async fn renew_consent(&self, user_id: &str, _: &Consent) -> Result<()> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            query!("SELECT user_id FROM trip_profile WHERE user_id = ? FOR UPDATE", user_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or_else(TripError::profile_required)?;
            record_consent(&mut transaction, user_id, Timestamp::now()).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }
}

/// Records the consent to the current documents. One that was given before keeps its time.
async fn record_consent(connection: &mut MySqlConnection, user_id: &str, now: Timestamp) -> sqlx::Result<()> {
    for (document, version) in [("terms", TERMS_VERSION), ("privacy", PRIVACY_VERSION)] {
        query!(
            "INSERT INTO trip_user_consent (id, user_id, document, version, accepted_at) VALUES (?, ?, ?, ?, ?)
             ON DUPLICATE KEY UPDATE version = trip_user_consent.version",
            Uuid::new_v4().to_string(),
            user_id,
            document,
            version,
            now
        )
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.termsVersion", TERMS_VERSION);
        assert_agreed("trip.privacyVersion", PRIVACY_VERSION);
    }
}
