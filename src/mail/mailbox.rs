use std::{borrow::Cow, collections::HashMap, io};

use futures_util::future::join_all;

use super::{
    gmail::Gmail,
    imap::Imap,
    outgoing::{InvalidMessage, OutgoingMessage},
    remote::{Batch, Changes, Flag, FolderCounts, RemoteAttachment, RemoteFile, RemoteFolder},
    server::MailServer,
    text::DATABASE_FAILURE,
};

pub type Result<T, E = MailboxError> = std::result::Result<T, E>;

/// Why a mail server did not do what it was asked for.
#[derive(Debug, thiserror::Error)]
pub enum MailboxError {
    #[error("OAuth token not found")]
    NoToken,
    #[error("Gmail API error {}", .0.as_u16())]
    Gmail(reqwest::StatusCode),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("OAuth token refresh failed: {0}")]
    Renewal(reqwest::Error),
    /// The answer of an IMAP server that does not want to do something.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Imap(async_imap::error::Error),
    #[error("{0}")]
    Io(#[source] io::Error),
    /// Something else than a mail server may have answered, so nothing of that is repeated.
    #[error("the answer of the mail server cannot be read")]
    Unreadable,
    #[error("the mail server does not answer")]
    Timeout,
    #[error("the address of the mail server is invalid")]
    InvalidHost,
    #[error("{0}")]
    Smtp(#[from] lettre::transport::smtp::Error),
    #[error(transparent)]
    InvalidMessage(#[from] InvalidMessage),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("the attachment does not exist")]
    NoAttachment,
    #[error("Attachment exceeds maximum size (25MB)")]
    TooLarge,
    #[error("the connection of the account was changed in the meantime")]
    Reconnected,
}

impl MailboxError {
    /// What went wrong, as far as it concerns those who look after the account. The rest is only for the log of the hub.
    pub fn explanation(&self) -> Cow<'_, str> {
        match self {
            Self::Database(_) => DATABASE_FAILURE.into(),
            Self::Http(_) => "the mail service does not answer".into(),
            Self::Renewal(_) => "OAuth token refresh failed".into(),
            Self::Smtp(error) if error.is_response() => Self::Unreadable.to_string().into(),
            error => error.to_string().into(),
        }
    }
}

impl From<io::Error> for MailboxError {
    fn from(error: io::Error) -> Self {
        // The IMAP library reports what it cannot read this way, and quotes it.
        if error.kind() == io::ErrorKind::Other {
            Self::Unreadable
        } else {
            Self::Io(error)
        }
    }
}

impl From<async_imap::error::Error> for MailboxError {
    fn from(error: async_imap::error::Error) -> Self {
        match error {
            async_imap::error::Error::No(reason) | async_imap::error::Error::Bad(reason) => {
                Self::Refused(answer_of_server(&reason).to_owned())
            }
            async_imap::error::Error::Io(error) => error.into(),
            async_imap::error::Error::Parse(_) => Self::Unreadable,
            error => Self::Imap(error),
        }
    }
}

/// Finds what a server said inside the description that the IMAP library makes of it.
fn answer_of_server(description: &str) -> &str {
    ["info: Some(\"", "information: Some(\""]
        .into_iter()
        .find_map(|beginning| description.split_once(beginning))
        .and_then(|(_, answer)| answer.rsplit_once("\")"))
        .map_or(description, |(answer, _)| answer)
}

/// How to reach the mailbox of an account.
pub enum Access {
    Gmail(Gmail),
    Server(MailServer),
}

/// An open mailbox.
pub enum Mailbox<'a> {
    Gmail(&'a Gmail),
    Imap(Box<Imap>),
}

/// The folder to look at, and where the last look ended.
pub struct FolderPosition<'a> {
    pub id: &'a str,
    pub cursor: Option<&'a str>,
}

impl Access {
    pub async fn open(&self) -> Result<Mailbox<'_>> {
        Ok(match self {
            Self::Gmail(gmail) => Mailbox::Gmail(gmail),
            Self::Server(server) => Mailbox::Imap(Box::new(Imap::connect(server).await?)),
        })
    }

    /// Sends a message and returns the identifier that the server gave it.
    pub async fn send(&self, message: &OutgoingMessage) -> Result<String> {
        match self {
            Self::Gmail(gmail) => gmail.send(message).await,
            Self::Server(server) => server.send(message).await,
        }
    }
}

impl Mailbox<'_> {
    pub async fn folders(&mut self) -> Result<Vec<RemoteFolder>> {
        match self {
            Self::Gmail(gmail) => gmail.folders().await,
            Self::Imap(imap) => imap.folders().await,
        }
    }

    pub async fn counts(&mut self, folder_ids: &[&str]) -> Result<Vec<FolderCounts>> {
        match self {
            Self::Gmail(gmail) => gmail.counts(folder_ids).await,
            Self::Imap(imap) => Ok(imap.counts(folder_ids).await),
        }
    }

    /// Looks for news in several folders. The failure of one folder does not affect the others.
    pub async fn changes(&mut self, folders: &[FolderPosition<'_>]) -> Vec<Result<Changes>> {
        match self {
            Self::Gmail(gmail) => join_all(folders.iter().map(|folder| gmail.changes(folder))).await,
            Self::Imap(imap) => {
                let mut changes = Vec::with_capacity(folders.len());
                for folder in folders {
                    changes.push(imap.changes(folder).await);
                }
                changes
            }
        }
    }

    pub async fn older_messages(&mut self, folder: &FolderPosition<'_>, limit: usize) -> Result<Batch> {
        match self {
            Self::Gmail(gmail) => gmail.older_messages(folder, limit).await,
            Self::Imap(imap) => imap.older_messages(folder, limit).await,
        }
    }

    pub async fn set_flag(&mut self, folder_id: &str, message_ids: &[&str], flag: Flag, is_set: bool) -> Result<()> {
        match self {
            Self::Gmail(gmail) => gmail.set_flag(message_ids, flag, is_set).await,
            Self::Imap(imap) => imap.set_flag(folder_id, message_ids, flag, is_set).await,
        }
    }

    /// Moves messages and returns the new identifiers of those that got one.
    pub async fn move_messages(&mut self, from: &str, to: &str, message_ids: &[&str]) -> Result<HashMap<String, String>> {
        match self {
            Self::Gmail(gmail) => gmail.move_messages(from, to, message_ids).await.map(|()| HashMap::new()),
            Self::Imap(imap) => imap.move_messages(from, to, message_ids).await,
        }
    }

    /// Deletes messages and returns those that the server kept.
    pub async fn delete_messages<'a>(&mut self, folder_id: &str, message_ids: &[&'a str]) -> Result<Vec<&'a str>> {
        match self {
            Self::Gmail(gmail) => Ok(gmail.trash(message_ids).await),
            Self::Imap(imap) => imap.delete_messages(folder_id, message_ids).await.map(|()| Vec::new()),
        }
    }

    pub async fn attachment(&mut self, folder_id: &str, message_id: &str, attachment_id: &str) -> Result<RemoteFile> {
        match self {
            Self::Gmail(gmail) => gmail.attachment(message_id, attachment_id).await,
            Self::Imap(imap) => imap.attachment(folder_id, message_id, attachment_id).await,
        }
    }

    /// Lists the files of a message again when they are no longer known by their old identifiers.
    pub async fn renamed_attachments(&mut self, message_id: &str) -> Result<Vec<RemoteAttachment>> {
        match self {
            Self::Gmail(gmail) => gmail.attachments(message_id).await,
            Self::Imap(_) => Ok(Vec::new()),
        }
    }

    pub async fn close(self) {
        if let Self::Imap(imap) = self {
            imap.close().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_what_the_server_said() {
        let description = r#"code: None, info: Some("[AUTHENTICATIONFAILED] Authentication failed.")"#;
        assert_eq!(answer_of_server(description), "[AUTHENTICATIONFAILED] Authentication failed.");
        assert_eq!(answer_of_server("code: None, info: None"), "code: None, info: None");
        let description = r#"outcome: ResponseOutcome { code: Some(Nonexistent), information: Some("Mailbox doesn't exist") }"#;
        assert_eq!(answer_of_server(description), "Mailbox doesn't exist");
    }
}
