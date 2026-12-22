use axum::http::HeaderMap;
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::FromRow;

use crate::{Auth, AuthError, session::serialize_millis, session::serialize_optional_millis};

/// Fields that only administrators may change.
const PROTECTED_FIELDS: [&str; 4] = ["role", "banned", "banReason", "banExpires"];

#[derive(Clone, Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    pub email_verified: bool,
    pub image: Option<String>,
    #[serde(serialize_with = "serialize_millis")]
    pub created_at: DateTime<Utc>,
    #[serde(serialize_with = "serialize_millis")]
    pub updated_at: DateTime<Utc>,
    pub role: Option<String>,
    pub banned: Option<bool>,
    pub ban_reason: Option<String>,
    #[serde(serialize_with = "serialize_optional_millis")]
    pub ban_expires: Option<DateTime<Utc>>,
}

/// What users may change about themselves. `None` leaves a field as it is.
#[derive(Debug, PartialEq)]
pub(crate) struct UserChanges {
    name: Option<String>,
    image: Option<ProfileImage>,
}

#[derive(Debug, PartialEq)]
enum ProfileImage {
    Removed,
    At(String),
}

impl UserChanges {
    pub(crate) fn parse(body: &Map<String, Value>) -> Result<Self, AuthError> {
        if body.contains_key("email") {
            return Err(AuthError::EmailNotUpdatable);
        }
        if let Some(field) = PROTECTED_FIELDS.iter().find(|field| body.contains_key(**field)) {
            return Err(AuthError::FieldNotAllowed((*field).to_owned()));
        }
        let name = match body.get("name") {
            None => None,
            Some(Value::String(name)) => Some(name.clone()),
            Some(_) => return Err(AuthError::InvalidInput("name must be a string".to_owned())),
        };
        let image = match body.get("image") {
            None => None,
            Some(Value::Null) => Some(ProfileImage::Removed),
            Some(Value::String(image)) => Some(ProfileImage::At(image.clone())),
            Some(_) => return Err(AuthError::InvalidInput("image must be a string".to_owned())),
        };
        if name.is_none() && image.is_none() {
            return Err(AuthError::InvalidInput("No fields to update".to_owned()));
        }
        Ok(Self { name, image })
    }
}

impl Auth {
    /// Changes the signed-in user and returns the token of their session.
    pub(crate) async fn update_user(&self, headers: &HeaderMap, changes: UserChanges) -> Result<String, AuthError> {
        let current = self.require_session(headers).await?;
        let is_image_changed = changes.image.is_some();
        let image = match changes.image {
            Some(ProfileImage::At(url)) => Some(url),
            Some(ProfileImage::Removed) | None => None,
        };
        sqlx::query!(
            "UPDATE user SET name = COALESCE(?, name), image = IF(?, ?, image), updated_at = ? WHERE id = ?",
            changes.name,
            is_image_changed,
            image,
            Utc::now(),
            current.user.id
        )
        .execute(&self.pool)
        .await?;
        Ok(current.session.token)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parse(body: &Value) -> Result<UserChanges, AuthError> {
        UserChanges::parse(body.as_object().unwrap())
    }

    #[test]
    fn accepts_the_name_and_the_image() {
        let changes = parse(&json!({ "name": "a", "image": null, "unknown": 1 })).unwrap();
        assert_eq!((changes.name.as_deref(), changes.image), (Some("a"), Some(ProfileImage::Removed)));
    }

    #[test]
    fn refuses_everything_users_must_not_change() {
        assert!(matches!(
            parse(&json!({ "name": "a", "email": "b" })),
            Err(AuthError::EmailNotUpdatable)
        ));
        assert!(matches!(parse(&json!({ "role": "admin" })), Err(AuthError::FieldNotAllowed(field)) if field == "role"));
        assert!(matches!(parse(&json!({ "unknown": 1 })), Err(AuthError::InvalidInput(_))));
        assert!(matches!(parse(&json!({ "name": 1 })), Err(AuthError::InvalidInput(_))));
    }
}
