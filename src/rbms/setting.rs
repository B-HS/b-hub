//! The settings of the game, which follow a player to another computer.

use garde::Validate;
use serde::{Deserialize, Serialize};

use super::{
    Account, Rbms,
    error::{Code, RbmsError, Result},
    score::{
        input::{check_length, first_version},
        value::Unstored,
    },
};
use crate::{
    error::retry_locked,
    extract::Reason,
    javascript::{
        number::{deserialize_integer, deserialize_optional_integer},
        text::length,
    },
    time::Timestamp,
};

const MAX_NAME_LENGTH: usize = 64;
const MAX_FORMAT_LENGTH: usize = 16;
const MAX_CONTENT_LENGTH: usize = 256 * 1024;
/// How many different settings a player can store.
const MAX_NAMES: i64 = 16;

/// Settings that a player stores. The server does not look into them.
#[derive(Debug, Deserialize, Validate)]
pub struct NewSetting {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    #[allow(dead_code, reason = "only its form is checked")]
    api_version: i64,
    /// The path has the name that counts.
    #[garde(custom(check_optional_name))]
    #[allow(dead_code, reason = "only its form is checked")]
    name: Option<String>,
    #[serde(default)]
    #[garde(custom(check_format))]
    pub format: String,
    #[garde(custom(check_content))]
    pub content: String,
    #[serde(default, deserialize_with = "deserialize_optional_integer")]
    #[garde(skip)]
    #[allow(dead_code, reason = "only its form is checked")]
    updated_at: Option<i64>,
    /// When the settings that the player has changed were stored, or zero if there were none. Without it, the new ones always win.
    #[serde(default, deserialize_with = "deserialize_optional_integer")]
    #[garde(skip)]
    pub base_updated_at: Option<i64>,
    #[serde(default)]
    #[garde(skip)]
    #[allow(dead_code, reason = "only its form is checked")]
    extra: Unstored,
}

#[derive(Clone, Debug, Serialize)]
pub struct Setting {
    pub name: String,
    pub format: String,
    pub content: String,
    /// In milliseconds. The game sends this back when it changes something.
    pub updated_at: i64,
}

/// Settings without what they contain.
#[derive(Debug, Serialize)]
pub struct SettingKey {
    pub key: String,
    pub format: String,
    pub updated_at: i64,
    pub size: i32,
}

/// What became of settings that somebody wanted to store.
#[derive(Debug)]
pub enum Outcome {
    /// When they were stored.
    Stored(i64),
    /// Another computer was faster. These are its settings.
    Conflict(Option<Setting>),
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_optional_name(name: &Option<String>, (): &()) -> garde::Result {
    if name.as_deref() == Some("") {
        return Err(Reason::TooShort.with_limit(1));
    }
    check_length(name.as_deref(), MAX_NAME_LENGTH)
}

fn check_format(format: &str, (): &()) -> garde::Result {
    check_length(Some(format), MAX_FORMAT_LENGTH)
}

fn check_content(content: &str, (): &()) -> garde::Result {
    check_length(Some(content), MAX_CONTENT_LENGTH)
}

/// Refuses names with which nothing can be stored.
pub fn check_name(name: &str) -> Result<()> {
    let is_plain = name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte));
    if is_plain && (1..=MAX_NAME_LENGTH).contains(&name.len()) {
        Ok(())
    } else {
        Err(RbmsError::from(Code::ValidationError).with_field("name"))
    }
}

impl Rbms {
    pub async fn setting(&self, account: &Account, name: &str) -> Result<Option<Setting>> {
        let setting = sqlx::query_as!(
            Setting,
            "SELECT name, format, content, updated_at FROM rbms_setting_blob WHERE account_id = ? AND name = ?",
            account.id,
            name
        );
        Ok(setting.fetch_optional(&self.services.database).await?)
    }

    pub async fn setting_keys(&self, account: &Account) -> Result<Vec<SettingKey>> {
        let keys = sqlx::query_as!(
            SettingKey,
            "SELECT name AS `key`, format, updated_at, size FROM rbms_setting_blob WHERE account_id = ?",
            account.id
        );
        Ok(keys.fetch_all(&self.services.database).await?)
    }

    /// Stores settings, unless another computer has changed them since the player got them.
    pub async fn store_setting(&self, account: &Account, name: &str, new: &NewSetting) -> Result<Outcome> {
        let current = self.setting(account, name).await?;
        let last = current.as_ref().map_or(0, |current| current.updated_at);
        if new.base_updated_at.is_some_and(|base| base != last) {
            return Ok(Outcome::Conflict(current));
        }
        if current.is_none() {
            let names = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_setting_blob WHERE account_id = ?", account.id);
            if names.fetch_one(&self.services.database).await? >= MAX_NAMES {
                return Err(Code::IrPayloadTooLarge.into());
            }
        }
        let now = Timestamp::now().millis().max(last + 1);
        let is_stored = retry_locked(|| self.write_setting(account, name, new, now)).await?;
        if is_stored {
            Ok(Outcome::Stored(now))
        } else {
            Ok(Outcome::Conflict(self.setting(account, name).await?))
        }
    }

    /// Returns whether the settings were stored. The statement that writes them also decides that, so that of two computers with the
    /// same settings only one can replace them.
    async fn write_setting(&self, account: &Account, name: &str, new: &NewSetting, now: i64) -> sqlx::Result<bool> {
        let size = i32::try_from(length(&new.content)).unwrap_or(i32::MAX);
        let database = &self.services.database;
        let written = match new.base_updated_at {
            None => {
                let written = sqlx::query!(
                    "INSERT INTO rbms_setting_blob (account_id, name, format, content, size, updated_at) VALUES (?, ?, ?, ?, ?, ?) AS new
                     ON DUPLICATE KEY UPDATE format = new.format, content = new.content, size = new.size, updated_at = new.updated_at",
                    account.id,
                    name,
                    new.format,
                    new.content,
                    size,
                    now
                );
                written.execute(database).await?;
                return Ok(true);
            }
            Some(0) => {
                let written = sqlx::query!(
                    "INSERT IGNORE INTO rbms_setting_blob (account_id, name, format, content, size, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
                    account.id,
                    name,
                    new.format,
                    new.content,
                    size,
                    now
                );
                written.execute(database).await?
            }
            Some(base) => {
                let written = sqlx::query!(
                    "UPDATE rbms_setting_blob SET format = ?, content = ?, size = ?, updated_at = ?
                     WHERE account_id = ? AND name = ? AND updated_at = ?",
                    new.format,
                    new.content,
                    size,
                    now,
                    account.id,
                    name,
                    base
                );
                written.execute(database).await?
            }
        };
        Ok(written.rows_affected() > 0)
    }
}
