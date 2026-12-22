use std::{
    net::{Ipv4Addr, Ipv6Addr},
    time::Duration,
};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    transport::smtp::{
        authentication::Credentials,
        client::{Tls, TlsParameters},
    },
};
use serde::Deserialize;
use url::Host;

use super::{
    mailbox::Result,
    outgoing::{BlindCopies, OutgoingMessage},
};

const TIMEOUT: Duration = Duration::from_mins(1);
/// Connections to this port are encrypted from the start, while those to others are only encrypted later.
const ENCRYPTED_SUBMISSION_PORT: u16 = 465;
const INTERNAL_NAMES: [&str; 4] = ["localhost", "metadata.google.internal", "metadata.google", "kubernetes.default"];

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

/// Whether a host belongs to the network of this server, which users must not reach through it.
pub fn is_internal(host: &str) -> bool {
    let host = host.trim().to_lowercase();
    let parsed = host.parse().map_or_else(|_| Host::parse(&host), |address| Ok(Host::Ipv6(address)));
    match parsed {
        Ok(Host::Domain(name)) => INTERNAL_NAMES.iter().any(|internal| {
            name.strip_suffix(internal)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        }),
        Ok(Host::Ipv4(address)) => is_internal_v4(address),
        Ok(Host::Ipv6(address)) => is_internal_v6(address),
        Err(_) => true,
    }
}

fn is_internal_v4(address: Ipv4Addr) -> bool {
    address.is_loopback() || address.is_private() || address.is_link_local() || address.octets()[0] == 0
}

fn is_internal_v6(address: Ipv6Addr) -> bool {
    address.is_loopback()
        || address.is_unspecified()
        || address.is_unicast_link_local()
        || address.is_unique_local()
        || address.to_ipv4().is_some_and(is_internal_v4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_users_out_of_the_internal_network() {
        for host in [
            "localhost",
            "db.localhost",
            "metadata.google.internal",
            "127.0.0.1",
            "0x7f.0.0.1",
            "0177.0.0.1",
            "10.1.2.3",
            "172.31.0.1",
            "192.168.0.1",
            "169.254.169.254",
            "0.0.0.0",
            "::1",
            "[::1]",
            "::ffff:10.0.0.1",
            "fe80::1",
            "fd00::1",
            "not a host",
        ] {
            assert!(is_internal(host), "{host}");
        }
        for host in [
            "imap.naver.com",
            "172.32.0.1",
            "8.8.8.8",
            "2606:4700::1111",
            "localhost.example.test",
        ] {
            assert!(!is_internal(host), "{host}");
        }
    }
}
