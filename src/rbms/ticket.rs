//! Tickets into the match server, which has no accounts of its own.

use aws_lc_rs::signature::Ed25519KeyPair;
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use super::{
    RbmsConfig,
    error::{Code, RbmsError, Result},
};
use crate::time::Timestamp;

const VERSION: u8 = 1;
const LIFETIME_SECONDS: i64 = 60;
const MILLIS_PER_SECOND: i64 = 1000;
const LOCAL_HOSTS: [&str; 2] = ["localhost", "127.0.0.1"];

/// Signs who a player is.
pub struct TicketSigner {
    url: String,
    key: Ed25519KeyPair,
}

/// Why there are no tickets, in words that never repeat a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Unavailable {
    MatchServerMissing,
    MatchServerInvalid,
}

/// What a ticket says. The match server reads these names, and the order makes the ticket the same as that of the original server.
#[derive(Serialize, Deserialize)]
struct Claims<'a> {
    v: u8,
    sub: &'a str,
    name: &'a str,
    iat: i64,
    exp: i64,
    jti: &'a str,
}

#[derive(Serialize)]
pub struct Ticket {
    ticket: String,
    url: String,
}

impl From<Unavailable> for RbmsError {
    fn from(reason: Unavailable) -> Self {
        Self::from(Code::ServiceNotConfigured).with_reason(<&str>::from(reason))
    }
}

impl TicketSigner {
    pub fn new(config: &RbmsConfig) -> Result<Self, Unavailable> {
        let (Some(url), Some(key)) = (&config.match_server_url, &config.match_ticket_private_key) else {
            return Err(Unavailable::MatchServerMissing);
        };
        let key = BASE64_STANDARD
            .decode(key)
            .ok()
            .and_then(|key| Ed25519KeyPair::from_pkcs8(&key).ok());
        match key {
            Some(key) if is_server(url) => Ok(Self { url: url.clone(), key }),
            _ => Err(Unavailable::MatchServerInvalid),
        }
    }

    /// Lets a player into the match server for a minute.
    pub fn issue(&self, account_id: &str, name: &str) -> Result<Ticket> {
        let number = Uuid::new_v4().to_string();
        let issued_at = Timestamp::now().millis().div_euclid(MILLIS_PER_SECOND);
        let claims = Claims {
            v: VERSION,
            sub: account_id,
            name,
            iat: issued_at,
            exp: issued_at + LIFETIME_SECONDS,
            jti: &number,
        };
        Ok(Ticket {
            ticket: self.sign(&claims)?,
            url: self.url.clone(),
        })
    }

    /// The signature covers the claims the way they are written in the ticket.
    fn sign(&self, claims: &Claims<'_>) -> Result<String> {
        let claims = serde_json::to_vec(claims).map_err(|error| RbmsError::internal(error.to_string()))?;
        let claims = BASE64_URL_SAFE_NO_PAD.encode(claims);
        let signature = BASE64_URL_SAFE_NO_PAD.encode(self.key.sign(claims.as_bytes()));
        Ok(format!("{claims}.{signature}"))
    }
}

/// Players may only be sent somewhere without encryption on their own computer.
fn is_server(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| match url.scheme() {
        "wss" => true,
        "ws" => url.host_str().is_some_and(|host| LOCAL_HOSTS.contains(&host)),
        _ => false,
    })
}

#[cfg(test)]
pub mod tests {
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
    use serde_json::Value;

    use super::*;

    const CONTRACT: &str = include_str!("../../contract/rbms/match/ticket.json");

    /// Settings with the key of the contract, which is only for tests.
    pub fn config(url: &str) -> RbmsConfig {
        let contract: Value = serde_json::from_str(CONTRACT).unwrap();
        RbmsConfig {
            match_server_url: Some(url.to_owned()),
            match_ticket_private_key: Some(contract["private_key"].as_str().unwrap().to_owned()),
            ..RbmsConfig::default()
        }
    }

    /// Reads a ticket the way the match server does.
    pub fn read(ticket: &str) -> Value {
        let contract: Value = serde_json::from_str(CONTRACT).unwrap();
        let key = BASE64_STANDARD.decode(contract["public_key"].as_str().unwrap()).unwrap();
        let (claims, signature) = ticket.split_once('.').unwrap();
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).unwrap();
        UnparsedPublicKey::new(&ED25519, key).verify(claims.as_bytes(), &signature).unwrap();
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap()
    }

    #[test]
    fn writes_the_ticket_of_the_contract() {
        let contract: Value = serde_json::from_str(CONTRACT).unwrap();
        let claims = contract["claims"].to_string();
        let signer = TicketSigner::new(&config("wss://match.example.test")).ok().unwrap();
        let ticket = signer.sign(&serde_json::from_str(&claims).unwrap()).unwrap();
        assert_eq!(ticket, contract["ticket"].as_str().unwrap());
        assert_eq!(read(&ticket), contract["claims"]);
    }

    #[test]
    fn lets_a_player_in_for_a_minute() {
        let signer = TicketSigner::new(&config("ws://localhost:9000")).ok().unwrap();
        let ticket = signer.issue("account-1", "린").unwrap();
        assert_eq!(ticket.url, "ws://localhost:9000");
        let claims = read(&ticket.ticket);
        assert_eq!(
            (claims["v"].as_i64(), claims["sub"].as_str(), claims["name"].as_str()),
            (Some(1), Some("account-1"), Some("린"))
        );
        assert_eq!(claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(), 60);
        assert!((Timestamp::now().millis() / 1000 - claims["iat"].as_i64().unwrap()).abs() <= 5);
        assert_eq!(claims["jti"].as_str().unwrap().len(), 36);
    }

    #[test]
    fn needs_an_address_and_a_key_that_it_can_use() {
        let refusal = |config: &RbmsConfig| TicketSigner::new(config).err();
        assert_eq!(refusal(&RbmsConfig::default()), Some(Unavailable::MatchServerMissing));
        for url in ["http://match.example.test", "ws://match.example.test", "match.example.test"] {
            assert_eq!(refusal(&config(url)), Some(Unavailable::MatchServerInvalid), "{url}");
        }
        for key in ["not base64", "AAAA"] {
            let config = RbmsConfig {
                match_ticket_private_key: Some(key.to_owned()),
                ..config("wss://match.example.test")
            };
            assert_eq!(refusal(&config), Some(Unavailable::MatchServerInvalid), "{key}");
        }
        assert_eq!(refusal(&config("ws://127.0.0.1:1")), None);
    }
}
