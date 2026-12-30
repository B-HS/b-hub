use std::{fmt, time::Duration};

use super::{Drive, upload::new_key};
use crate::{filename, storage::StorageError, time::Timestamp};

/// Larger files are only kept on Google Drive.
pub const MAX_OBJECT_BYTES: i64 = 100 * 1024 * 1024;
const OBJECT_STORAGE: &str = "L1";
pub(super) const GOOGLE_DRIVE: &str = "L3";
const SEPARATOR: char = ',';
const STORAGE_ATTEMPTS: usize = 3;
const STORAGE_PAUSE: Duration = Duration::from_millis(200);

/// Where a file is stored, kept in the database as a list such as `L1,L3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tiers {
    pub object_storage: bool,
    pub google_drive: bool,
}

impl fmt::Display for Tiers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [(self.object_storage, OBJECT_STORAGE), (self.google_drive, GOOGLE_DRIVE)];
        let names: Vec<_> = names.into_iter().filter_map(|(is_there, name)| is_there.then_some(name)).collect();
        formatter.write_str(&names.join(","))
    }
}

impl Tiers {
    pub fn parse(text: &str) -> Self {
        let has = |tier| text.split(SEPARATOR).any(|name| name.trim() == tier);
        Self {
            object_storage: has(OBJECT_STORAGE),
            google_drive: has(GOOGLE_DRIVE),
        }
    }
}

/// What has to be known about a file to move or delete it.
///
/// Requests for the same file may overlap. So its record is only changed as long as it still says where the file was found.
pub(super) struct StoredFile {
    pub id: i32,
    pub user_id: String,
    pub s3_key: String,
    pub name: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub is_public: bool,
    pub storage_tiers: String,
    pub google_drive_id: Option<String>,
    /// Present while the file is still on its way.
    pub upload_token: Option<String>,
    pub updated_at: Timestamp,
}

/// Selects files that meet a condition.
macro_rules! select_stored {
    ($condition:literal $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            StoredFile,
            r#"SELECT id, user_id, s3_key, original_name AS name, mime_type, size_bytes, is_public AS "is_public: bool", storage_tiers,
                      gdrive_file_id AS google_drive_id, upload_token, updated_at
               FROM cloud_assets
               WHERE "# + $condition
            $(, $argument)*
        )
    };
}
pub(super) use select_stored;

impl StoredFile {
    /// Creates a key for the same file that nobody has seen.
    pub fn new_key(&self) -> String {
        new_key(&self.user_id, &filename::sanitize(&self.name))
    }
}

/// Asks object storage again when it fails. Its failures are mostly short, and each one may lose a file or leave one open.
pub(super) async fn persist<T, F: Future<Output = Result<T, StorageError>>>(request: impl Fn() -> F) -> Result<T, StorageError> {
    for attempt in 1..STORAGE_ATTEMPTS {
        match request().await {
            Err(error) => tracing::warn!(%error, attempt, "object storage failed and is asked again"),
            done => return done,
        }
        tokio::time::sleep(STORAGE_PAUSE).await;
    }
    request().await
}

impl Drive {
    /// Deletes a file from everywhere it may be. The record does not know everything that is in object storage, because uploads and
    /// copies can break off after the file has arrived. What a failure leaves behind of a private file does no harm, because nobody
    /// can reach it. But the caller learns whether object storage has nothing left.
    pub(super) async fn delete_stored(&self, s3_key: &str, google_drive_id: Option<&str>) -> Result<(), StorageError> {
        let (deleted, ()) = tokio::join!(self.delete_object(s3_key), self.delete_from_google_drive(google_drive_id));
        deleted
    }

    pub(super) async fn delete_object(&self, s3_key: &str) -> Result<(), StorageError> {
        let deleted = self.storage.delete(s3_key).await;
        deleted.inspect_err(|error| tracing::warn!(%error, s3_key, "a stored file could not be deleted"))
    }

    pub(super) async fn delete_from_google_drive(&self, id: Option<&str>) {
        if let Some(id) = id
            && let Err(error) = self.google_drive.delete(id).await
        {
            tracing::warn!(%error, id, "a file on Google Drive could not be deleted");
        }
    }

    /// Empties a key before it is forgotten. Returns whether nothing is left there, or a failure when nobody can tell.
    pub(super) async fn empty_key(&self, s3_key: &str) -> Result<bool, StorageError> {
        let Err(error) = persist(|| self.storage.delete(s3_key)).await else {
            return Ok(true);
        };
        tracing::warn!(%error, s3_key, "a file could not be deleted from its old key");
        // What looks like a failure may have been a lost answer.
        Ok(self.storage.open(s3_key).await?.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_combination() {
        for (text, object_storage, google_drive) in [
            ("", false, false),
            ("L1", true, false),
            ("L3", false, true),
            ("L1,L3", true, true),
            ("L2", false, false),
        ] {
            assert_eq!(
                Tiers::parse(text),
                Tiers {
                    object_storage,
                    google_drive
                },
                "{text}"
            );
        }
        for text in ["", "L1", "L3", "L1,L3"] {
            assert_eq!(Tiers::parse(text).to_string(), text);
        }
    }
}
