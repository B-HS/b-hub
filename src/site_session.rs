use axum::http::{HeaderMap, HeaderValue};
use serde::Serialize;
use sqlx::{MySqlConnection, MySqlPool};

use crate::{
    access::{self, Action, Resource, Role},
    auth::{Auth, HandedOver, Lookup, SESSION_LIFETIME, SESSION_LIFETIME_DELTA, SESSION_UPDATE_AGE, SessionWithUser, User, is_fresh},
    error::{Result, retry_locked},
    mask::masked,
    site::{Site, SiteAddress},
    time::Timestamp,
    token,
};

/// Which user of the hub a page was shown to, as the mark that it was given. Another tab may have signed in as somebody else meanwhile.
const HUB_VIEWER_HEADER: &str = "x-hub-viewer";
const MARK_LENGTH: usize = 32;
/// How many sessions are deleted at once, so that nobody waits for long.
const PURGED_AT_ONCE: u32 = 1000;

/// Whoever is signed in at a site.
#[derive(Clone, Debug)]
pub enum SignedIn {
    /// Somebody who came through the hub.
    Hub(Box<Visitor>),
    /// Somebody who knew the password of an account of the application.
    Account(AccountSession),
}

/// Being signed in to an account of an application. Nobody administers anything with that, even if the account is linked to a user of
/// the hub who may.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSession {
    pub account_id: String,
    /// When the session ends unless it is used until then.
    pub expires_at: Timestamp,
}

/// Somebody who is signed in at a site as a user of the hub.
#[derive(Clone, Debug)]
pub struct Visitor {
    pub user: User,
    /// When the user proved who they are, for what is only allowed shortly after that.
    pub signed_in_at: Timestamp,
    /// When the session ends unless it is used until then.
    pub expires_at: Timestamp,
    /// Whether this is an administrator who only looks at the site as the user.
    pub is_impersonated: bool,
}

impl From<SessionWithUser> for Visitor {
    fn from(SessionWithUser { session, user }: SessionWithUser) -> Self {
        Self {
            user,
            signed_in_at: session.created_at,
            expires_at: session.expires_at,
            is_impersonated: session.impersonated_by.is_some(),
        }
    }
}

/// What a page shows somebody about the user of the hub that they are, before they link an account to it.
#[derive(Serialize)]
pub struct HubIdentity {
    name: String,
    email: String,
    /// What the page sends back with a change, so that nobody changes the account of somebody else who has signed in since.
    mark: String,
}

impl SignedIn {
    /// Missing for those who signed in with an account of the application itself.
    pub fn identity(&self, site: Site) -> Option<HubIdentity> {
        match self {
            Self::Hub(visitor) => Some(visitor.identity(site)),
            Self::Account(_) => None,
        }
    }
}

impl Visitor {
    pub fn identity(&self, site: Site) -> HubIdentity {
        HubIdentity {
            name: self.user.name.clone(),
            email: masked(&self.user.email),
            mark: self.mark(site),
        }
    }

    /// Only somebody who has just proved who they are may change who gets into an account.
    pub fn is_fresh(&self) -> bool {
        is_fresh(self.signed_in_at)
    }

    pub fn can(&self, resource: Resource, action: Action) -> bool {
        access::allows(self.user.role.as_deref(), resource, action)
    }

    /// Tells users of the hub apart on the pages of a site, which must not learn the identifiers. Those are random, so nobody finds one
    /// by trying.
    pub fn mark(&self, site: Site) -> String {
        let mut mark = token::hash(&format!("viewer:{}:{}", site.name(), self.user.id));
        mark.truncate(MARK_LENGTH);
        mark
    }

    /// Whether a request comes from a page that was shown to somebody else. One that does not say so is let through.
    pub fn is_replaced(&self, site: Site, headers: &HeaderMap) -> bool {
        headers
            .get(HUB_VIEWER_HEADER)
            .is_some_and(|shown_to| shown_to != self.mark(site).as_str())
    }

    /// The role that the pages of a site know. Whoever manages the application is an administrator there.
    pub fn role_for(&self, resource: Resource) -> &'static str {
        let role = if self.can(resource, Action::Write) {
            Role::Admin
        } else {
            Role::User
        };
        role.name()
    }
}

impl SignedIn {
    pub fn into_visitor(self) -> Option<Visitor> {
        match self {
            Self::Hub(visitor) => Some(*visitor),
            Self::Account(_) => None,
        }
    }

    /// The role that the pages of a site know.
    pub fn role_for(&self, resource: Resource) -> &'static str {
        match self {
            Self::Hub(visitor) => visitor.role_for(resource),
            Self::Account(_) => Role::User.name(),
        }
    }

    pub const fn expires_at(&self) -> Timestamp {
        match self {
            Self::Hub(visitor) => visitor.expires_at,
            Self::Account(session) => session.expires_at,
        }
    }

    fn extend_to(&mut self, expires_at: Timestamp) {
        match self {
            Self::Hub(visitor) => visitor.expires_at = expires_at,
            Self::Account(session) => session.expires_at = expires_at,
        }
    }
}

/// What the cookies of a request stand for, and those that the browser should get for them.
#[derive(Default)]
pub struct Found {
    pub signed_in: Option<SignedIn>,
    pub cookies: Vec<HeaderValue>,
}

/// The sessions at the sites. That of a user of the hub hangs on their session there and ends with it. That of an account stands on its
/// own. A site below the shared domain has neither, because browsers send it the one of the hub.
#[derive(Clone)]
pub struct SiteSessions {
    database: MySqlPool,
    auth: Auth,
}

impl SiteSessions {
    pub fn new(database: MySqlPool, auth: Auth) -> Self {
        Self { database, auth }
    }

    /// Finds who is signed in with the hub.
    #[cfg(test)]
    pub async fn visitor(&self, address: &SiteAddress, headers: &HeaderMap) -> Result<Option<Visitor>> {
        let found = self.look_up(address, headers, false).await?;
        Ok(found.signed_in.and_then(SignedIn::into_visitor))
    }

    /// Finds who is signed in and extends the session once it is more than a day old. Only answers that pass the cookies on may do that.
    pub async fn look_up(&self, address: &SiteAddress, headers: &HeaderMap, may_extend: bool) -> Result<Found> {
        if address.site.shares_hub_session() {
            return self.look_up_shared(headers, may_extend).await;
        }
        let cookie = address.session_cookie();
        let Some(token) = cookie.read(headers) else {
            return Ok(Found::default());
        };
        let token_hash = token::hash(&token);
        let Some(mut signed_in) = self.find(address.site, &token_hash).await? else {
            return Ok(Found {
                signed_in: None,
                cookies: vec![cookie.expire()],
            });
        };
        let mut cookies = Vec::new();
        let now = Timestamp::now();
        if may_extend && signed_in.expires_at() - SESSION_LIFETIME_DELTA + SESSION_UPDATE_AGE <= now {
            signed_in.extend_to(now + SESSION_LIFETIME_DELTA);
            retry_locked(|| self.extend(&token_hash, signed_in.expires_at())).await?;
            cookies.push(cookie.set(&token, SESSION_LIFETIME));
        }
        Ok(Found {
            signed_in: Some(signed_in),
            cookies,
        })
    }

    async fn look_up_shared(&self, headers: &HeaderMap, may_extend: bool) -> Result<Found> {
        Ok(match self.auth.look_up_session(headers, may_extend).await? {
            Lookup::Anonymous => Found::default(),
            Lookup::Ended => Found {
                signed_in: None,
                cookies: self.auth.expired_session_cookies().into(),
            },
            Lookup::Active { found, is_extended, .. } => Found {
                cookies: is_extended
                    .then(|| self.auth.session_cookie(&found.session.token))
                    .into_iter()
                    .collect(),
                signed_in: Some(SignedIn::Hub(Box::new((*found).into()))),
            },
        })
    }

    async fn find(&self, site: Site, token_hash: &str) -> sqlx::Result<Option<SignedIn>> {
        let now = Timestamp::now();
        let row = sqlx::query!(
            r#"
            SELECT site_session.expires_at, site_session.account_id, session.created_at AS "signed_in_at?", session.impersonated_by,
                   user.id AS "id?", user.name AS "name?", user.email AS "email?", user.email_verified AS "email_verified?: bool",
                   user.image, user.created_at AS "created_at?", user.updated_at AS "updated_at?", user.role,
                   user.banned AS "banned: bool", user.ban_reason, user.ban_expires
            FROM site_session
            LEFT JOIN session ON session.id = site_session.hub_session_id
            LEFT JOIN user ON user.id = site_session.user_id
            WHERE site_session.token_hash = ? AND site_session.site = ? AND site_session.expires_at > ?
              AND (site_session.account_id IS NOT NULL OR session.expires_at > ?)
            "#,
            token_hash,
            site.name(),
            now,
            now
        )
        .fetch_optional(&self.database)
        .await?;
        Ok(row.and_then(|row| {
            if let Some(account_id) = row.account_id {
                return Some(SignedIn::Account(AccountSession {
                    account_id,
                    expires_at: row.expires_at,
                }));
            }
            let user = User {
                id: row.id?,
                name: row.name?,
                email: row.email?,
                email_verified: row.email_verified?,
                image: row.image,
                created_at: row.created_at?,
                updated_at: row.updated_at?,
                role: row.role,
                banned: row.banned,
                ban_reason: row.ban_reason,
                ban_expires: row.ban_expires,
            };
            Some(SignedIn::Hub(Box::new(Visitor {
                user,
                signed_in_at: row.signed_in_at?,
                expires_at: row.expires_at,
                is_impersonated: row.impersonated_by.is_some(),
            })))
        }))
    }

    /// If there is a session of the hub, it has to last as long, or it would take this one with it.
    async fn extend(&self, token_hash: &str, expires_at: Timestamp) -> sqlx::Result<()> {
        sqlx::query!(
            "UPDATE site_session LEFT JOIN session ON session.id = site_session.hub_session_id
             SET site_session.expires_at = ?, session.expires_at = GREATEST(session.expires_at, ?)
             WHERE site_session.token_hash = ?",
            expires_at,
            expires_at,
            token_hash
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Signs a user of the hub in at a site, instead of whoever the browser was there before. Returns nothing if the session of the hub has ended
    /// in the meantime.
    pub async fn create(&self, address: &SiteAddress, arrived: &HandedOver, headers: &HeaderMap) -> Result<Option<HeaderValue>> {
        let cookie = address.session_cookie();
        let previous = address.session_hash(headers);
        let token = token::generate();
        let token_hash = token::hash(&token);
        let is_created = retry_locked(|| self.insert(address.site, arrived, &token_hash, previous.as_deref())).await?;
        Ok(is_created.then(|| cookie.set(&token, SESSION_LIFETIME)))
    }

    async fn insert(&self, site: Site, arrived: &HandedOver, token_hash: &str, previous: Option<&str>) -> sqlx::Result<bool> {
        let (user, session) = (&arrived.current.user, &arrived.current.session);
        let expires_at = Timestamp::now() + SESSION_LIFETIME_DELTA;
        let mut transaction = self.database.begin().await?;
        let found = sqlx::query_scalar!(
            "SELECT id FROM session WHERE id = ? AND user_id = ? FOR UPDATE",
            session.id,
            user.id
        )
        .fetch_optional(&mut *transaction)
        .await?;
        if found.is_none() {
            return Ok(false);
        }
        sqlx::query!(
            "UPDATE session SET expires_at = GREATEST(expires_at, ?) WHERE id = ?",
            expires_at,
            session.id
        )
        .execute(&mut *transaction)
        .await?;
        if let Some(previous) = previous {
            sqlx::query!("DELETE FROM site_session WHERE token_hash = ? AND site = ?", previous, site.name())
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::query!(
            "INSERT INTO site_session (token_hash, site, user_id, hub_session_id, expires_at) VALUES (?, ?, ?, ?, ?)",
            token_hash,
            site.name(),
            user.id,
            session.id,
            expires_at
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Signs somebody in who knew the password of an account. Whoever the browser was there before is signed out as by [`Self::sign_out`],
    /// or the next one to sign out would leave them behind at the hub.
    pub async fn create_for_account(&self, address: &SiteAddress, account_id: &str, headers: &HeaderMap) -> Result<HeaderValue> {
        let previous = address.session_hash(headers);
        let token = token::generate();
        let token_hash = token::hash(&token);
        retry_locked(|| self.insert_for_account(address.site, account_id, &token_hash, previous.as_deref())).await?;
        Ok(address.session_cookie().set(&token, SESSION_LIFETIME))
    }

    async fn insert_for_account(&self, site: Site, account_id: &str, token_hash: &str, previous: Option<&str>) -> sqlx::Result<()> {
        let mut transaction = self.database.begin().await?;
        if let Some(previous) = previous {
            end(&mut transaction, site, previous).await?;
        }
        sqlx::query!(
            "INSERT INTO site_session (token_hash, site, account_id, expires_at) VALUES (?, ?, ?, ?)",
            token_hash,
            site.name(),
            account_id,
            Timestamp::now() + SESSION_LIFETIME_DELTA
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }

    /// Ends the session of a visitor. If it is one of the hub, those at all other sites in the same browser end with it. Returns the
    /// cookies that make the browser forget the one here.
    pub async fn sign_out(&self, address: &SiteAddress, headers: &HeaderMap) -> Result<Vec<HeaderValue>> {
        if address.site.shares_hub_session() {
            return Ok(self.auth.sign_out(headers).await?);
        }
        if let Some(token_hash) = address.session_hash(headers) {
            retry_locked(async || {
                let mut transaction = self.database.begin().await?;
                end(&mut transaction, address.site, &token_hash).await?;
                transaction.commit().await
            })
            .await?;
        }
        Ok(vec![address.session_cookie().expire()])
    }
}

/// Ends a session of either kind. One of the hub takes all that hang on it along.
async fn end(connection: &mut MySqlConnection, site: Site, token_hash: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM session WHERE id = (SELECT hub_session_id FROM site_session WHERE token_hash = ? AND site = ?)",
        token_hash,
        site.name()
    )
    .execute(&mut *connection)
    .await?;
    sqlx::query!(
        "DELETE FROM site_session WHERE token_hash = ? AND site = ?",
        token_hash,
        site.name()
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Signs everybody out who knew the password of an account, except for the session with the hash to keep. This belongs in the
/// transaction that changes the password or deletes the account, because the database does not know what the account is.
pub async fn end_all_of_account(connection: &mut MySqlConnection, site: Site, account_id: &str, kept: Option<&str>) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM site_session WHERE account_id = ? AND site = ? AND NOT token_hash <=> ?",
        account_id,
        site.name(),
        kept
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// How many sessions ended before a time.
pub async fn count_expired(database: &MySqlPool, before: Timestamp) -> sqlx::Result<u64> {
    let count = sqlx::query_scalar!("SELECT COUNT(*) FROM site_session WHERE expires_at < ?", before)
        .fetch_one(database)
        .await?;
    Ok(count.unsigned_abs())
}

/// Deletes the sessions that ended before a time. Those of accounts hang on nothing that would take them along.
pub async fn delete_expired(database: &MySqlPool, before: Timestamp) -> sqlx::Result<u64> {
    let mut deleted = 0;
    loop {
        let batch = sqlx::query!("DELETE FROM site_session WHERE expires_at < ? LIMIT ?", before, PURGED_AT_ONCE)
            .execute(database)
            .await?
            .rows_affected();
        deleted += batch;
        if batch < u64::from(PURGED_AT_ONCE) {
            return Ok(deleted);
        }
    }
}
