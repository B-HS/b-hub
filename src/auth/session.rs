use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, header::USER_AGENT};
use chrono::TimeDelta;
use serde::Serialize;

use super::{Auth, AuthError, User, random};
use crate::{error::retry_locked, extract::first_address, time::Timestamp};

pub const SESSION_COOKIE: &str = "session_token";
/// Holds the same session as [`SESSION_COOKIE`], for handing users over to sites on other domains.
pub const HOST_SESSION_COOKIE: &str = "hub.session";
const SESSION_DATA_COOKIE: &str = "session_data";
const DO_NOT_REMEMBER_COOKIE: &str = "dont_remember";
/// Holds the session of an administrator who looks at the site as somebody else.
const OWN_SESSION_COOKIE: &str = "admin_session";
pub const SESSION_LIFETIME: Duration = Duration::from_hours(7 * 24);
pub const SESSION_LIFETIME_DELTA: TimeDelta = TimeDelta::days(7);
pub const SESSION_UPDATE_AGE: TimeDelta = TimeDelta::days(1);
const FRESH_SESSION_AGE: TimeDelta = TimeDelta::days(1);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub token: String,
    pub user_id: String,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub impersonated_by: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SessionWithUser {
    pub session: Session,
    pub user: User,
}

/// A session as it is stored, with settings of the user that only the session itself is told about.
struct StoredSession {
    current: SessionWithUser,
    timezone: String,
}

pub struct NewSession<'a> {
    pub user_id: &'a str,
    pub lifetime: TimeDelta,
    /// The administrator who uses the session to look at the site as the user.
    pub impersonated_by: Option<&'a str>,
    pub headers: &'a HeaderMap,
}

/// The outcome of looking up the session of a request.
pub enum Lookup {
    /// The request has no session cookie.
    Anonymous,
    /// The cookie belongs to a session that no longer exists.
    Ended,
    Active {
        found: Box<SessionWithUser>,
        /// The time zone in which the user lives.
        timezone: String,
        is_extended: bool,
    },
}

/// Whether somebody has signed in so recently that they may change what keeps others out.
pub fn is_fresh(signed_in_at: Timestamp) -> bool {
    Timestamp::now() - signed_in_at < FRESH_SESSION_AGE
}

impl Auth {
    /// Resolves the session of a request. It is not extended here, because the browser would not hear about it:
    /// only looking up the session itself also renews the cookie.
    pub async fn session(&self, headers: &HeaderMap) -> Result<Option<SessionWithUser>, AuthError> {
        match self.look_up_session(headers, false).await? {
            Lookup::Active { found, .. } => Ok(Some(*found)),
            Lookup::Anonymous | Lookup::Ended => Ok(None),
        }
    }

    pub async fn require_session(&self, headers: &HeaderMap) -> Result<SessionWithUser, AuthError> {
        self.session(headers).await?.ok_or(AuthError::Unauthorized)
    }

    /// Resolves the session of a request that is only allowed shortly after signing in.
    pub async fn require_fresh_session(&self, headers: &HeaderMap) -> Result<SessionWithUser, AuthError> {
        let current = self.require_session(headers).await?;
        if !is_fresh(current.session.created_at) {
            return Err(AuthError::SessionNotFresh);
        }
        Ok(current)
    }

    /// Finds the session in the cookie of this host alone. Only that one is handed over to the sites on other domains.
    pub async fn host_session(&self, headers: &HeaderMap) -> Result<Option<SessionWithUser>, AuthError> {
        let Some(token) = self.config.signed_host_cookie(headers, HOST_SESSION_COOKIE) else {
            return Ok(None);
        };
        let found = self.find_session(&token).await?.map(|stored| stored.current);
        Ok(found.filter(|found| found.session.expires_at > Timestamp::now()))
    }

    /// Creates the cookies for a session that has just begun. The sites of the sessions that the browser had before follow the new one,
    /// so that signing out still ends all of them. Only somebody on the way to a site gets the cookie of this host for the first time.
    pub async fn hand_over_session(&self, headers: &HeaderMap, token: &str, is_handover: bool) -> Result<Vec<HeaderValue>, AuthError> {
        let own = self.config.signed_host_cookie(headers, HOST_SESSION_COOKIE);
        let shared = self
            .config
            .signed_cookie(headers, SESSION_COOKIE)
            .filter(|shared| own.as_ref() != Some(shared));
        let mut cookies = vec![self.session_cookie(token)];
        let is_followed = match own {
            Some(previous) => retry_locked(|| self.replace_session(&previous, token, is_handover)).await?,
            None => false,
        };
        if let Some(previous) = shared {
            retry_locked(|| self.replace_session(&previous, token, false)).await?;
        }
        if is_handover || is_followed {
            cookies.push(self.host_session_cookie(token));
        }
        Ok(cookies)
    }

    /// Ends a session and gives its sites to another one of the same user. A session of somebody else is left alone, or ends with its
    /// sites. Returns whether the user is the same.
    async fn replace_session(&self, previous: &str, token: &str, ends_others: bool) -> sqlx::Result<bool> {
        let mut transaction = self.pool.begin().await?;
        let sessions = sqlx::query!(
            r#"SELECT previous.id AS previous_id, current.id AS current_id, previous.user_id = current.user_id AS "is_same_user!: bool"
               FROM session AS previous JOIN session AS current ON current.token = ?
               WHERE previous.token = ? AND previous.id <> current.id FOR UPDATE"#,
            token,
            previous
        )
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(sessions) = sessions else { return Ok(false) };
        if sessions.is_same_user {
            sqlx::query!(
                "UPDATE site_session SET hub_session_id = ? WHERE hub_session_id = ?",
                sessions.current_id,
                sessions.previous_id
            )
            .execute(&mut *transaction)
            .await?;
        }
        if sessions.is_same_user || ends_others {
            sqlx::query!("DELETE FROM session WHERE id = ?", sessions.previous_id)
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(sessions.is_same_user)
    }

    pub fn host_session_cookie(&self, token: &str) -> HeaderValue {
        self.config.signed_host_cookie_header(HOST_SESSION_COOKIE, token, SESSION_LIFETIME)
    }

    /// Renews the cookie of this host if the browser has one for the session.
    pub fn renewed_host_cookie(&self, headers: &HeaderMap, token: &str) -> Option<HeaderValue> {
        let own = self.config.signed_host_cookie(headers, HOST_SESSION_COOKIE)?;
        (own == token).then(|| self.host_session_cookie(token))
    }

    /// Finds the session of a request, and extends it once it is more than a day old.
    pub async fn look_up_session(&self, headers: &HeaderMap, may_extend: bool) -> Result<Lookup, AuthError> {
        let Some(token) = self.config.signed_cookie(headers, SESSION_COOKIE) else {
            return Ok(Lookup::Anonymous);
        };
        let Some(StoredSession {
            current: mut found,
            timezone,
        }) = self.find_session(&token).await?
        else {
            return Ok(Lookup::Ended);
        };

        let now = Timestamp::now();
        if found.session.expires_at < now {
            self.delete_session(&token).await?;
            return Ok(Lookup::Ended);
        }

        let is_old = found.session.expires_at - SESSION_LIFETIME_DELTA + SESSION_UPDATE_AGE <= now;
        // A site that extended the session could not renew the cookie of the hub, so that is still due.
        let is_extended_elsewhere =
            found.session.updated_at + SESSION_UPDATE_AGE <= now && found.session.expires_at <= now + SESSION_LIFETIME_DELTA;
        let is_due = is_old || is_extended_elsewhere;
        let is_extended = may_extend && is_due && self.config.signed_cookie(headers, DO_NOT_REMEMBER_COOKIE).is_none();
        if is_extended {
            found.session.expires_at = now + SESSION_LIFETIME_DELTA;
            found.session.updated_at = now;
            sqlx::query!(
                "UPDATE session SET expires_at = ?, updated_at = ? WHERE token = ?",
                found.session.expires_at,
                now,
                token
            )
            .execute(&self.pool)
            .await?;
        }
        Ok(Lookup::Active {
            found: Box::new(found),
            timezone,
            is_extended,
        })
    }

    /// Creates a session for a user who just proved their identity.
    pub async fn create_session(&self, user_id: &str, headers: &HeaderMap) -> Result<String, AuthError> {
        let session = self
            .insert_session(NewSession {
                user_id,
                lifetime: SESSION_LIFETIME_DELTA,
                impersonated_by: None,
                headers,
            })
            .await?;
        Ok(session.token)
    }

    pub async fn insert_session(&self, new: NewSession<'_>) -> Result<Session, AuthError> {
        let now = Timestamp::now();
        let user_agent = new.headers.get(USER_AGENT).and_then(|agent| agent.to_str().ok());
        let session = Session {
            id: random::id(),
            token: random::id(),
            user_id: new.user_id.to_owned(),
            expires_at: now + new.lifetime,
            created_at: now,
            updated_at: now,
            ip_address: Some(client_ip(new.headers).unwrap_or_default().to_owned()),
            user_agent: Some(user_agent.unwrap_or_default().to_owned()),
            impersonated_by: new.impersonated_by.map(str::to_owned),
        };
        sqlx::query!(
            "INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at, ip_address, user_agent, impersonated_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            session.id,
            session.token,
            session.user_id,
            session.expires_at,
            session.created_at,
            session.updated_at,
            session.ip_address,
            session.user_agent,
            session.impersonated_by
        )
        .execute(&self.pool)
        .await?;
        Ok(session)
    }

    /// Creates the cookies for looking at the site as somebody else. One of them remembers the own session.
    pub fn impersonation_cookies(&self, headers: &HeaderMap, own_token: &str, token: &str) -> [HeaderValue; 4] {
        let is_temporary = self.config.signed_cookie(headers, DO_NOT_REMEMBER_COOKIE).unwrap_or_default();
        let own_session = format!("{own_token}:{is_temporary}");
        [
            self.config.expired_cookie_header(SESSION_DATA_COOKIE),
            self.config
                .signed_cookie_header(OWN_SESSION_COOKIE, &own_session, Some(SESSION_LIFETIME)),
            self.config.signed_cookie_header(SESSION_COOKIE, token, None),
            self.config.signed_cookie_header(DO_NOT_REMEMBER_COOKIE, "true", None),
        ]
    }

    /// Finds the session that a user had before impersonating somebody else, with the cookies that restore it.
    pub async fn own_session(&self, headers: &HeaderMap, user_id: &str) -> Result<Option<(SessionWithUser, [HeaderValue; 3])>, AuthError> {
        let Some(cookie) = self.config.signed_cookie(headers, OWN_SESSION_COOKIE) else {
            return Ok(None);
        };
        let (token, is_temporary) = own_session_token(&cookie);
        let found = self.find_session(token).await?.map(|stored| stored.current);
        let Some(own) = found.filter(|own| own.user.id == user_id && own.session.expires_at > Timestamp::now()) else {
            return Ok(None);
        };
        let restored = if is_temporary.is_empty() {
            [
                self.session_cookie(token),
                self.config.expired_cookie_header(DO_NOT_REMEMBER_COOKIE),
            ]
        } else {
            [
                self.config.signed_cookie_header(SESSION_COOKIE, token, None),
                self.config.signed_cookie_header(DO_NOT_REMEMBER_COOKIE, "true", None),
            ]
        };
        let [session, temporary] = restored;
        Ok(Some((
            own,
            [session, temporary, self.config.expired_cookie_header(OWN_SESSION_COOKIE)],
        )))
    }

    /// Ends every session that a request has a cookie for, and returns the cookies that make the browser forget them. An administrator
    /// who looks at the site as somebody else has one of their own next to that.
    pub async fn sign_out(&self, headers: &HeaderMap) -> Result<Vec<HeaderValue>, AuthError> {
        let mut cookies = Vec::from(self.expired_session_cookies());
        if let Some(token) = self.config.signed_cookie(headers, SESSION_COOKIE) {
            self.delete_session(&token).await?;
        }
        if let Some(cookie) = self.config.signed_cookie(headers, OWN_SESSION_COOKIE) {
            self.delete_session(own_session_token(&cookie).0).await?;
            cookies.push(self.config.expired_cookie_header(OWN_SESSION_COOKIE));
        }
        if let Some(token) = self.config.signed_host_cookie(headers, HOST_SESSION_COOKIE) {
            self.delete_session(&token).await?;
            cookies.push(self.config.host_cookie(HOST_SESSION_COOKIE).expire());
        }
        Ok(cookies)
    }

    pub fn session_cookie(&self, token: &str) -> HeaderValue {
        self.config.signed_cookie_header(SESSION_COOKIE, token, Some(SESSION_LIFETIME))
    }

    pub fn expired_session_cookies(&self) -> [HeaderValue; 3] {
        [SESSION_COOKIE, SESSION_DATA_COOKIE, DO_NOT_REMEMBER_COOKIE].map(|name| self.config.expired_cookie_header(name))
    }

    /// Lists the sessions of a user, including those that have expired.
    pub async fn sessions(&self, user_id: &str) -> Result<Vec<Session>, AuthError> {
        Ok(sqlx::query_as!(
            Session,
            "SELECT id, token, user_id, expires_at, created_at, updated_at, ip_address, user_agent, impersonated_by
             FROM session WHERE user_id = ? ORDER BY created_at DESC, id",
            user_id
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn revoke_session(&self, user_id: &str, token: &str) -> Result<(), AuthError> {
        sqlx::query!("DELETE FROM session WHERE user_id = ? AND token = ?", user_id, token)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Ends all sessions of a user, except for the one to keep.
    pub async fn revoke_sessions(&self, user_id: &str, kept_token: Option<&str>) -> Result<(), AuthError> {
        sqlx::query!("DELETE FROM session WHERE user_id = ? AND NOT token <=> ?", user_id, kept_token)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_session(&self, token: &str) -> Result<(), AuthError> {
        sqlx::query!("DELETE FROM session WHERE token = ?", token)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Finds a session that still counts by what other tables know about it.
    pub async fn session_of(&self, user_id: &str, session_id: &str) -> Result<Option<SessionWithUser>, AuthError> {
        let token = sqlx::query_scalar!(
            "SELECT token FROM session WHERE id = ? AND user_id = ? AND expires_at > ?",
            session_id,
            user_id,
            Timestamp::now()
        )
        .fetch_optional(&self.pool)
        .await?;
        match token {
            Some(token) => Ok(self.find_session(&token).await?.map(|stored| stored.current)),
            None => Ok(None),
        }
    }

    async fn find_session(&self, token: &str) -> Result<Option<StoredSession>, AuthError> {
        let row = sqlx::query!(
            r#"
            SELECT session.id, session.token, session.user_id, session.expires_at, session.created_at, session.updated_at,
                   session.ip_address, session.user_agent, session.impersonated_by,
                   user.name, user.email, user.email_verified AS "email_verified: bool", user.image,
                   user.created_at AS user_created_at, user.updated_at AS user_updated_at,
                   user.role, user.banned AS "banned: bool", user.ban_reason, user.ban_expires, user.timezone
            FROM session
            JOIN user ON user.id = session.user_id
            WHERE session.token = ?
            "#,
            token
        )
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|row| StoredSession {
            current: SessionWithUser {
                user: User {
                    id: row.user_id.clone(),
                    name: row.name,
                    email: row.email,
                    email_verified: row.email_verified,
                    image: row.image,
                    created_at: row.user_created_at,
                    updated_at: row.user_updated_at,
                    role: row.role,
                    banned: row.banned,
                    ban_reason: row.ban_reason,
                    ban_expires: row.ban_expires,
                },
                session: Session {
                    id: row.id,
                    token: row.token,
                    user_id: row.user_id,
                    expires_at: row.expires_at,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                    ip_address: row.ip_address,
                    user_agent: row.user_agent,
                    impersonated_by: row.impersonated_by,
                },
            },
            timezone: row.timezone,
        }))
    }
}

/// Reads what [`Auth::impersonation_cookies`] remembers: a token, and whether its cookie ends with the browser session.
fn own_session_token(cookie: &str) -> (&str, &str) {
    cookie.split_once(':').unwrap_or((cookie, ""))
}

pub fn client_ip(headers: &HeaderMap) -> Option<&str> {
    first_address(headers.get("x-forwarded-for")?.to_str().ok()?)
}
