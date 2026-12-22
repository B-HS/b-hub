use std::time::Duration;

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
};
use serde::Deserialize;

use super::{
    mailbox::Result,
    outgoing::{BlindCopies, OutgoingMessage},
};

const TIMEOUT: Duration = Duration::from_mins(1);
/// Connections to this port are encrypted from the start, while those to others are only encrypted later.
const ENCRYPTED_SUBMISSION_PORT: u16 = 465;

/// Where users have their mailbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, strum::EnumString, strum::IntoStaticStr)]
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
}

impl Endpoint {
    fn new(host: &str, port: u16) -> Self {
        Self {
            host: host.to_owned(),
            port,
            is_encrypted: true,
        }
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
    pub async fn send(&self, message: &OutgoingMessage) -> Result<String> {
        let message = message.compose(&self.email, BlindCopies::Hidden)?;
        let parameters = TlsParameters::new_rustls(self.smtp.host.clone())?;
        let tls = match (self.smtp.is_encrypted, self.smtp.port) {
            (true, ENCRYPTED_SUBMISSION_PORT) => Tls::Wrapper(parameters),
            (true, _) => Tls::Required(parameters),
            (false, _) => Tls::Opportunistic(parameters),
        };
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.smtp.host)
            .port(self.smtp.port)
            .tls(tls)
            .credentials(Credentials::new(self.username.clone(), self.password.clone()))
            .timeout(Some(TIMEOUT))
            .build()
            .send_raw(message.envelope(), &message.formatted())
            .await?;
        let id = message.headers().get_raw("Message-ID").unwrap_or_default();
        Ok(id.to_owned())
    }
}
