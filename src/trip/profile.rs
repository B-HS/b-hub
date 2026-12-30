use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, MySql, MySqlConnection, QueryBuilder, query, query_as, query_scalar};

use super::{
    Result, Trip, TripError,
    error::retry,
    input::{Checked, Fields, INVALID, Input, Issue},
    picture::PictureKind,
    welcome::{PRIVACY_VERSION, TERMS_VERSION},
};
use crate::{error::is_duplicate, javascript::text::trim, sql::push_list, time::Timestamp};

const MIN_USERNAME_LENGTH: usize = 3;
const MAX_USERNAME_LENGTH: usize = 30;
const MAX_BIO_LENGTH: usize = 300;

/// Whoever wrote something, as everybody sees them. Rows have to name the columns like this.
#[derive(Debug, Serialize, FromRow)]
pub struct Author {
    #[sqlx(rename = "author_id")]
    pub id: String,
    #[sqlx(rename = "author_name")]
    pub name: String,
    #[sqlx(rename = "author_username")]
    pub username: Option<String>,
    #[sqlx(rename = "author_image")]
    pub image: Option<String>,
}

/// The profile of somebody as others see it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicProfile {
    id: String,
    #[serde(flatten)]
    settings: ProfileSettings,
    points: i64,
    created_at: Timestamp,
    /// Whether the visitor has blocked them.
    is_blocked: bool,
    /// Whether they are banned, which only administrators hear.
    #[serde(skip_serializing_if = "Option::is_none")]
    is_banned: Option<bool>,
}

/// What people can change in their own profile.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSettings {
    name: String,
    username: Option<String>,
    image: Option<String>,
    banner_url: Option<String>,
    bio: Option<String>,
}

#[derive(Debug)]
pub struct ProfileUpdate {
    pub name: String,
    pub bio: Option<String>,
    pub avatar: PictureUpdate,
    pub banner: PictureUpdate,
}

/// What becomes of a picture in a profile.
#[derive(Debug)]
pub enum PictureUpdate {
    Keep,
    Remove,
    /// Shows this upload instead.
    Replace(String),
}

/// What the application knows about a user of the hub.
#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub username: Option<String>,
    /// The username as it was written at first.
    pub display_username: Option<String>,
    pub image: Option<String>,
    /// Banned here, which does not matter to the rest of the hub.
    pub is_banned: bool,
    /// Whether they have agreed to the documents as they are now.
    pub has_agreed: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Trip {
    /// Finds the profile of a user. Somebody who has not agreed to the terms yet has none, and the database takes nothing from them.
    pub async fn profile(&self, user_id: &str) -> sqlx::Result<Option<Profile>> {
        let row = sqlx::query!(
            r#"SELECT name, username, display_username, image, banned AS "is_banned: bool", ban_expires, created_at, updated_at,
                      EXISTS (SELECT 1 FROM trip_user_consent WHERE user_id = trip_profile.user_id AND document = 'terms' AND version = ?)
                      AND EXISTS (SELECT 1 FROM trip_user_consent WHERE user_id = trip_profile.user_id AND document = 'privacy' AND version = ?)
                          AS "has_agreed!: bool"
               FROM trip_profile WHERE user_id = ?"#,
            TERMS_VERSION,
            PRIVACY_VERSION,
            user_id
        )
        .fetch_optional(self.database())
        .await?;
        let now = Timestamp::now();
        Ok(row.map(|row| Profile {
            name: row.name,
            username: row.username,
            display_username: row.display_username,
            image: row.image,
            is_banned: row.is_banned && row.ban_expires.is_none_or(|ends_at| ends_at >= now),
            has_agreed: row.has_agreed,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }
}

impl PictureUpdate {
    fn read(fields: Fields<'_>, name: &str) -> Checked<Self> {
        Ok(match (fields.get(name), fields.optional_uuid(name)?) {
            (None, _) => Self::Keep,
            (_, None) => Self::Remove,
            (_, Some(upload_id)) => Self::Replace(upload_id),
        })
    }
}

impl Input for ProfileUpdate {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let too_long = Issue("validation.bioTooLong");
        Ok(Self {
            name: fields.text_or(
                "name",
                2..=40,
                Issue("validation.profileNameTooShort"),
                Issue("validation.profileNameTooLong"),
            )?,
            bio: fields.optional_text_or("bio", MAX_BIO_LENGTH, too_long)?,
            avatar: PictureUpdate::read(fields, "avatarUploadId")?,
            banner: PictureUpdate::read(fields, "bannerUploadId")?,
        })
    }
}

fn profile_not_found() -> TripError {
    TripError::not_found("error.profileNotFound")
}

impl Trip {
    /// Shows the profile of somebody by the name in its address.
    pub async fn public_profile(&self, username: &str, viewer_id: Option<&str>, is_admin: bool) -> Result<PublicProfile> {
        let row = query!(
            r#"SELECT user_id, name, username, image, banner_url, bio, banned AS "is_banned: bool", created_at,
                      EXISTS (SELECT 1 FROM trip_user_block WHERE blocker_id = ? AND blocked_id = profile.user_id) AS "is_blocked!: bool"
               FROM trip_profile AS profile WHERE username = ?"#,
            viewer_id,
            username
        );
        let row = row.fetch_optional(self.database()).await?.ok_or_else(profile_not_found)?;
        Ok(PublicProfile {
            points: self.points(&row.user_id).await?,
            id: row.user_id,
            settings: ProfileSettings {
                name: row.name,
                username: row.username,
                image: row.image,
                banner_url: row.banner_url,
                bio: row.bio,
            },
            created_at: row.created_at,
            is_blocked: row.is_blocked,
            is_banned: is_admin.then_some(row.is_banned),
        })
    }

    /// Finds whose profile has a name in its address.
    pub async fn find_by_username(&self, username: &str) -> Result<String> {
        let user_id = query_scalar!("SELECT user_id FROM trip_profile WHERE username = ?", username);
        user_id.fetch_optional(self.database()).await?.ok_or_else(profile_not_found)
    }

    pub async fn profile_settings(&self, user_id: &str) -> Result<ProfileSettings> {
        let settings = query_as!(
            ProfileSettings,
            "SELECT name, username, image, banner_url, bio FROM trip_profile WHERE user_id = ?",
            user_id
        );
        settings.fetch_optional(self.database()).await?.ok_or_else(profile_not_found)
    }

    /// Saves a profile, and deletes the pictures that it does not show anymore.
    pub async fn update_profile(&self, user_id: &str, update: &ProfileUpdate) -> Result<ProfileSettings> {
        let released = retry(async || {
            let mut transaction = self.database().begin().await?;
            let released = save(&mut transaction, user_id, update).await?;
            transaction.commit().await?;
            Ok(released)
        })
        .await?;
        self.release(released);
        self.profile_settings(user_id).await
    }

    /// Changes the name in the address of a profile. The unique key decides who gets a name that two people want.
    pub async fn change_username(&self, user_id: &str, username: &str) -> Result<ProfileSettings> {
        let current = self.profile_settings(user_id).await?;
        if current.username.as_deref() == Some(username) {
            return Err(TripError::invalid("error.sameUsernameAsCurrent"));
        }
        let changed = query!(
            "UPDATE trip_profile SET username = ?, updated_at = ? WHERE user_id = ?",
            username,
            Timestamp::now(),
            user_id
        );
        match changed.execute(self.database()).await {
            Err(error) if is_duplicate(&error) => return Err(TripError::invalid("error.usernameTaken")),
            changed => changed?,
        };
        self.profile_settings(user_id).await
    }
}

/// Returns the keys of the uploads that the profile does not show anymore. New ones stay locked until the end of the transaction, so that
/// the purge does not delete them in between.
async fn save(connection: &mut MySqlConnection, user_id: &str, update: &ProfileUpdate) -> Result<Vec<String>> {
    let previous = query!(
        "SELECT image, banner_url, banner_upload_id FROM trip_profile WHERE user_id = ? FOR UPDATE",
        user_id
    );
    let previous = previous.fetch_optional(&mut *connection).await?.ok_or_else(profile_not_found)?;
    let image = match &update.avatar {
        PictureUpdate::Keep => previous.image.clone(),
        PictureUpdate::Remove => None,
        PictureUpdate::Replace(id) => Some(lock_upload(connection, id, user_id, PictureKind::Avatar).await?),
    };
    let (banner_url, banner_upload_id) = match &update.banner {
        PictureUpdate::Keep => (previous.banner_url.clone(), previous.banner_upload_id),
        PictureUpdate::Remove => (None, None),
        PictureUpdate::Replace(id) => {
            let url = lock_upload(connection, id, user_id, PictureKind::Banner).await?;
            (Some(url), Some(id.clone()))
        }
    };
    query!(
        "UPDATE trip_profile SET name = ?, bio = ?, image = ?, banner_url = ?, banner_upload_id = ?, updated_at = ? WHERE user_id = ?",
        update.name,
        update.bio,
        image,
        banner_url,
        banner_upload_id,
        Timestamp::now(),
        user_id
    )
    .execute(&mut *connection)
    .await?;

    let replaced = [(previous.image, image), (previous.banner_url, banner_url)];
    let replaced = replaced.into_iter().filter(|(before, after)| before != after);
    let urls: Vec<_> = replaced.filter_map(|(before, _)| before).collect();
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let mut keys: QueryBuilder<MySql> = QueryBuilder::new("SELECT `key` FROM trip_upload WHERE owner_id = ");
    keys.push_bind(user_id).push(" AND url IN ");
    push_list(&mut keys, &urls);
    Ok(keys.build_query_scalar().fetch_all(connection).await?)
}

/// Finds the address of a picture that somebody uploaded for a purpose.
async fn lock_upload(connection: &mut MySqlConnection, upload_id: &str, owner_id: &str, kind: PictureKind) -> Result<String> {
    let url = query_scalar!(
        "SELECT url FROM trip_upload WHERE id = ? AND owner_id = ? AND kind = ? FOR UPDATE",
        upload_id,
        owner_id,
        kind
    );
    let url = url.fetch_optional(connection).await?;
    url.ok_or_else(|| TripError::invalid("error.uploadNotFound"))
}

/// Reads the name that is part of the address of a profile.
pub fn read_username(fields: Fields<'_>) -> Checked<String> {
    let username = fields.get("username").and_then(|username| username.as_str()).ok_or(INVALID)?;
    let username = trim(username).to_lowercase();
    let is_allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.');
    match username.chars().count() {
        ..MIN_USERNAME_LENGTH => Err(Issue("validation.usernameTooShort")),
        length if length > MAX_USERNAME_LENGTH => Err(Issue("validation.usernameTooLong")),
        _ if !username.bytes().all(is_allowed) => Err(Issue("validation.usernamePattern")),
        _ => Ok(username),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.usernameLength", [MIN_USERNAME_LENGTH, MAX_USERNAME_LENGTH]);
        assert_agreed("trip.profileBioLength", MAX_BIO_LENGTH);
    }
}
