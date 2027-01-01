//! The app of the memos for devices, which no store has. The files go between object storage and whoever makes or installs them. Object
//! storage opens every file to whoever knows its key, so only links of the hub that end soon tell one.

use std::{sync::Arc, time::Duration};

use chrono::TimeDelta;
use garde::Validate;
use moka::sync::Cache;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;
use strum::{EnumString, IntoStaticStr};
use url::{Url, form_urlencoded::byte_serialize};
use uuid::Uuid;

use crate::{
    PublicUrl,
    error::{AppError, Result},
    extract::Reason,
    filename,
    storage::Storage,
    time::Timestamp,
    token,
};

const KEYS: &str = "memo/app/";
const MAX_BYTES: i64 = 200 * 1024 * 1024;
const TIME_TO_SEND: Duration = Duration::from_mins(15);
/// How long a link leads to the app.
const TIME_TO_INSTALL: Duration = Duration::from_hours(1);
const MAX_LINKS: u64 = 100;
/// The version before stays as well, in case that the new one does not work.
const KEPT: usize = 2;
const BUNDLE: &str = "net.gumyo.memo";
const TITLE: &str = "Memo";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, EnumString, IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Platform {
    Ios,
    Macos,
}

/// An app that is about to be sent.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct NewAppBuild {
    platform: Platform,
    #[garde(custom(is_version))]
    version: String,
    /// Counts up, so that devices know what is newer.
    #[garde(range(min = 1))]
    build: u32,
    #[garde(range(min = 1, max = MAX_BYTES))]
    size: i64,
    /// What browsers save it as.
    #[garde(inner(length(chars, min = 1, max = 100)))]
    file_name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpload {
    upload_url: Url,
}

/// The newest version for a kind of device.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBuild {
    platform: Platform,
    version: String,
    build: u32,
    size: i64,
    created_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppLink {
    url: String,
    expires_at: Timestamp,
}

#[derive(Clone)]
struct Installable {
    file_key: String,
    version: String,
    expires_at: Timestamp,
}

#[derive(Clone)]
pub struct AppBuilds(Arc<Parts>);

struct Parts {
    database: MySqlPool,
    storage: Storage,
    public_url: PublicUrl,
    /// What iPhones may install. They ask without signing in, so nothing but the name of a link protects it.
    links: Cache<String, Installable>,
}

fn is_version(version: &str, _: &()) -> garde::Result {
    let is_number = |part: &str| (1..=5).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit());
    let parts = version.split('.').count();
    if (1..=4).contains(&parts) && version.split('.').all(is_number) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Platform {
    const fn ending(self) -> &'static str {
        match self {
            Self::Ios => "ipa",
            Self::Macos => "zip",
        }
    }
}

impl AppBuilds {
    pub fn new(database: MySqlPool, storage: Storage, public_url: PublicUrl) -> Self {
        let links = Cache::builder().max_capacity(MAX_LINKS).time_to_live(TIME_TO_INSTALL).build();
        Self(Arc::new(Parts {
            database,
            storage,
            public_url,
            links,
        }))
    }

    /// Tells where to send a new version. Nobody gets it before it has arrived.
    pub async fn prepare(&self, new: NewAppBuild) -> Result<AppUpload> {
        let NewAppBuild {
            platform, version, build, ..
        } = new;
        let ending = platform.ending();
        let file_name = new.file_name.unwrap_or_else(|| format!("{TITLE}-{version}.{ending}"));
        let file_name = filename::sanitize(&file_name);
        let file_key = format!("{KEYS}{}.{ending}", Uuid::new_v4());
        let upload_url = self.0.storage.upload_url(&file_key, TIME_TO_SEND)?;

        let mut transaction = self.0.database.begin().await?;
        let known = sqlx::query!(
            "SELECT build, file_key, is_ready AS `is_ready: bool` FROM memo_app_build WHERE platform = ? FOR UPDATE",
            platform
        )
        .fetch_all(&mut *transaction)
        .await?;
        if known.iter().any(|known| known.is_ready && known.build >= build) {
            return Err(AppError::MemoAppBuildExists);
        }
        // Nobody has finished these.
        sqlx::query!("DELETE FROM memo_app_build WHERE platform = ? AND NOT is_ready", platform)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!(
            "
            INSERT INTO memo_app_build (platform, build, version, file_key, file_name, size_bytes, created_at)
            VALUES (?, ?, ?, ?, ?, ?, ?)
            ",
            platform,
            build,
            version,
            file_key,
            file_name,
            new.size,
            Timestamp::now()
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        for left in known.iter().filter(|known| !known.is_ready) {
            self.0.storage.delete_quietly(&left.file_key).await;
        }
        Ok(AppUpload { upload_url })
    }

    /// Hands out a version from now on, if all of it has arrived.
    pub async fn finish(&self, platform: Platform, build: u32) -> Result<AppBuild> {
        let sent = sqlx::query!(
            "SELECT version, file_key, size_bytes, created_at AS `created_at: Timestamp` FROM memo_app_build WHERE platform = ? AND build = ?",
            platform,
            build
        )
        .fetch_optional(&self.0.database)
        .await?
        .ok_or(AppError::MemoAppBuildNotFound)?;
        if self.0.storage.size_of(&sent.file_key).await? != u64::try_from(sent.size_bytes).ok() {
            return Err(AppError::MemoAppBuildIncomplete);
        }
        // Somebody may have begun anew meanwhile.
        let changed = sqlx::query!(
            "UPDATE memo_app_build SET is_ready = TRUE WHERE platform = ? AND build = ? AND file_key = ?",
            platform,
            build,
            sent.file_key
        )
        .execute(&self.0.database)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(AppError::MemoAppBuildNotFound);
        }
        self.forget_old(platform).await?;
        Ok(AppBuild {
            platform,
            version: sent.version,
            build,
            size: sent.size_bytes,
            created_at: sent.created_at,
        })
    }

    async fn forget_old(&self, platform: Platform) -> Result<()> {
        let ready = sqlx::query!(
            "SELECT build, file_key FROM memo_app_build WHERE platform = ? AND is_ready ORDER BY build DESC",
            platform
        )
        .fetch_all(&self.0.database)
        .await?;
        for old in ready.iter().skip(KEPT) {
            sqlx::query!("DELETE FROM memo_app_build WHERE platform = ? AND build = ?", platform, old.build)
                .execute(&self.0.database)
                .await?;
            self.0.storage.delete_quietly(&old.file_key).await;
        }
        Ok(())
    }

    pub async fn newest(&self) -> Result<Vec<AppBuild>> {
        let builds = sqlx::query_as!(
            AppBuild,
            "
            SELECT platform AS `platform: Platform`, version, build, size_bytes AS size, created_at AS `created_at: Timestamp`
            FROM memo_app_build AS newest
            WHERE is_ready AND NOT EXISTS (
                SELECT 1 FROM memo_app_build AS newer
                WHERE newer.platform = newest.platform AND newer.is_ready AND newer.build > newest.build
            )
            ORDER BY platform
            "
        )
        .fetch_all(&self.0.database)
        .await?;
        Ok(builds)
    }

    /// Makes a link to the newest version. Macs save it, and iPhones install it at once.
    pub async fn link(&self, platform: Platform) -> Result<AppLink> {
        let newest = sqlx::query!(
            "SELECT version, file_key, file_name FROM memo_app_build WHERE platform = ? AND is_ready ORDER BY build DESC LIMIT 1",
            platform
        )
        .fetch_optional(&self.0.database)
        .await?
        .ok_or(AppError::MemoAppBuildNotFound)?;
        let lifetime = TimeDelta::from_std(TIME_TO_INSTALL).expect("an hour is short");
        let expires_at = Timestamp::now() + lifetime;
        let url = match platform {
            Platform::Macos => self
                .0
                .storage
                .download_url(&newest.file_key, &newest.file_name, TIME_TO_INSTALL)?
                .into(),
            Platform::Ios => {
                let name = token::generate();
                let manifest = self.0.public_url.to(&format!("/api/memo/app/manifest/{name}"));
                let installable = Installable {
                    file_key: newest.file_key,
                    version: newest.version,
                    expires_at,
                };
                self.0.links.insert(name, installable);
                let manifest: String = byte_serialize(manifest.as_bytes()).collect();
                format!("itms-services://?action=download-manifest&url={manifest}")
            }
        };
        Ok(AppLink { url, expires_at })
    }

    /// Tells an iPhone what to install, in the way in which Apple wants it.
    pub fn manifest(&self, name: &str) -> Result<String> {
        let now = Timestamp::now();
        let found = self.0.links.get(name).filter(|link| link.expires_at > now);
        let Installable { file_key, version, .. } = found.ok_or(AppError::MemoAppBuildNotFound)?;
        let address = self.0.storage.temporary_url(&file_key, TIME_TO_INSTALL)?;
        let address = address.as_str().replace('&', "&amp;");
        Ok(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>items</key><array><dict>
<key>assets</key><array><dict><key>kind</key><string>software-package</string><key>url</key><string>{address}</string></dict></array>
<key>metadata</key><dict>
<key>bundle-identifier</key><string>{BUNDLE}</string>
<key>bundle-version</key><string>{version}</string>
<key>kind</key><string>software</string>
<key>title</key><string>{TITLE}</string>
</dict></dict></array></dict></plist>
"#
        ))
    }
}
