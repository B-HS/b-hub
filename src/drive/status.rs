use serde::{Deserialize, Serialize};

/// Files that lists show. Uploads that never got anywhere disappear after ten minutes. Those that were being stored stay for a
/// day, because large files take long.
///
/// These conditions are written once, so that lists, sums and deletions agree on what is left of an upload.
pub const LISTED: &str = "(upload_status = 'ready' \
     OR (upload_status IN ('preparing', 'failed') AND created_at >= NOW(3) - INTERVAL 10 MINUTE) \
     OR (upload_status = 'uploading' AND updated_at >= NOW(3) - INTERVAL 1 DAY))";
/// Files that take up the space of their owner. Uploads reserve it for a day.
pub const COUNTED: &str = "(upload_status = 'ready' \
     OR (upload_status IN ('preparing', 'uploading') AND updated_at >= NOW(3) - INTERVAL 1 DAY))";
/// Uploads that make way when the same file is sent again.
pub const REPLACEABLE: &str = "(upload_status IN ('preparing', 'failed') \
     OR (upload_status = 'uploading' AND updated_at < NOW(3) - INTERVAL 1 DAY))";
/// Uploads that broke off, which nobody sees any more.
pub const ABANDONED: &str = "(upload_status != 'ready' AND updated_at < NOW(3) - INTERVAL 1 DAY)";

/// How far the upload of a file has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum UploadStatus {
    Preparing,
    Uploading,
    Ready,
    Failed,
    /// Deleted by its owner while the file was still on its way. Only what stores and cleans up files knows of it any more.
    #[serde(skip_deserializing)]
    Deleted,
}
