use chrono::{DateTime, TimeDelta, Utc};
use http::HeaderMap;
use serde::Serialize;

use crate::{Auth, AuthError};

const SESSION_COOKIE: &str = "session_token";
const DO_NOT_REMEMBER_COOKIE: &str = "dont_remember";
const SESSION_LIFETIME: TimeDelta = TimeDelta::days(7);
const SESSION_UPDATE_AGE: TimeDelta = TimeDelta::days(1);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub token: String,
    pub user_id: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    pub image: Option<String>,
    pub role: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionWithUser {
    pub session: Session,
    pub user: User,
}

impl Auth {
    /// Resolves the session of a request, extending it once it is more than a day old.
    pub async fn session(&self, headers: &HeaderMap) -> Result<Option<SessionWithUser>, AuthError> {
        let Some(token) = self.config.signed_cookie(headers, SESSION_COOKIE) else {
            return Ok(None);
        };
        let Some(mut found) = self.find_session(&token).await? else {
            return Ok(None);
        };

        let now = Utc::now();
        if found.session.expires_at < now {
            sqlx::query!("DELETE FROM session WHERE token = ?", token)
                .execute(&self.pool)
                .await?;
            return Ok(None);
        }

        let is_remembered = self.config.signed_cookie(headers, DO_NOT_REMEMBER_COOKIE).is_none();
        if is_remembered && found.session.expires_at - SESSION_LIFETIME + SESSION_UPDATE_AGE <= now {
            found.session.expires_at = now + SESSION_LIFETIME;
            sqlx::query!(
                "UPDATE session SET expires_at = ?, updated_at = ? WHERE token = ?",
                found.session.expires_at,
                now,
                token
            )
            .execute(&self.pool)
            .await?;
        }
        Ok(Some(found))
    }

    async fn find_session(&self, token: &str) -> Result<Option<SessionWithUser>, AuthError> {
        let row = sqlx::query!(
            r"
            SELECT session.id, session.token, session.user_id, session.expires_at,
                   user.name, user.email, user.image, user.role
            FROM session
            JOIN user ON user.id = session.user_id
            WHERE session.token = ?
            ",
            token
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|row| SessionWithUser {
            user: User {
                id: row.user_id.clone(),
                name: row.name,
                email: row.email,
                image: row.image,
                role: row.role,
            },
            session: Session {
                id: row.id,
                token: row.token,
                user_id: row.user_id,
                expires_at: row.expires_at,
            },
        }))
    }
}
