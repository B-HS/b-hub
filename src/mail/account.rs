use std::sync::Arc;

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySql, MySqlConnection, MySqlExecutor, Transaction, types::Json};
use strum::IntoEnumIterator;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{
    Mail,
    folder::forget_mailbox,
    gmail::{Gmail, GoogleAccount},
    imap::Imap,
    mailbox::{Access, MailboxError},
    server::{Endpoint, MailServer, Provider},
    text,
};
use crate::{
    error::{AppError, InvalidField, Result},
    extract::{Patch, Reason},
    public_host, sql,
    time::Timestamp,
};

const MAX_ACCOUNTS: usize = 10;
const MAX_EMAIL_CHARS: usize = 255;
/// The longest name with which users sign in to their servers.
const MAX_NAME_CHARS: usize = 255;
/// How many accounts of a user are tried out at the same time. Users choose the servers, so it is up to them how long that takes.
const MAX_CONCURRENT_TESTS: usize = 2;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAccount {
    pub id: i32,
    pub provider: String,
    pub email: String,
    pub display_name: Option<String>,
    pub signature: Option<String>,
    pub is_active: bool,
    /// Whether the files of new messages are put into the drive.
    pub saves_attachments: bool,
    pub last_sync_at: Option<Timestamp>,
    pub last_sync_status: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// An account together with how it is reached.
#[derive(Serialize)]
pub struct AccountDetail {
    #[serde(flatten)]
    account: MailAccount,
    /// Missing for accounts whose provider is asked with OAuth.
    connection: Option<Connection>,
}

/// The servers of an account and who signs in there. The password never leaves the hub.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Connection {
    username: String,
    has_password: bool,
    imap_host: String,
    imap_port: u16,
    imap_tls: bool,
    smtp_host: String,
    smtp_port: u16,
    smtp_tls: bool,
}

/// How users connect a mailbox of a provider.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    Oauth,
    Password,
}

/// A provider with the servers that accounts have there unless they name others.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderOption {
    id: &'static str,
    method: Method,
    /// Whether the hub has the secrets that such accounts need.
    is_available: bool,
    imap: Option<ServerDefaults>,
    smtp: Option<ServerDefaults>,
}

#[derive(Serialize)]
struct ServerDefaults {
    /// Missing when users have to name it.
    host: Option<String>,
    port: u16,
    tls: bool,
}

#[derive(Deserialize, Serialize, Validate)]
struct ServerCredentials {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    username: Option<String>,
    #[garde(length(chars, min = 1, max = 256))]
    password: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    #[garde(skip)]
    provider: Provider,
    #[garde(email, length(chars, max = MAX_EMAIL_CHARS))]
    email: String,
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    #[garde(inner(length(chars, max = 10_000)))]
    signature: Option<String>,
    #[garde(dive, custom(credentials_for(self.provider)))]
    credentials: Option<ServerCredentials>,
    #[garde(inner(length(chars, max = 255), custom(public_host)), custom(host_for(self.provider)))]
    imap_host: Option<String>,
    #[garde(inner(range(min = 1)))]
    imap_port: Option<u16>,
    #[garde(skip)]
    imap_tls: Option<bool>,
    #[garde(inner(length(chars, max = 255), custom(public_host)), custom(host_for(self.provider)))]
    smtp_host: Option<String>,
    #[garde(inner(range(min = 1)))]
    smtp_port: Option<u16>,
    #[garde(skip)]
    smtp_tls: Option<bool>,
    #[garde(skip)]
    better_auth_account_id: Option<String>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct AccountChanges {
    #[serde(default)]
    #[garde(inner(length(chars, max = 100)))]
    display_name: Patch<String>,
    #[serde(default)]
    #[garde(inner(length(chars, max = 10_000)))]
    signature: Patch<String>,
    is_active: Option<bool>,
    /// Counts from now on. Nothing happens to the files of messages that are there already.
    saves_attachments: Option<bool>,
}

/// A new password, and who signs in with it.
#[derive(Deserialize, Validate)]
struct CredentialChanges {
    #[serde(default)]
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    username: Patch<String>,
    #[garde(length(chars, min = 1, max = 256))]
    password: String,
}

/// Changes how the servers of an account are reached. Without a host or a port, those of the provider are used.
///
/// Whoever wants to send the password somewhere else, or without encryption, has to know it.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionChanges {
    #[garde(dive)]
    credentials: Option<CredentialChanges>,
    #[serde(default)]
    #[garde(inner(length(chars, max = 255), custom(public_host)))]
    imap_host: Patch<String>,
    #[serde(default)]
    #[garde(inner(range(min = 1)))]
    imap_port: Patch<u16>,
    #[garde(skip)]
    imap_tls: Option<bool>,
    #[serde(default)]
    #[garde(inner(length(chars, max = 255), custom(public_host)))]
    smtp_host: Patch<String>,
    #[serde(default)]
    #[garde(inner(range(min = 1)))]
    smtp_port: Patch<u16>,
    #[garde(skip)]
    smtp_tls: Option<bool>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct AccountOrder {
    #[garde(length(min = 1, max = MAX_ACCOUNTS))]
    account_ids: Vec<i32>,
}

/// Whether one of the servers of an account lets its user in.
#[derive(Clone, Serialize)]
struct ServerTest {
    success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl From<Result<(), MailboxError>> for ServerTest {
    fn from(outcome: Result<(), MailboxError>) -> Self {
        let error = outcome.err();
        Self {
            success: error.is_none(),
            error: error.map(|error| text::without_hosts(&error.explanation())),
        }
    }
}

/// Whether an account can be used, as a whole and with each of its servers.
#[derive(Serialize)]
pub struct TestResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    imap: ServerTest,
    smtp: ServerTest,
}

impl TestResult {
    /// Judges an account by the server from which it is read. Clients have always understood the result this way.
    fn of_reading((imap, smtp): (ServerTest, ServerTest)) -> Self {
        Self {
            success: imap.success,
            error: imap.error.clone(),
            imap,
            smtp,
        }
    }

    /// Judges an account by both servers.
    fn of_everything((imap, smtp): (ServerTest, ServerTest)) -> Self {
        Self {
            success: imap.success && smtp.success,
            error: imap.error.clone().or_else(|| smtp.error.clone()),
            imap,
            smtp,
        }
    }
}

/// Accounts either have a password or were connected with OAuth.
fn credentials_for(provider: Provider) -> impl FnOnce(&Option<ServerCredentials>, &()) -> garde::Result {
    move |credentials, ()| match (provider, credentials) {
        (Provider::Gmail, Some(_)) => Err(Reason::InvalidValue.into()),
        (Provider::Naver | Provider::Daum | Provider::Imap, None) => Err(Reason::Required.into()),
        _ => Ok(()),
    }
}

fn is_host_missing(provider: Provider, host: Option<&str>) -> bool {
    provider == Provider::Imap && host.is_none_or(str::is_empty)
}

fn host_for(provider: Provider) -> impl FnOnce(&Option<String>, &()) -> garde::Result {
    move |host, ()| {
        if is_host_missing(provider, host.as_deref()) {
            return Err(Reason::Required.into());
        }
        Ok(())
    }
}

fn public_host(host: &str, _: &()) -> garde::Result {
    if !host.is_empty() && !public_host::is_public(host) {
        return Err(garde::Error::new("hosts of internal networks are not allowed"));
    }
    Ok(())
}

/// Refuses servers that users have named when their names lead into the network of the hub. Where a name leads can change, so it is
/// checked again whenever the hub connects to it.
async fn require_outside(imap_host: Option<&String>, smtp_host: Option<&String>) -> Result<()> {
    let leads_inside = async |host: Option<&String>| match host {
        Some(host) if !host.is_empty() => public_host::leads_inside(host).await,
        _ => false,
    };
    let (imap, smtp) = tokio::join!(leads_inside(imap_host), leads_inside(smtp_host));
    let refused: Vec<_> = [("imapHost", imap), ("smtpHost", smtp)]
        .into_iter()
        .filter(|(_, leads_inside)| *leads_inside)
        .map(|(path, _)| InvalidField::new(path, Reason::InvalidValue))
        .collect();
    if refused.is_empty() {
        Ok(())
    } else {
        Err(AppError::invalid_fields(refused))
    }
}

/// What is stored about the servers of an account.
struct StoredAccess {
    is_active: bool,
    provider: String,
    email: String,
    credentials: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<i32>,
    imap_tls: Option<bool>,
    smtp_host: Option<String>,
    smtp_port: Option<i32>,
    smtp_tls: Option<bool>,
    google_account_id: Option<String>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_at: Option<Timestamp>,
}

impl StoredAccess {
    fn provider(&self) -> Result<Provider> {
        self.provider.parse().map_err(|_| AppError::MailCredentialsInvalid)
    }

    /// The servers for reading and for sending.
    fn servers(&self, provider: Provider) -> (Endpoint, Endpoint) {
        let (imap, smtp) = provider.servers();
        (
            endpoint(imap, self.imap_host.clone(), self.imap_port, self.imap_tls),
            endpoint(smtp, self.smtp_host.clone(), self.smtp_port, self.smtp_tls),
        )
    }
}

/// Another way to sign in to the servers of an account, ready to be stored.
struct NewLogin {
    credentials: String,
    is_same_user: bool,
}

impl ConnectionChanges {
    /// Changes the servers of an account, and tells whether messages are still read from the same one.
    fn apply_to(&self, stored: &mut StoredAccess) -> Result<bool> {
        let provider = stored.provider()?;
        if provider == Provider::Gmail {
            return Err(AppError::invalid(
                "the servers of accounts that were connected with OAuth cannot be changed",
            ));
        }
        let missing: Vec<_> = [("imapHost", &self.imap_host), ("smtpHost", &self.smtp_host)]
            .into_iter()
            .filter(|(_, host)| !host.is_keep() && is_host_missing(provider, host.value().map(String::as_str)))
            .map(|(path, _)| InvalidField::new(path, Reason::Required))
            .collect();
        if !missing.is_empty() {
            return Err(AppError::invalid_fields(missing));
        }
        let (old_imap, old_smtp) = stored.servers(provider);
        apply(&self.imap_host, &mut stored.imap_host);
        apply(&self.imap_port, &mut stored.imap_port);
        apply(&self.smtp_host, &mut stored.smtp_host);
        apply(&self.smtp_port, &mut stored.smtp_port);
        stored.imap_tls = self.imap_tls.or(stored.imap_tls);
        stored.smtp_tls = self.smtp_tls.or(stored.smtp_tls);
        let (imap, smtp) = stored.servers(provider);
        if self.credentials.is_none() && (exposes_password(&old_imap, &imap) || exposes_password(&old_smtp, &smtp)) {
            return Err(AppError::invalid_field("credentials", Reason::Required));
        }
        Ok(imap.is_same_server(&old_imap))
    }
}

impl ServerCredentials {
    /// Uses the address of an account to sign in to its servers, unless users have another name there.
    fn sign_in(self, email: String, imap: Endpoint, smtp: Endpoint) -> MailServer {
        MailServer {
            username: self.username.unwrap_or_else(|| email.clone()),
            password: self.password,
            email,
            imap,
            smtp,
            stored_credentials: None,
        }
    }
}

impl From<Endpoint> for ServerDefaults {
    fn from(endpoint: Endpoint) -> Self {
        Self {
            host: Some(endpoint.host).filter(|host| !host.is_empty()),
            port: endpoint.port,
            tls: endpoint.is_encrypted,
        }
    }
}

/// Signs in to the servers of an account for reading and for sending.
async fn test_servers(access: &Access) -> (ServerTest, ServerTest) {
    match access {
        // One service does both.
        Access::Gmail(gmail) => {
            let test = ServerTest::from(gmail.test().await);
            (test.clone(), test)
        }
        Access::Server(server) => {
            let (imap, smtp) = tokio::join!(Imap::test(server), server.test_sending());
            (imap.into(), smtp.into())
        }
    }
}

/// Whether somebody else would get to know the password of an account after a change of one of its servers.
fn exposes_password(before: &Endpoint, after: &Endpoint) -> bool {
    !after.is_same_server(before) || (before.is_encrypted && !after.is_encrypted)
}

fn apply<T: Clone, Stored: From<T>>(change: &Patch<T>, stored: &mut Option<Stored>) {
    if !change.is_keep() {
        *stored = change.value().cloned().map(Stored::from);
    }
}

/// Keeps everybody else from changing an account, and from storing anything from its mailbox, until the transaction ends.
async fn lock_account(connection: &mut MySqlConnection, id: i32, user_id: &str) -> Result<()> {
    sqlx::query_scalar!("SELECT id FROM mail_accounts WHERE id = ? AND user_id = ? FOR UPDATE", id, user_id)
        .fetch_optional(connection)
        .await?
        .map(drop)
        .ok_or(AppError::MailAccountNotFound)
}

async fn stored_access(database: impl MySqlExecutor<'_>, id: i32, user_id: &str) -> Result<StoredAccess> {
    sqlx::query_as!(
        StoredAccess,
        r#"
        SELECT mail.is_active AS "is_active: bool", mail.provider, mail.email, mail.credentials, mail.imap_host, mail.imap_port,
               mail.imap_tls AS "imap_tls: bool", mail.smtp_host, mail.smtp_port, mail.smtp_tls AS "smtp_tls: bool",
               mail.better_auth_account_id AS google_account_id, google.access_token, google.refresh_token,
               google.access_token_expires_at AS expires_at
        FROM mail_accounts mail
        LEFT JOIN account google ON google.id = mail.better_auth_account_id AND google.user_id = mail.user_id
        WHERE mail.id = ? AND mail.user_id = ?
        "#,
        id,
        user_id
    )
    .fetch_optional(database)
    .await?
    .ok_or(AppError::MailAccountNotFound)
}

fn endpoint(default: Endpoint, host: Option<String>, port: Option<i32>, is_encrypted: Option<bool>) -> Endpoint {
    Endpoint {
        host: host.filter(|host| !host.is_empty()).unwrap_or(default.host),
        port: port.and_then(|port| port.try_into().ok()).unwrap_or(default.port),
        is_encrypted: is_encrypted.unwrap_or(default.is_encrypted),
    }
}

impl Mail {
    pub async fn accounts(&self, user_id: &str) -> sqlx::Result<Vec<MailAccount>> {
        sqlx::query_as!(
            MailAccount,
            r#"
            SELECT id, provider, email, display_name, signature, is_active AS "is_active: bool",
                   attachments_saved_since IS NOT NULL AS "saves_attachments!: bool", last_sync_at, last_sync_status, created_at, updated_at
            FROM mail_accounts
            WHERE user_id = ?
            ORDER BY sort_order, id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn account(&self, id: i32, user_id: &str) -> Result<AccountDetail> {
        let stored = sqlx::query!(
            r#"
            SELECT id, provider, email, display_name, signature, is_active AS "is_active: bool",
                   attachments_saved_since IS NOT NULL AS "saves_attachments!: bool", last_sync_at, last_sync_status, created_at, updated_at,
                   credentials, imap_host, imap_port, imap_tls AS "imap_tls: bool", smtp_host, smtp_port,
                   smtp_tls AS "smtp_tls: bool"
            FROM mail_accounts
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailAccountNotFound)?;
        let connection = match stored.provider.parse() {
            Ok(Provider::Gmail) | Err(_) => None,
            Ok(provider) => {
                let credentials = self.decrypted(stored.credentials.as_deref()).await.ok();
                let (imap, smtp) = provider.servers();
                let imap = endpoint(imap, stored.imap_host, stored.imap_port, stored.imap_tls);
                let smtp = endpoint(smtp, stored.smtp_host, stored.smtp_port, stored.smtp_tls);
                Some(Connection {
                    has_password: credentials.is_some(),
                    username: credentials
                        .and_then(|credentials| credentials.username)
                        .unwrap_or_else(|| stored.email.clone()),
                    imap_host: imap.host,
                    imap_port: imap.port,
                    imap_tls: imap.is_encrypted,
                    smtp_host: smtp.host,
                    smtp_port: smtp.port,
                    smtp_tls: smtp.is_encrypted,
                })
            }
        };
        let account = MailAccount {
            id: stored.id,
            provider: stored.provider,
            email: stored.email,
            display_name: stored.display_name,
            signature: stored.signature,
            is_active: stored.is_active,
            saves_attachments: stored.saves_attachments,
            last_sync_at: stored.last_sync_at,
            last_sync_status: stored.last_sync_status,
            created_at: stored.created_at,
            updated_at: stored.updated_at,
        };
        Ok(AccountDetail { account, connection })
    }

    /// Lists the providers whose mailboxes can be connected.
    pub fn providers(&self) -> Vec<ProviderOption> {
        let option = |provider: Provider| {
            let id = provider.into();
            if provider == Provider::Gmail {
                return ProviderOption {
                    id,
                    method: Method::Oauth,
                    is_available: self.is_google_configured(),
                    imap: None,
                    smtp: None,
                };
            }
            let (imap, smtp) = provider.servers();
            ProviderOption {
                id,
                method: Method::Password,
                is_available: self.cipher.is_some(),
                imap: Some(imap.into()),
                smtp: Some(smtp.into()),
            }
        };
        Provider::iter().map(option).collect()
    }

    async fn encrypted(&self, credentials: &ServerCredentials) -> Result<String> {
        Ok(self.cipher()?.encrypt(&serde_json::to_string(credentials)?).await)
    }

    async fn decrypted(&self, credentials: Option<&str>) -> Result<ServerCredentials> {
        let encrypted = credentials.ok_or(AppError::MailCredentialsInvalid)?;
        let decrypted = self.cipher()?.decrypt(encrypted).await;
        let decrypted = decrypted.map_err(|_| AppError::MailCredentialsInvalid)?;
        serde_json::from_str(&decrypted).map_err(|_| AppError::MailCredentialsInvalid)
    }

    pub(super) async fn require_account(&self, id: i32, user_id: &str) -> Result<()> {
        sqlx::query_scalar!("SELECT id FROM mail_accounts WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .map(drop)
            .ok_or(AppError::MailAccountNotFound)
    }

    pub async fn create_account(&self, user_id: &str, new: NewAccount) -> Result<i32> {
        require_outside(new.imap_host.as_ref(), new.smtp_host.as_ref()).await?;
        let credentials = match &new.credentials {
            Some(credentials) => Some(self.encrypted(credentials).await?),
            None => None,
        };
        let existing = sqlx::query!(
            r#"
            SELECT COUNT(*) AS "count!: i64", CAST(COALESCE(MAX(sort_order) + 1, 0) AS SIGNED) AS "next_sort_order!: i64",
                   EXISTS (SELECT 1 FROM account WHERE id = ? AND user_id = ?) AS "owns_oauth_account!: bool"
            FROM mail_accounts
            WHERE user_id = ?
            "#,
            new.better_auth_account_id,
            user_id,
            user_id
        )
        .fetch_one(&self.database)
        .await?;
        if usize::try_from(existing.count).is_ok_and(|count| count >= MAX_ACCOUNTS) {
            return Err(AppError::MailAccountLimitExceeded);
        }
        if new.better_auth_account_id.is_some() && !existing.owns_oauth_account {
            return Err(AppError::MailOauthAccountMismatch);
        }
        let provider: &str = new.provider.into();
        let inserted = sqlx::query!(
            "
            INSERT INTO mail_accounts (user_id, provider, email, display_name, signature, credentials, imap_host, imap_port, imap_tls,
                                       smtp_host, smtp_port, smtp_tls, better_auth_account_id, sort_order)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
            user_id,
            provider,
            new.email,
            new.display_name,
            new.signature,
            credentials,
            new.imap_host,
            new.imap_port,
            new.imap_tls.unwrap_or(true),
            new.smtp_host,
            new.smtp_port,
            new.smtp_tls.unwrap_or(true),
            new.better_auth_account_id,
            existing.next_sort_order
        )
        .execute(&self.database)
        .await;
        match inserted {
            Ok(inserted) => Ok(sql::new_id(&inserted)),
            Err(sqlx::Error::Database(error)) if error.is_unique_violation() => Err(AppError::MailAccountAlreadyExists),
            Err(error) => Err(error.into()),
        }
    }

    /// Adds the mailbox of a Google account that the user has just connected.
    pub(super) async fn create_gmail_account(&self, user_id: &str, email: String, oauth_account_id: String) -> Result<i32> {
        let new = NewAccount {
            provider: Provider::Gmail,
            email,
            better_auth_account_id: Some(oauth_account_id),
            display_name: None,
            signature: None,
            credentials: None,
            imap_host: None,
            imap_port: None,
            imap_tls: None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
        };
        self.create_account(user_id, new).await
    }

    pub async fn change_account(&self, id: i32, user_id: &str, changes: AccountChanges) -> Result<()> {
        let now = Timestamp::now();
        let changed = sqlx::query!(
            "
            UPDATE mail_accounts
            SET display_name = IF(?, display_name, ?), signature = IF(?, signature, ?), is_active = COALESCE(?, is_active),
                attachments_saved_since = IF(COALESCE(?, attachments_saved_since IS NOT NULL), COALESCE(attachments_saved_since, ?), NULL),
                updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.display_name.is_keep(),
            changes.display_name.value(),
            changes.signature.is_keep(),
            changes.signature.value(),
            changes.is_active,
            changes.saves_attachments,
            now,
            now,
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::MailAccountNotFound);
        }
        Ok(())
    }

    /// Changes how an account is reached. What was synchronized before only stays while it is the same mailbox, since the numbers of
    /// its messages belong to others in another one.
    pub async fn change_connection(&self, id: i32, user_id: &str, changes: ConnectionChanges) -> Result<()> {
        require_outside(changes.imap_host.value(), changes.smtp_host.value()).await?;
        loop {
            let mut stored = stored_access(&self.database, id, user_id).await?;
            changes.apply_to(&mut stored)?;
            // Encryption is slow on purpose, so nobody has to wait for it. If the login was replaced in the meantime, it starts over.
            let login = match &changes.credentials {
                Some(credentials) => Some(self.new_login(&stored, credentials).await?),
                None => None,
            };
            let replaced = stored.credentials.as_deref();
            if let Some(copies) = self.store_connection(id, user_id, &changes, replaced, login).await? {
                self.discard_copies(copies);
                return Ok(());
            }
        }
    }

    async fn new_login(&self, stored: &StoredAccess, CredentialChanges { username, password }: &CredentialChanges) -> Result<NewLogin> {
        let current = self.decrypted(stored.credentials.as_deref()).await.ok();
        let old_name = current.map(|credentials| credentials.username.unwrap_or_else(|| stored.email.clone()));
        let is_same_user = username.is_keep() || old_name.as_ref() == Some(username.value().unwrap_or(&stored.email));
        let credentials = ServerCredentials {
            username: username.clone().or_keep(old_name.filter(|name| *name != stored.email)),
            password: password.clone(),
        };
        Ok(NewLogin {
            credentials: self.encrypted(&credentials).await?,
            is_same_user,
        })
    }

    /// Stores how an account is reached from now on, unless it has other credentials than those that are to be replaced. Returns the
    /// copies of attachments that nothing refers to any more.
    async fn store_connection(
        &self,
        id: i32,
        user_id: &str,
        changes: &ConnectionChanges,
        replaced: Option<&str>,
        login: Option<NewLogin>,
    ) -> Result<Option<Vec<String>>> {
        let mut transaction = self.database.begin().await?;
        lock_account(&mut transaction, id, user_id).await?;
        let mut stored = stored_access(&mut *transaction, id, user_id).await?;
        if stored.credentials.as_deref() != replaced {
            return Ok(None);
        }
        let mut is_same_mailbox = changes.apply_to(&mut stored)?;
        if let Some(NewLogin { credentials, is_same_user }) = login {
            is_same_mailbox &= is_same_user;
            stored.credentials = Some(credentials);
        }
        sqlx::query!(
            "
            UPDATE mail_accounts
            SET credentials = ?, imap_host = ?, imap_port = ?, imap_tls = ?, smtp_host = ?, smtp_port = ?, smtp_tls = ?, updated_at = ?
            WHERE id = ?
            ",
            stored.credentials,
            stored.imap_host,
            stored.imap_port,
            stored.imap_tls,
            stored.smtp_host,
            stored.smtp_port,
            stored.smtp_tls,
            Timestamp::now(),
            id
        )
        .execute(&mut *transaction)
        .await?;
        let copies = if is_same_mailbox {
            Vec::new()
        } else {
            forget_mailbox(&mut transaction, id).await?
        };
        transaction.commit().await?;
        Ok(Some(copies))
    }

    /// Begins to store what came from the mailbox of an account, which nobody can exchange for another one until that is done.
    /// Fails when somebody did so since it was opened.
    pub(super) async fn begin_storing(&self, account_id: i32, access: &Access) -> Result<Transaction<'static, MySql>, MailboxError> {
        let mut transaction = self.database.begin().await?;
        if let Access::Server(server) = access {
            let is_current = sqlx::query_scalar!(
                r#"SELECT credentials <=> ? AS "is_current!: bool" FROM mail_accounts WHERE id = ? FOR SHARE"#,
                server.stored_credentials,
                account_id
            )
            .fetch_optional(&mut *transaction)
            .await?;
            if is_current != Some(true) {
                return Err(MailboxError::Reconnected);
            }
        }
        Ok(transaction)
    }

    /// Deletes an account with everything that was stored from its mailbox. The mail server keeps its messages.
    pub async fn delete_account(&self, id: i32, user_id: &str) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        lock_account(&mut transaction, id, user_id).await?;
        let copies = sqlx::query_scalar!(
            r#"
            SELECT attachment.r2_key AS "r2_key!"
            FROM mail_attachments attachment
            JOIN mail_messages message ON message.id = attachment.message_id
            WHERE message.account_id = ? AND attachment.r2_key IS NOT NULL
            "#,
            id
        )
        .fetch_all(&mut *transaction)
        .await?;
        // Messages belong to an account and to a folder. MySQL leaves most of them behind when it has to delete them because of both.
        sqlx::query!("DELETE FROM mail_messages WHERE account_id = ?", id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!("DELETE FROM mail_folders WHERE account_id = ?", id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!("DELETE FROM mail_accounts WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        self.discard_copies(copies);
        Ok(())
    }

    /// Changes the order of accounts. All accounts of the user must be named exactly once.
    pub async fn reorder_accounts(&self, user_id: &str, AccountOrder { account_ids }: AccountOrder) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        let mut owned = sqlx::query_scalar!("SELECT id FROM mail_accounts WHERE user_id = ? FOR UPDATE", user_id)
            .fetch_all(&mut *transaction)
            .await?;
        let mut requested = account_ids.clone();
        owned.sort_unstable();
        requested.sort_unstable();
        if owned != requested {
            return Err(AppError::MailAccountNotFound);
        }
        sqlx::query!(
            "
            UPDATE mail_accounts account
            JOIN JSON_TABLE(?, '$[*]' COLUMNS (position FOR ORDINALITY, id INT PATH '$')) requested ON requested.id = account.id
            SET account.sort_order = requested.position - 1, account.updated_at = ?
            WHERE account.sort_order <> requested.position - 1
            ",
            Json(account_ids) as _,
            Timestamp::now()
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Waits until the user may try out another account.
    async fn test_permit(&self, user_id: &str) -> OwnedSemaphorePermit {
        let tests = self
            .tests
            .get_with_by_ref(user_id, || Arc::new(Semaphore::new(MAX_CONCURRENT_TESTS)));
        tests.acquire_owned().await.expect("the semaphore is never closed")
    }

    pub async fn test_account(&self, id: i32, user_id: &str) -> Result<TestResult> {
        let _permit = self.test_permit(user_id).await;
        let access = self.access(id, user_id).await?;
        Ok(TestResult::of_reading(test_servers(&access).await))
    }

    /// Finds out whether an account could be used before it is added. Those of Gmail are only known once they were connected.
    pub async fn test_new_account(&self, user_id: &str, new: NewAccount) -> Result<TestResult> {
        let credentials = new
            .credentials
            .ok_or_else(|| AppError::invalid_field("provider", Reason::InvalidValue))?;
        let _permit = self.test_permit(user_id).await;
        require_outside(new.imap_host.as_ref(), new.smtp_host.as_ref()).await?;
        let (imap, smtp) = new.provider.servers();
        let server = credentials.sign_in(
            new.email,
            endpoint(imap, new.imap_host, new.imap_port.map(i32::from), new.imap_tls),
            endpoint(smtp, new.smtp_host, new.smtp_port.map(i32::from), new.smtp_tls),
        );
        Ok(TestResult::of_everything(test_servers(&Access::Server(server)).await))
    }

    /// Finds out how to reach the mailbox of an account.
    pub(super) async fn access(&self, id: i32, user_id: &str) -> Result<Access> {
        let stored = stored_access(&self.database, id, user_id).await?;
        self.access_with(stored, user_id).await
    }

    /// Finds out how to synchronize an account or to send something from it. Accounts that are turned off do neither.
    pub(super) async fn active_access(&self, id: i32, user_id: &str) -> Result<Access> {
        let stored = stored_access(&self.database, id, user_id).await?;
        if !stored.is_active {
            return Err(AppError::MailAccountInactive);
        }
        self.access_with(stored, user_id).await
    }

    async fn access_with(&self, stored: StoredAccess, user_id: &str) -> Result<Access> {
        let provider = stored.provider()?;
        if provider == Provider::Gmail {
            let account = GoogleAccount {
                email: stored.email,
                id: stored.google_account_id.ok_or(AppError::MailCredentialsInvalid)?,
                user_id: user_id.to_owned(),
                access_token: stored.access_token,
                refresh_token: stored.refresh_token,
                expires_at: stored.expires_at,
            };
            let gmail = Gmail::new(self.database.clone(), self.outbound.clone(), self.google.clone(), account);
            return Ok(Access::Gmail(gmail));
        }
        let credentials = self.decrypted(stored.credentials.as_deref()).await?;
        let (imap, smtp) = stored.servers(provider);
        Ok(Access::Server(MailServer {
            stored_credentials: stored.credentials,
            ..credentials.sign_in(stored.email, imap, smtp)
        }))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn missing(account: Value) -> Vec<String> {
        let account: NewAccount = serde_json::from_value(account).unwrap();
        let report = account.validate().err();
        let errors = report.iter().flat_map(garde::Report::iter);
        errors.map(|(path, error)| format!("{path} {error}")).collect()
    }

    #[test]
    fn asks_for_what_a_provider_needs() {
        let account = |provider: &str, rest: Value| {
            let mut account = json!({ "provider": provider, "email": "a@example.test" });
            account.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
            missing(account)
        };
        let with_password = || json!({ "credentials": { "password": "p" } });
        assert_eq!(account("gmail", json!({})), [""; 0]);
        assert_eq!(account("gmail", with_password()), ["credentials invalid_value"]);
        for provider in ["naver", "daum"] {
            assert_eq!(account(provider, json!({})), ["credentials required"]);
            assert_eq!(account(provider, with_password()), [""; 0]);
        }
        assert_eq!(account("imap", with_password()), ["imap_host required", "smtp_host required"]);
        let host = "mail.example.test";
        let servers = json!({ "credentials": { "password": "p" }, "imapHost": host, "smtpHost": host });
        assert_eq!(account("imap", servers), [""; 0]);
    }

    #[tokio::test]
    async fn refuses_names_that_lead_inside() {
        let (inside, unknown) = ("localhost".to_owned(), "mail.invalid".to_owned());
        for (imap, smtp, expected) in [
            (Some(&inside), None, vec!["imapHost"]),
            (Some(&inside), Some(&inside), vec!["imapHost", "smtpHost"]),
            (Some(&unknown), Some(&String::new()), vec![]),
        ] {
            let refused = require_outside(imap, smtp).await;
            let expected: Vec<_> = expected
                .into_iter()
                .map(|path| InvalidField::new(path, Reason::InvalidValue))
                .collect();
            match refused {
                Err(AppError::ValidationError(invalid)) => assert_eq!(invalid.fields, expected),
                refused => assert!(refused.is_ok() && expected.is_empty()),
            }
        }
    }

    #[test]
    fn judges_accounts_by_their_servers() {
        let good = || ServerTest::from(Ok(()));
        let bad = || ServerTest::from(Err(MailboxError::Refused("no 10.0.0.1".to_owned())));
        let read = |test: TestResult| serde_json::to_value(test).unwrap();
        assert_eq!(
            read(TestResult::of_reading((good(), bad()))),
            json!({ "success": true, "imap": { "success": true }, "smtp": { "success": false, "error": "no [redacted]" } })
        );
        assert_eq!(read(TestResult::of_everything((good(), good())))["success"], json!(true));
        for tests in [(good(), bad()), (bad(), good()), (bad(), bad())] {
            let result = read(TestResult::of_everything(tests));
            assert_eq!((&result["success"], &result["error"]), (&json!(false), &json!("no [redacted]")));
        }
    }

    #[test]
    fn never_shows_the_defaults_as_an_empty_host() {
        let (imap, _) = Provider::Imap.servers();
        assert_eq!(
            serde_json::to_value(ServerDefaults::from(imap)).unwrap(),
            json!({ "host": null, "port": 993, "tls": true })
        );
    }
}
