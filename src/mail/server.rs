use std::time::Duration;

use lettre::transport::smtp::{
    authentication::{Credentials, DEFAULT_MECHANISMS},
    client::{AsyncSmtpConnection, TlsParameters},
    extension::ClientId,
};
use serde::Deserialize;
use tokio::time::timeout;

use super::{
    mailbox::{MailboxError, Result},
    outgoing::{BlindCopies, OutgoingMessage},
};
use crate::public_host;

const TIMEOUT: Duration = Duration::from_mins(1);
/// Somebody waits for the results of testing both servers.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Connections to this port are encrypted from the start, while those to others are only encrypted later.
const ENCRYPTED_SUBMISSION_PORT: u16 = 465;

/// Where users have their mailbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, strum::EnumIter, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Provider {
    Gmail,
    Naver,
    Daum,
    Imap,
}

/// The address of a server that receives or sends messages.
#[derive(Clone)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub is_encrypted: bool,
}

/// A mailbox that is read with IMAP and sends with SMTP.
pub struct MailServer {
    pub email: String,
    pub username: String,
    pub password: String,
    pub imap: Endpoint,
    pub smtp: Endpoint,
    /// The credentials as they are stored, which differ after every change. Missing while there is no account yet.
    pub stored_credentials: Option<String>,
}

impl Endpoint {
    fn new(host: &str, port: u16) -> Self {
        Self {
            host: host.to_owned(),
            port,
            is_encrypted: true,
        }
    }

    pub fn is_same_server(&self, other: &Self) -> bool {
        self.port == other.port && self.host.eq_ignore_ascii_case(&other.host)
    }
}

impl Provider {
    /// The servers for reading and for sending. Users of other providers have to name the hosts.
    pub fn servers(self) -> (Endpoint, Endpoint) {
        match self {
            Self::Naver => (Endpoint::new("imap.naver.com", 993), Endpoint::new("smtp.naver.com", 587)),
            Self::Daum => (Endpoint::new("imap.daum.net", 993), Endpoint::new("smtp.daum.net", 465)),
            Self::Gmail | Self::Imap => (Endpoint::new("", 993), Endpoint::new("", 587)),
        }
    }
}

impl MailServer {
    /// Connects to the server for sending and signs in there.
    async fn connect_for_sending(&self) -> Result<AsyncSmtpConnection> {
        let Endpoint { host, port, is_encrypted } = &self.smtp;
        let addresses = timeout(TIMEOUT, public_host::look_up(host, *port))
            .await
            .map_err(|_| MailboxError::Timeout)??;
        let encryption = TlsParameters::new_rustls(host.clone())?;
        let begins_encrypted = *is_encrypted && *port == ENCRYPTED_SUBMISSION_PORT;
        let first_encryption = begins_encrypted.then(|| encryption.clone());
        let name = ClientId::default();
        let mut connection = AsyncSmtpConnection::connect_tokio1(&*addresses, Some(TIMEOUT), &name, first_encryption, None).await?;
        // Encrypts the connection after all if the server can.
        if !begins_encrypted && (*is_encrypted || connection.can_starttls()) {
            connection.starttls(encryption, &name).await?;
        }
        let credentials = Credentials::new(self.username.clone(), self.password.clone());
        connection.auth(DEFAULT_MECHANISMS, &credentials).await?;
        Ok(connection)
    }

    /// Signs in as if to send something.
    pub async fn test_sending(&self) -> Result<()> {
        let test = async {
            let mut connection = self.connect_for_sending().await?;
            let is_connected = connection.test_connected().await;
            connection.quit().await?;
            if is_connected { Ok(()) } else { Err(MailboxError::Timeout) }
        };
        timeout(TEST_TIMEOUT, test).await.map_err(|_| MailboxError::Timeout)?
    }

    pub async fn send(&self, message: &OutgoingMessage) -> Result<String> {
        let message = message.compose(&self.email, BlindCopies::Hidden)?;
        let mut connection = self.connect_for_sending().await?;
        connection.send(message.envelope(), &message.formatted()).await?;
        connection.abort().await;
        let id = message.headers().get_raw("Message-ID").unwrap_or_default();
        Ok(id.to_owned())
    }
}
