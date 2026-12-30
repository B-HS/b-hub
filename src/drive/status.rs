use serde::{Deserialize, Serialize};

/// Files that lists of the drive show. Those of memos are not among them, although they take up the same space. Uploads that never
/// got anywhere disappear after ten minutes. Those that were being stored stay for a day, because large files take long.
///
/// These conditions are written once, so that lists, sums and deletions agree on what is left of an upload.
pub const LISTED: &str = "(purpose = 'drive' AND (upload_status = 'ready' \
     OR (upload_status IN ('preparing', 'failed') AND created_at >= NOW(3) - INTERVAL 10 MINUTE) \
     OR (upload_status = 'uploading' AND updated_at >= NOW(3) - INTERVAL 1 DAY)))";
/// Files that take up the space of their owner. Uploads reserve it for a day. What the blog shows and what mails carry takes up none, so
/// nobody is kept from writing.
pub const COUNTED: &str = "(purpose IN ('drive', 'memo', 'ai') AND (upload_status = 'ready' \
     OR (upload_status IN ('preparing', 'uploading') AND updated_at >= NOW(3) - INTERVAL 1 DAY)))";
/// Uploads that make way when the same file is sent again.
pub const REPLACEABLE: &str = "(upload_status IN ('preparing', 'failed') \
     OR (upload_status = 'uploading' AND updated_at < NOW(3) - INTERVAL 1 DAY))";
/// Uploads that broke off, which nobody sees any more.
pub const ABANDONED: &str = "(upload_status != 'ready' AND updated_at < NOW(3) - INTERVAL 1 DAY)";

/// What a file is there for. The same file can be there once for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Purpose {
    /// The user has put it into a folder.
    Drive,
    /// It belongs to memos, which delete it when none of them has it anymore.
    Memo,
    /// A post or a message shows it, or leads to it.
    Blog,
    /// It was sent along with a mail, or a mail shows it. The mails of others may still do so.
    Mail,
    /// Somebody has shown it to a model.
    Ai,
}

impl Purpose {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Drive => "drive",
            Self::Memo => "memo",
            Self::Blog => "blog",
            Self::Mail => "mail",
            Self::Ai => "ai",
        }
    }
}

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
