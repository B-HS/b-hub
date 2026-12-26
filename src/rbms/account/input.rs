//! What the game and the pages send about accounts. The original server decides what is accepted.

use std::sync::LazyLock;

use garde::Validate;
use regex::Regex;
use serde::Deserialize;

use crate::{extract::Reason, javascript::number::deserialize_integer};

const MAX_LOGIN_ID_LENGTH: usize = 64;
const MIN_PASSWORD_LENGTH: usize = 8;
const MAX_PASSWORD_LENGTH: usize = 128;
const MAX_EMAIL_LENGTH: usize = 255;
const MAX_NAME_LENGTH: usize = 64;
const MAX_LABEL_LENGTH: usize = 64;
const RESERVED_LOGIN_ID: &str = "guest";

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9_'+\-.]*[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$").expect("the expression is valid")
});

/// How somebody registers from the game, or on the page for it.
#[derive(Deserialize, Validate)]
pub struct Registration {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    #[allow(dead_code, reason = "only its form is checked")]
    api_version: i64,
    #[garde(custom(new_login_id))]
    pub id: String,
    #[garde(custom(new_password))]
    pub password: String,
    #[garde(custom(check_email))]
    pub email: String,
    #[garde(custom(check_name))]
    pub name: Option<String>,
}

/// How the game signs in. It also sends an address and a name, which only have to have the right form.
#[derive(Deserialize, Validate)]
pub struct GameSignIn {
    #[serde(default = "first_version", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1))]
    #[allow(dead_code, reason = "only its form is checked")]
    api_version: i64,
    #[garde(custom(any_login_id))]
    pub id: String,
    #[garde(custom(any_password))]
    pub password: String,
    #[garde(custom(optional_email))]
    #[allow(dead_code, reason = "only its form is checked")]
    email: Option<String>,
    #[garde(skip)]
    #[allow(dead_code, reason = "only its form is checked")]
    name: Option<String>,
}

/// An id and a password from a page, for signing in or for linking the account.
#[derive(Deserialize, Validate)]
pub struct Credentials {
    #[garde(custom(any_login_id))]
    pub id: String,
    #[garde(custom(any_password))]
    pub password: String,
}

/// An account that a user of the hub creates for the game.
#[derive(Deserialize, Validate)]
pub struct LinkedRegistration {
    #[garde(custom(new_login_id))]
    pub id: String,
    #[garde(custom(new_password))]
    pub password: String,
    #[garde(custom(check_name))]
    pub name: Option<String>,
}

#[derive(Deserialize, Validate)]
pub struct NewPassword {
    #[garde(custom(new_password))]
    pub password: String,
    /// Whether everybody who is signed in to the account has to sign in again.
    #[serde(default = "yes")]
    #[garde(skip)]
    pub revoke_others: bool,
}

#[derive(Deserialize, Validate)]
pub struct TokenLabel {
    #[serde(default)]
    #[garde(custom(check_label))]
    pub label: String,
}

const fn first_version() -> i64 {
    1
}

const fn yes() -> bool {
    true
}

/// Whether an account can have this id. All others are the id of nobody.
pub fn is_login_id(id: &str) -> bool {
    (1..=MAX_LOGIN_ID_LENGTH).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
}

fn check_length(text: &str, min: usize, max: usize) -> garde::Result {
    let length = text.chars().count();
    if length < min {
        Err(Reason::TooShort.with_limit(min))
    } else if length > max {
        Err(Reason::TooLong.with_limit(max))
    } else {
        Ok(())
    }
}

fn new_login_id(id: &str, (): &()) -> garde::Result {
    check_length(id, 1, MAX_LOGIN_ID_LENGTH)?;
    if is_login_id(id) && !id.eq_ignore_ascii_case(RESERVED_LOGIN_ID) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

fn any_login_id(id: &str, (): &()) -> garde::Result {
    check_length(id, 1, MAX_LOGIN_ID_LENGTH)
}

/// The original server counts new passwords twice: as characters, and as what JavaScript takes for their length.
fn new_password(password: &str, (): &()) -> garde::Result {
    check_length(password, MIN_PASSWORD_LENGTH, MAX_PASSWORD_LENGTH)?;
    if password.encode_utf16().count() > MAX_PASSWORD_LENGTH {
        return Err(Reason::TooLong.with_limit(MAX_PASSWORD_LENGTH));
    }
    Ok(())
}

fn any_password(password: &str, (): &()) -> garde::Result {
    check_length(password, 1, MAX_PASSWORD_LENGTH)
}

fn is_email(email: &str) -> bool {
    !email.starts_with('.') && !email.contains("..") && EMAIL.is_match(email)
}

fn check_email(email: &str, (): &()) -> garde::Result {
    if !is_email(email) {
        return Err(Reason::InvalidFormat.into());
    }
    check_length(email, 0, MAX_EMAIL_LENGTH)
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn optional_email(email: &Option<String>, (): &()) -> garde::Result {
    if email.as_deref().is_none_or(is_email) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

#[allow(clippy::ref_option, reason = "garde passes fields like this")]
fn check_name(name: &Option<String>, (): &()) -> garde::Result {
    name.as_deref().map_or(Ok(()), |name| check_length(name, 1, MAX_NAME_LENGTH))
}

fn check_label(label: &str, (): &()) -> garde::Result {
    check_length(label, 0, MAX_LABEL_LENGTH)
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use super::*;
    use crate::{golden, rbms::extract::parse};

    /// The field that is refused, if any.
    fn refusal<T: DeserializeOwned + Validate<Context = ()>>(body: &Value) -> Value {
        let refused = parse::<T>(body.to_string().as_bytes()).err();
        refused.map_or(Value::Null, |error| error.field().into())
    }

    #[test]
    fn refuses_what_the_original_refuses() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/account-input.json")) {
            let body = &input["body"];
            let refused = match input["schema"].as_str().unwrap() {
                "accountSchema" | "sessionRegisterSchema" => refusal::<Registration>(body),
                "loginSchema" => refusal::<GameSignIn>(body),
                "sessionLoginSchema" => refusal::<Credentials>(body),
                "tokenIssueSchema" => refusal::<TokenLabel>(body),
                schema => panic!("unknown schema {schema}"),
            };
            assert_eq!(refused, output, "{input}");
        }
    }

    #[test]
    fn counts_new_passwords_like_the_original() {
        // What the route of the original server answered to these, which its schema alone does not tell.
        for (character, count, is_accepted) in [
            ("😀", 7, false),
            ("😀", 8, true),
            ("😀", 64, true),
            ("😀", 65, false),
            ("한", 128, true),
        ] {
            let password = character.repeat(count);
            let body = json!({ "id": "a", "password": password, "email": "a@example.test", "name": null });
            let expected = if is_accepted { Value::Null } else { "password".into() };
            assert_eq!(refusal::<Registration>(&body), expected, "{count}");
            assert_eq!(refusal::<LinkedRegistration>(&body), expected, "{count}");
            assert_eq!(refusal::<NewPassword>(&body), expected, "{count}");
            assert_eq!(refusal::<Credentials>(&body), Value::Null, "{count}");
        }
    }

    #[test]
    fn knows_an_id_when_it_sees_one() {
        for id in ["a", "Kuro_neko-1", &"a".repeat(64)] {
            assert!(is_login_id(id), "{id}");
        }
        for id in ["", "a b", "á", "ａ", "a\u{200b}", "a\n", &"a".repeat(65)] {
            assert!(!is_login_id(id), "{id:?}");
        }
    }
}
