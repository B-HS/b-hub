//! Pictures that somebody is about to send for the blog. They are on the list from the beginning, like files of the drive, but
//! nothing is known about them until they have arrived and were converted.

use serde::Serialize;
use uuid::Uuid;

use super::{Drive, status::Purpose, upload::PUBLIC_FILES};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
    token,
};

/// The largest picture that may be sent.
pub const MAX_PICTURE_BYTES: u64 = 10 * 1024 * 1024;
const LIFETIME_MINUTES: i64 = 10;
const PICTURE_TYPE: &str = "image/webp";
/// Tells what takes files that a picture is coming. It is converted, and waits longer for its turn.
const QUERY: &str = "?kind=picture";

/// Permits to send one picture.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedPicture {
    asset_id: Uuid,
    s3_key: String,
    upload_token: String,
    /// In milliseconds since 1970.
    expires_at: i64,
    upload_url: String,
}

/// Where a picture with an id is.
pub fn picture_key(id: Uuid) -> String {
    format!("{PUBLIC_FILES}{id}.webp")
}

impl Drive {
    pub async fn prepare_picture(&self, user_id: &str) -> Result<PreparedPicture> {
        let (asset_id, upload_token, now) = (Uuid::new_v4(), token::generate(), Timestamp::now());
        let s3_key = picture_key(asset_id);
        sqlx::query!(
            "INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, upload_token,
                                       storage_tiers, purpose, is_public, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, 'preparing', ?, '', ?, TRUE, ?, ?)",
            user_id,
            s3_key,
            format!("{asset_id}.webp"),
            PICTURE_TYPE,
            MAX_PICTURE_BYTES,
            format!("{}_{asset_id}", Purpose::Blog.name()),
            upload_token,
            Purpose::Blog,
            now,
            now
        )
        .execute(&self.database)
        .await?;
        Ok(PreparedPicture {
            asset_id,
            s3_key,
            upload_token,
            expires_at: (now + chrono::TimeDelta::minutes(LIFETIME_MINUTES)).millis(),
            upload_url: format!("{}{QUERY}", self.upload_url),
        })
    }

    /// Whether somebody may be about to send a picture. Nothing large needs to be let in otherwise.
    pub async fn expects_picture(&self) -> Result<bool> {
        let is_expected = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM cloud_assets WHERE purpose = 'blog' AND upload_status = 'preparing' AND created_at >= ?
               ) AS "is_expected: bool""#,
            valid_since()
        );
        Ok(is_expected.fetch_one(&self.database).await?)
    }

    /// Checks whether somebody may send a picture now, without changing anything. Returns who that is.
    pub async fn check_picture(&self, id: Uuid, token: &str) -> Result<String> {
        let row = sqlx::query!(
            "SELECT user_id, upload_token FROM cloud_assets
             WHERE s3_key = ? AND purpose = 'blog' AND upload_status = 'preparing' AND created_at >= ?",
            picture_key(id),
            valid_since()
        );
        let row = row.fetch_optional(&self.database).await?.ok_or(AppError::Unauthorized)?;
        if token::is_same_secret(token, &row.upload_token.unwrap_or_default()) {
            Ok(row.user_id)
        } else {
            Err(AppError::Unauthorized)
        }
    }

    /// Uses up a token, which is good for one picture. Another must not take the place of the first one.
    pub async fn start_picture(&self, id: Uuid, token: &str) -> Result<()> {
        let started = sqlx::query!(
            "UPDATE cloud_assets SET upload_status = 'uploading', updated_at = ?
             WHERE s3_key = ? AND purpose = 'blog' AND upload_status = 'preparing' AND upload_token = ?",
            Timestamp::now(),
            picture_key(id),
            token
        );
        if started.execute(&self.database).await?.rows_affected() == 0 {
            return Err(AppError::Unauthorized);
        }
        Ok(())
    }

    /// Lets the same token be used again, because the picture could not be stored.
    pub async fn give_back_picture(&self, id: Uuid) -> Result<()> {
        sqlx::query!(
            "UPDATE cloud_assets SET upload_status = 'preparing' WHERE s3_key = ? AND purpose = 'blog' AND upload_status = 'uploading'",
            picture_key(id)
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }
}

fn valid_since() -> Timestamp {
    Timestamp::now() - chrono::TimeDelta::minutes(LIFETIME_MINUTES)
}
