use super::Drive;

const OBJECT_STORAGE: &str = "L1";
const GOOGLE_DRIVE: &str = "L3";
const SEPARATOR: char = ',';

/// Where a file is stored, kept in the database as a list such as `L1,L3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tiers {
    pub object_storage: bool,
    pub google_drive: bool,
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

impl Drive {
    /// Deletes a file from everywhere it is stored. Failures leave an unreachable object behind, which does no harm.
    pub(super) async fn delete_stored(&self, s3_key: &str, tiers: Tiers, google_drive_id: Option<&str>) {
        let from_storage = async {
            if tiers.object_storage
                && let Err(error) = self.storage.delete(s3_key).await
            {
                tracing::warn!(%error, s3_key, "a stored file could not be deleted");
            }
        };
        let from_google_drive = async {
            if tiers.google_drive
                && let Some(id) = google_drive_id
                && let Err(error) = self.google_drive.delete(id).await
            {
                tracing::warn!(%error, id, "a file on Google Drive could not be deleted");
            }
        };
        tokio::join!(from_storage, from_google_drive);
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
    }
}
