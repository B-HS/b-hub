//! Reads the keys of players that were stored here before the hub did that for all applications.
//!
//! Every key was encrypted with a key of its own, and that one was wrapped with a key of the server. Both name the account and the
//! service that they belong to, so that a row that was copied to somebody else cannot be opened.

use std::{collections::HashMap, sync::LazyLock};

use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{GeneralPurpose, GeneralPurposeConfig},
    prelude::BASE64_STANDARD,
};
use regex::Regex;

use super::Provider;
use crate::cipher::{self, Key, TAG_LENGTH};

const SECRET_LABEL: &str = "rbms-ai-credential|1";
const WRAPPED_KEY_LABEL: &str = "rbms-ai-dek";

static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9_-]{1,32}$").expect("the expression is valid"));
static ENCODED_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9+/]{43}=$").expect("the expression is valid"));
/// The last letter of a key has bits that mean nothing. The original does not care what they are.
const KEY_ENCODING: GeneralPurpose = GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true));

/// Why no key can be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoKeys {
    Missing,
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

/// The keys of the server by their version.
pub struct SecretBox(HashMap<String, Key>);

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
        if keys.contains_key(current) {
            Ok(Self(keys))
        } else {
            Err(NoKeys::Invalid)
        }
    }

    pub fn open(&self, sealed: &Sealed, binding: Binding<'_>) -> Result<String, Unreadable> {
        let Wrapped {
            wrapped_dek,
            dek_iv,
            dek_tag,
            kek_version,
        } = &sealed.wrapped;
        let server_key = self.0.get(kek_version).ok_or(Unreadable::UnknownKey)?;
        let read = || {
            let key = decrypt(server_key, [wrapped_dek, dek_iv, dek_tag], &wrapped_key_label(kek_version, binding))?;
            let key = Key::try_from(key).ok()?;
            let secret = decrypt(&key, [&sealed.ciphertext, &sealed.iv, &sealed.auth_tag], &secret_label(binding))?;
            String::from_utf8(secret).ok()
        };
        read().ok_or(Unreadable::Tampered)
    }
}

fn secret_label(Binding { account_id, provider }: Binding<'_>) -> String {
    format!("{SECRET_LABEL}|{account_id}|{}", provider.name())
}

fn wrapped_key_label(version: &str, Binding { account_id, provider }: Binding<'_>) -> String {
    format!("{WRAPPED_KEY_LABEL}|{version}|{account_id}|{}", provider.name())
}

fn decrypt(key: &Key, [data, iv, tag]: [&String; 3], label: &str) -> Option<Vec<u8>> {
    let [data, iv, tag] = [data, iv, tag].map(|text| BASE64_STANDARD.decode(text).ok());
    let tag = tag.filter(|tag| tag.len() == TAG_LENGTH)?;
    cipher::open(key, &iv?.try_into().ok()?, &[data?, tag].concat(), label.as_bytes())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::golden;

    fn text(value: &Value) -> String {
        value.as_str().unwrap().to_owned()
    }

    #[test]
    fn accepts_the_same_keys_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-key-ring.json")) {
            let reason = SecretBox::new(input["keks"].as_str(), input["current"].as_str()).err();
            let reason = reason.map(|reason| match reason {
                NoKeys::Missing => "ai_credential_kek_missing",
                NoKeys::Invalid => "ai_credential_kek_invalid",
            });
            assert_eq!(output.as_str(), reason, "{input}");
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
            let (name, result) = match secrets.open(&sealed, binding) {
                Ok(secret) => ("plaintext", json!(secret)),
                Err(Unreadable::UnknownKey) => ("reason", json!("unknown_kek")),
                Err(Unreadable::Tampered) => ("reason", json!("tampered")),
            };
            assert_eq!(output[name], result, "{input}");
        }
    }
}
