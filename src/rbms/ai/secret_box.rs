//! Keeps the keys of players the way the original server did, so that it can read what this one wrote and the other way round.
//!
//! Every key is encrypted with a key of its own, and that one is wrapped with a key of the server. Both name the account and the
//! service that they belong to, so that a row that was copied to somebody else cannot be opened.

use std::{collections::HashMap, sync::LazyLock};

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{GeneralPurpose, GeneralPurposeConfig},
    prelude::BASE64_STANDARD,
};
use regex::Regex;

use super::Provider;

const KEY_LENGTH: usize = 32;
const NONCE_LENGTH: usize = 12;
const TAG_LENGTH: usize = 16;
const SECRET_LABEL: &str = "rbms-ai-credential|1";
const WRAPPED_KEY_LABEL: &str = "rbms-ai-dek";

static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9_-]{1,32}$").expect("the expression is valid"));
static ENCODED_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9+/]{43}=$").expect("the expression is valid"));
/// The last letter of a key has bits that mean nothing. The original does not care what they are.
const KEY_ENCODING: GeneralPurpose = GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true));

type Key = [u8; KEY_LENGTH];

/// Why nobody can keep a key. The names are shown on the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
pub enum NoKeys {
    #[strum(serialize = "ai_credential_kek_missing")]
    Missing,
    #[strum(serialize = "ai_credential_kek_invalid")]
    Invalid,
}

/// Why a stored key cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The server does not have the key that this one was wrapped with, which is not the fault of the player.
    UnknownKey,
    Tampered,
}

/// What is stored of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sealed {
    pub ciphertext: String,
    pub iv: String,
    pub auth_tag: String,
    pub wrapped: Wrapped,
}

/// The key that another one was encrypted with, encrypted with one of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrapped {
    pub wrapped_dek: String,
    pub dek_iv: String,
    pub dek_tag: String,
    /// Names the key of the server.
    pub kek_version: String,
}

/// Whom a key belongs to.
#[derive(Clone, Copy)]
pub struct Binding<'a> {
    /// The id of the game account, which is that of the user in the original server. No other id opens what is stored.
    pub account_id: &'a str,
    pub provider: Provider,
}

#[derive(Debug)]
pub struct Opened {
    pub secret: String,
    /// The same key wrapped anew, if the server has a newer key now.
    pub rewrapped: Option<Wrapped>,
}

struct Encrypted {
    data: String,
    iv: String,
    tag: String,
}

/// The keys of the server by their version, and which of them wraps new ones.
pub struct SecretBox {
    keys: HashMap<String, Key>,
    current: (String, Key),
}

impl SecretBox {
    /// Reads the keys from the settings. All of them have to be right.
    pub fn new(keys: Option<&str>, current: Option<&str>) -> Result<Self, NoKeys> {
        let (Some(keys), Some(current)) = (keys.filter(|keys| !keys.is_empty()), current.filter(|current| !current.is_empty())) else {
            return Err(NoKeys::Missing);
        };
        let encoded: HashMap<String, String> = serde_json::from_str(keys).map_err(|_| NoKeys::Invalid)?;
        let keys: Option<HashMap<_, _>> = encoded
            .into_iter()
            .map(|(version, key)| {
                let is_valid = VERSION.is_match(&version) && ENCODED_KEY.is_match(&key);
                let key = KEY_ENCODING.decode(key).ok().filter(|_| is_valid)?;
                Some((version, Key::try_from(key).ok()?))
            })
            .collect();
        let keys = keys.ok_or(NoKeys::Invalid)?;
        let key = *keys.get(current).ok_or(NoKeys::Invalid)?;
        Ok(Self {
            keys,
            current: (current.to_owned(), key),
        })
    }

    pub fn seal(&self, secret: &str, binding: Binding<'_>) -> Sealed {
        let key: Key = random();
        let encrypted = encrypt(&key, secret.as_bytes(), &secret_label(binding));
        Sealed {
            ciphertext: encrypted.data,
            iv: encrypted.iv,
            auth_tag: encrypted.tag,
            wrapped: self.wrap(&key, binding),
        }
    }

    pub fn open(&self, sealed: &Sealed, binding: Binding<'_>) -> Result<Opened, Unreadable> {
        let Wrapped {
            wrapped_dek,
            dek_iv,
            dek_tag,
            kek_version,
        } = &sealed.wrapped;
        let server_key = self.keys.get(kek_version).ok_or(Unreadable::UnknownKey)?;
        let read = || {
            let key = decrypt(server_key, [wrapped_dek, dek_iv, dek_tag], &wrapped_key_label(kek_version, binding))?;
            let key = Key::try_from(key).ok()?;
            let secret = decrypt(&key, [&sealed.ciphertext, &sealed.iv, &sealed.auth_tag], &secret_label(binding))?;
            Some(Opened {
                secret: String::from_utf8(secret).ok()?,
                rewrapped: (*kek_version != self.current.0).then(|| self.wrap(&key, binding)),
            })
        };
        read().ok_or(Unreadable::Tampered)
    }

    fn wrap(&self, key: &Key, binding: Binding<'_>) -> Wrapped {
        let (version, server_key) = &self.current;
        let encrypted = encrypt(server_key, key, &wrapped_key_label(version, binding));
        Wrapped {
            wrapped_dek: encrypted.data,
            dek_iv: encrypted.iv,
            dek_tag: encrypted.tag,
            kek_version: version.clone(),
        }
    }
}

fn secret_label(Binding { account_id, provider }: Binding<'_>) -> String {
    format!("{SECRET_LABEL}|{account_id}|{}", provider.name())
}

fn wrapped_key_label(version: &str, Binding { account_id, provider }: Binding<'_>) -> String {
    format!("{WRAPPED_KEY_LABEL}|{version}|{account_id}|{}", provider.name())
}

fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).expect("the operating system provides randomness");
    bytes
}

fn encrypt(key: &Key, data: &[u8], label: &str) -> Encrypted {
    let nonce: [u8; NONCE_LENGTH] = random();
    let payload = Payload {
        msg: data,
        aad: label.as_bytes(),
    };
    let mut encrypted = Aes256Gcm::new(&(*key).into())
        .encrypt(&nonce.into(), payload)
        .expect("keys are shorter than the limit of the cipher");
    let tag = encrypted.split_off(encrypted.len() - TAG_LENGTH);
    Encrypted {
        data: BASE64_STANDARD.encode(encrypted),
        iv: BASE64_STANDARD.encode(nonce),
        tag: BASE64_STANDARD.encode(tag),
    }
}

fn decrypt(key: &Key, [data, iv, tag]: [&String; 3], label: &str) -> Option<Vec<u8>> {
    let [data, iv, tag] = [data, iv, tag].map(|text| BASE64_STANDARD.decode(text).ok());
    let nonce: [u8; NONCE_LENGTH] = iv?.try_into().ok()?;
    let tag = tag.filter(|tag| tag.len() == TAG_LENGTH)?;
    let encrypted = [data?, tag].concat();
    let payload = Payload {
        msg: &encrypted,
        aad: label.as_bytes(),
    };
    Aes256Gcm::new(&(*key).into()).decrypt(&nonce.into(), payload).ok()
}

#[cfg(test)]
pub mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::golden;

    const OWNER: Binding<'_> = Binding {
        account_id: "rbms-user-owner",
        provider: Provider::Anthropic,
    };

    /// Keys as they are written in the settings.
    pub fn keys(versions: &[(&str, u8)]) -> String {
        let keys = versions
            .iter()
            .map(|(version, byte)| ((*version).to_owned(), BASE64_STANDARD.encode([*byte; KEY_LENGTH]).into()));
        Value::Object(keys.collect()).to_string()
    }

    fn text(value: &Value) -> String {
        value.as_str().unwrap().to_owned()
    }

    #[test]
    fn accepts_the_same_keys_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-key-ring.json")) {
            let reason = SecretBox::new(input["keks"].as_str(), input["current"].as_str()).err();
            assert_eq!(output.as_str(), reason.map(<&str>::from), "{input}");
        }
    }

    #[test]
    fn opens_what_the_original_sealed() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-secret.json")) {
            let secrets = SecretBox::new(input["keks"].as_str(), input["current"].as_str()).ok().unwrap();
            let sealed = &input["sealed"];
            let sealed = Sealed {
                ciphertext: text(&sealed["ciphertext"]),
                iv: text(&sealed["iv"]),
                auth_tag: text(&sealed["authTag"]),
                wrapped: Wrapped {
                    wrapped_dek: text(&sealed["wrappedDek"]),
                    dek_iv: text(&sealed["dekIv"]),
                    dek_tag: text(&sealed["dekTag"]),
                    kek_version: text(&sealed["kekVersion"]),
                },
            };
            let binding = Binding {
                account_id: input["binding"]["userId"].as_str().unwrap(),
                provider: input["binding"]["provider"].as_str().unwrap().parse().unwrap(),
            };
            let result = match secrets.open(&sealed, binding) {
                Ok(Opened { secret, rewrapped }) => {
                    json!({ "plaintext": secret, "rewrapped_as": rewrapped.map(|wrapped| wrapped.kek_version) })
                }
                Err(Unreadable::UnknownKey) => json!({ "reason": "unknown_kek" }),
                Err(Unreadable::Tampered) => json!({ "reason": "tampered" }),
            };
            assert_eq!(result, output, "{input}");
        }
    }

    #[test]
    fn opens_what_it_sealed_with_older_and_newer_keys() {
        let secret = "비밀-key";
        let old = SecretBox::new(Some(&keys(&[("v1", 1)])), Some("v1")).ok().unwrap();
        let sealed = old.seal(secret, OWNER);
        assert_ne!(sealed, old.seal(secret, OWNER));
        let opened = old.open(&sealed, OWNER).unwrap();
        assert_eq!((opened.secret.as_str(), opened.rewrapped), (secret, None));

        let both = SecretBox::new(Some(&keys(&[("v1", 1), ("v2", 2)])), Some("v2")).ok().unwrap();
        let wrapped = both.open(&sealed, OWNER).unwrap().rewrapped.unwrap();
        let rewrapped = Sealed { wrapped, ..sealed.clone() };
        let new = SecretBox::new(Some(&keys(&[("v2", 2)])), Some("v2")).ok().unwrap();
        let opened = new.open(&rewrapped, OWNER).unwrap();
        assert_eq!((opened.secret.as_str(), opened.rewrapped), (secret, None));
        assert_eq!(new.open(&sealed, OWNER).unwrap_err(), Unreadable::UnknownKey);
    }
}
