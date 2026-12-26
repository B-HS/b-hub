//! What the pages send about accounts. For signing in, the original server decides what is accepted and what is wrong with the rest.

use std::sync::LazyLock;

use garde::Validate;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{
    extract::Reason,
    iidx::{sign_in::SignInError, text::deserialize_trimmed},
    javascript::text::length,
};

const MIN_PASSWORD_LENGTH: usize = 8;
const MAX_PASSWORD_LENGTH: usize = 128;
const MAX_NAME_LENGTH: usize = 40;
/// As much as the columns for names and addresses hold.
pub const MAX_STORED_LENGTH: usize = 255;

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9_'+\-.]*[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$").expect("the expression is valid")
});

#[derive(Debug)]
pub struct SignIn {
    pub email: String,
    pub password: String,
}

#[derive(Debug)]
pub struct SignUp {
    pub name: String,
    pub email: String,
    pub password: String,
}

/// An account that a user of the hub begins.
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct NewName {
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(length(chars, min = 1, max = MAX_NAME_LENGTH))]
    pub name: String,
}

/// The address and the password of an account that a user of the hub wants to have.
#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct Credentials {
    #[garde(custom(check_email))]
    pub email: String,
    #[garde(custom(any_password))]
    pub password: String,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewPassword {
    #[garde(custom(new_password))]
    pub password: String,
    /// Whether everybody who is signed in with the password has to sign in again.
    #[serde(default = "yes")]
    #[garde(skip)]
    pub revoke_others: bool,
}

const fn yes() -> bool {
    true
}

fn is_email(email: &str) -> bool {
    !email.starts_with('.') && !email.contains("..") && EMAIL.is_match(email)
}

fn check_length(text: &str, min: usize, max: usize) -> garde::Result {
    let length = length(text);
    if length < min {
        Err(Reason::TooShort.with_limit(min))
    } else if length > max {
        Err(Reason::TooLong.with_limit(max))
    } else {
        Ok(())
    }
}

fn check_email(email: &str, (): &()) -> garde::Result {
    if is_email(email) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

fn any_password(password: &str, (): &()) -> garde::Result {
    check_length(password, 1, MAX_PASSWORD_LENGTH)
}

fn new_password(password: &str, (): &()) -> garde::Result {
    check_length(password, MIN_PASSWORD_LENGTH, MAX_PASSWORD_LENGTH)
}

/// The fields of a body and what is wrong with them, in the words of better-auth.
struct Fields {
    values: Map<String, Value>,
    problems: Vec<String>,
}

impl Fields {
    fn read(body: &[u8]) -> Result<Self, SignInError> {
        let body = (!body.is_empty()).then(|| serde_json::from_slice(body)).transpose();
        match body.map_err(|_| SignInError::BadRequest)? {
            Some(Value::Object(values)) => Ok(Self {
                values,
                problems: Vec::new(),
            }),
            other => Err(SignInError::ValidationError(format!(
                "[body] Invalid input: expected object, received {}",
                type_of(other.as_ref())
            ))),
        }
    }

    fn refuse(&mut self, name: &str, problem: &str) {
        self.problems.push(format!("[body.{name}] {problem}"));
    }

    fn refuse_type(&mut self, name: &str, expected: &str) {
        let received = type_of(self.values.get(name));
        self.refuse(name, &format!("Invalid input: expected {expected}, received {received}"));
    }

    /// Takes a text that has to be there. Without one, the caller gets another that breaks no further rule.
    fn text(&mut self, name: &str) -> Option<String> {
        if let Some(Value::String(text)) = self.values.get(name) {
            return Some(text.clone());
        }
        self.refuse_type(name, "string");
        None
    }

    /// Checks something that nobody needs, and that the original refuses when it has another type.
    fn check_unused(&mut self, name: &str, expected: &str) {
        let value = self.values.get(name);
        if value.is_some() && type_of(value) != expected {
            self.refuse_type(name, expected);
        }
    }

    fn finish(self) -> Result<(), SignInError> {
        if self.problems.is_empty() {
            Ok(())
        } else {
            Err(SignInError::ValidationError(self.problems.join("; ")))
        }
    }
}

const fn type_of(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn check_new_length(fields: &mut Fields, name: &str, text: &str) {
    if text.chars().count() > MAX_STORED_LENGTH {
        fields.refuse(name, &format!("Too big: expected string to have <={MAX_STORED_LENGTH} characters"));
    }
}

fn refuse_long_password(password: &str) -> Result<(), SignInError> {
    if length(password) > MAX_PASSWORD_LENGTH {
        Err(SignInError::PasswordTooLong)
    } else {
        Ok(())
    }
}

impl SignIn {
    pub fn read(body: &[u8]) -> Result<Self, SignInError> {
        let mut fields = Fields::read(body)?;
        let (email, password) = (fields.text("email"), fields.text("password"));
        fields.check_unused("callbackURL", "string");
        fields.check_unused("rememberMe", "boolean");
        fields.finish()?;
        let (email, password) = (email.unwrap_or_default(), password.unwrap_or_default());
        if !is_email(&email) {
            return Err(SignInError::InvalidEmail);
        }
        refuse_long_password(&password)?;
        Ok(Self { email, password })
    }
}

impl SignUp {
    pub fn read(body: &[u8]) -> Result<Self, SignInError> {
        let mut fields = Fields::read(body)?;
        let (name, email, password) = (fields.text("name"), fields.text("email"), fields.text("password"));
        if let Some(name) = &name {
            check_new_length(&mut fields, "name", name);
        }
        if let Some(email) = &email {
            check_new_length(&mut fields, "email", email);
            if !is_email(email) {
                fields.refuse("email", "Invalid email address");
            }
        }
        if password.as_deref() == Some("") {
            fields.refuse("password", "Too small: expected string to have >=1 characters");
        }
        for name in ["image", "callbackURL"] {
            fields.check_unused(name, "string");
        }
        fields.check_unused("rememberMe", "boolean");
        fields.finish()?;
        let password = password.unwrap_or_default();
        if length(&password) < MIN_PASSWORD_LENGTH {
            return Err(SignInError::PasswordTooShort);
        }
        refuse_long_password(&password)?;
        Ok(Self {
            name: name.unwrap_or_default(),
            email: email.unwrap_or_default(),
            password,
        })
    }
}
