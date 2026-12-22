use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;

use super::{
    Mail,
    gmail::{Gmail, GoogleAccount},
    mailbox::Access,
    server::{Endpoint, MailServer, Provider},
    text,
};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    public_host,
    time::Timestamp,
};

const MAX_ACCOUNTS: usize = 10;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAccount {
    pub id: i32,
    pub provider: String,
    pub email: String,
    pub display_name: Option<String>,
    pub signature: Option<String>,
    pub is_active: bool,
    pub last_sync_at: Option<Timestamp>,
    pub last_sync_status: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Deserialize, Serialize, Validate)]
struct ServerCredentials {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[garde(inner(length(min = 1)))]
    username: Option<String>,
    #[garde(length(chars, min = 1, max = 256))]
    password: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewAccount {
    #[garde(skip)]
    provider: Provider,
    #[garde(email)]
    email: String,
    #[garde(inner(length(chars, max = 100)))]
    display_name: Option<String>,
    #[garde(inner(length(chars, max = 10_000)))]
    signature: Option<String>,
    #[garde(dive)]
    credentials: Option<ServerCredentials>,
    #[garde(inner(length(chars, max = 255), custom(public_host)))]
    imap_host: Option<String>,
    #[garde(inner(range(min = 1)))]
    imap_port: Option<u16>,
    #[garde(skip)]
    imap_tls: Option<bool>,
    #[garde(inner(length(chars, max = 255), custom(public_host)))]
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
    #[garde(custom(at_most::<100>))]
    display_name: Patch<String>,
    #[serde(default)]
    #[garde(custom(at_most::<10_000>))]
    signature: Patch<String>,
    is_active: Option<bool>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct AccountOrder {
    #[garde(length(min = 1, max = MAX_ACCOUNTS))]
    account_ids: Vec<i32>,
}

/// Whether the mailbox of an account can be opened.
#[derive(Serialize)]
pub struct TestResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn public_host(host: &str, _: &()) -> garde::Result {
    if !host.is_empty() && !public_host::is_public(host) {
        return Err(garde::Error::new("hosts of internal networks are not allowed"));
    }
    Ok(())
}

fn at_most<const MAX: usize>(text: &Patch<String>, _: &()) -> garde::Result {
    if text.value().is_some_and(|text| text.chars().count() > MAX) {
        return Err(garde::Error::new(format!("at most {MAX} characters are allowed")));
    }
    Ok(())
}

/// What is stored about the servers of an account.
struct StoredAccess {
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
            SELECT id, provider, email, display_name, signature, is_active AS "is_active: bool", last_sync_at, last_sync_status,
                   created_at, updated_at
            FROM mail_accounts
            WHERE user_id = ?
            ORDER BY sort_order, id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn account(&self, id: i32, user_id: &str) -> Result<MailAccount> {
        sqlx::query_as!(
            MailAccount,
            r#"
            SELECT id, provider, email, display_name, signature, is_active AS "is_active: bool", last_sync_at, last_sync_status,
                   created_at, updated_at
            FROM mail_accounts
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailAccountNotFound)
    }

    pub(super) async fn require_account(&self, id: i32, user_id: &str) -> Result<()> {
        sqlx::query_scalar!("SELECT id FROM mail_accounts WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .map(drop)
            .ok_or(AppError::MailAccountNotFound)
    }

    pub async fn create_account(&self, user_id: &str, new: NewAccount) -> Result<i32> {
        let credentials = match &new.credentials {
            Some(credentials) => Some(self.cipher()?.encrypt(&serde_json::to_string(credentials)?).await),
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
            Ok(inserted) => Ok(i32::try_from(inserted.last_insert_id()).expect("id is an INT column")),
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
        let changed = sqlx::query!(
            "
            UPDATE mail_accounts
            SET display_name = IF(?, display_name, ?), signature = IF(?, signature, ?), is_active = COALESCE(?, is_active), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.display_name.is_keep(),
            changes.display_name.value(),
            changes.signature.is_keep(),
            changes.signature.value(),
            changes.is_active,
            Timestamp::now(),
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

    pub async fn delete_account(&self, id: i32, user_id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM mail_accounts WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::MailAccountNotFound);
        }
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

    pub async fn test_account(&self, id: i32, user_id: &str) -> Result<TestResult> {
        let error = self.access(id, user_id).await?.test().await.err();
        Ok(TestResult {
            success: error.is_none(),
            error: error.map(|error| text::without_hosts(&error.to_string())),
        })
    }

    /// Finds out how to reach the mailbox of an account.
    pub(super) async fn access(&self, id: i32, user_id: &str) -> Result<Access> {
        let stored = sqlx::query_as!(
            StoredAccess,
            r#"
            SELECT mail.provider, mail.email, mail.credentials, mail.imap_host, mail.imap_port, mail.imap_tls AS "imap_tls: bool",
                   mail.smtp_host, mail.smtp_port, mail.smtp_tls AS "smtp_tls: bool", mail.better_auth_account_id AS google_account_id,
                   google.access_token, google.refresh_token, google.access_token_expires_at AS expires_at
            FROM mail_accounts mail
            LEFT JOIN account google ON google.id = mail.better_auth_account_id AND google.user_id = mail.user_id
            WHERE mail.id = ? AND mail.user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::MailAccountNotFound)?;

        let provider: Provider = stored.provider.parse().map_err(|_| AppError::MailCredentialsInvalid)?;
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

        let encrypted = stored.credentials.ok_or(AppError::MailCredentialsInvalid)?;
        let decrypted = self
            .cipher()?
            .decrypt(&encrypted)
            .await
            .map_err(|_| AppError::MailCredentialsInvalid)?;
        let credentials: ServerCredentials = serde_json::from_str(&decrypted).map_err(|_| AppError::MailCredentialsInvalid)?;
        let (imap, smtp) = provider.servers();
        Ok(Access::Server(MailServer {
            username: credentials.username.unwrap_or_else(|| stored.email.clone()),
            password: credentials.password,
            email: stored.email,
            imap: endpoint(imap, stored.imap_host, stored.imap_port, stored.imap_tls),
            smtp: endpoint(smtp, stored.smtp_host, stored.smtp_port, stored.smtp_tls),
        }))
    }
}
