//! Reads JSON by the rules of the schemas that the site checks its forms with. What is wrong first is what the visitor hears about, so
//! values are read in the order of those schemas.

use std::{ops::RangeInclusive, sync::LazyLock};

use chrono::NaiveDate;
use regex::Regex;
use serde_json::{Map, Value};
use url::Url;

use super::TripError;
use crate::javascript::{number, text};

/// Refuses a value for which the site has no sentence of its own.
pub const INVALID: Issue = Issue("error.invalidInput");
const DATE_INVALID: Issue = Issue("validation.dateInvalid");
const LINK_INVALID: Issue = Issue("validation.linkUrlInvalid");
const ATTACHMENT_INVALID: Issue = Issue("validation.attachmentUrlInvalid");
const MAX_URL_LENGTH: usize = 500;
const LINK_SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];
const DATE_FORMAT: &str = "YYYY-MM-DD";

static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "^(?:[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}\
         |00000000-0000-0000-0000-000000000000|ffffffff-ffff-ffff-ffff-ffffffffffff)$",
    )
    .expect("the pattern is valid")
});
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[A-Za-z0-9_'+\-]+\.)*[A-Za-z0-9_'+\-]*[A-Za-z0-9_+-]@(?:[A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$")
        .expect("the pattern is valid")
});

pub type Checked<T> = Result<T, Issue>;

/// What is wrong with a value, as the key of a sentence of the site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue(pub &'static str);

impl From<Issue> for TripError {
    fn from(Issue(message): Issue) -> Self {
        Self::invalid(message)
    }
}

pub trait Input: Sized {
    fn read(value: &Value) -> Checked<Self>;
}

/// The fields of an object. Those that nobody asks for are ignored.
#[derive(Clone, Copy)]
pub struct Fields<'a>(&'a Map<String, Value>);

/// Reads a list. Its length counts only after everything in it was fine.
pub fn list<T: Input>(value: &Value, length: RangeInclusive<usize>) -> Checked<Vec<T>> {
    let items = value.as_array().ok_or(INVALID)?;
    let items: Vec<T> = items.iter().map(T::read).collect::<Checked<_>>()?;
    if length.contains(&items.len()) { Ok(items) } else { Err(INVALID) }
}

/// Counts characters, as the schemas and the columns of the database do.
fn length_of(text: &str) -> usize {
    text.chars().count()
}

/// Reads an identifier in the form in which the server makes them. The text stays as it was sent.
/// Whether a name can stand in an address as it is: only small letters, digits and hyphens.
pub fn is_plain_name(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub fn uuid(text: &str) -> Checked<String> {
    if UUID.is_match(text) { Ok(text.to_owned()) } else { Err(INVALID) }
}

pub fn date(text: &str) -> Checked<NaiveDate> {
    let is_plain = text.len() == DATE_FORMAT.len()
        && text.bytes().zip(DATE_FORMAT.bytes()).all(|(byte, place)| match place {
            b'-' => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().filter(|_| is_plain);
    date.ok_or(DATE_INVALID)
}

/// Reads an address and returns it as the schemas leave it, together with what it means.
fn url(value: &Value) -> Checked<(String, Url)> {
    let trimmed = text::trim(value.as_str().ok_or(INVALID)?);
    let url = Url::parse(trimmed).map_err(|_| INVALID)?;
    let address = trimmed.replace(['\t', '\n', '\r'], "");
    if length_of(&address) > MAX_URL_LENGTH {
        return Err(INVALID);
    }
    Ok((address, url))
}

/// Reads an address that may become a link. Addresses that run scripts or hold data are refused.
fn link(value: &Value) -> Checked<String> {
    let (address, url) = url(value)?;
    if LINK_SCHEMES.contains(&url.scheme()) {
        Ok(address)
    } else {
        Err(LINK_INVALID)
    }
}

impl<'a> Fields<'a> {
    pub fn of(value: &'a Value) -> Checked<Self> {
        value.as_object().map(Self).ok_or(INVALID)
    }

    pub fn get(&self, name: &str) -> Option<&'a Value> {
        self.0.get(name)
    }

    fn required(&self, name: &str) -> Checked<&'a Value> {
        self.get(name).ok_or(INVALID)
    }

    /// A field that counts as empty when it is missing.
    fn nullable(&self, name: &str) -> Option<&'a Value> {
        self.get(name).filter(|value| !value.is_null())
    }

    /// A text without white space around it.
    pub fn text(&self, name: &str, length: RangeInclusive<usize>) -> Checked<String> {
        let trimmed = text::trim(self.required(name)?.as_str().ok_or(INVALID)?);
        if length.contains(&length_of(trimmed)) {
            Ok(trimmed.to_owned())
        } else {
            Err(INVALID)
        }
    }

    /// Like [`Self::text`], with something to say about a text that is too short or too long.
    pub fn text_or(&self, name: &str, length: RangeInclusive<usize>, short: Issue, long: Issue) -> Checked<String> {
        let trimmed = text::trim(self.required(name)?.as_str().ok_or(INVALID)?);
        match length_of(trimmed) {
            count if count < *length.start() => Err(short),
            count if count > *length.end() => Err(long),
            _ => Ok(trimmed.to_owned()),
        }
    }

    /// A text exactly as it was sent.
    pub fn raw_text(&self, name: &str, length: RangeInclusive<usize>) -> Checked<String> {
        let text = self.required(name)?.as_str().ok_or(INVALID)?;
        if length.contains(&length_of(text)) {
            Ok(text.to_owned())
        } else {
            Err(INVALID)
        }
    }

    pub fn optional_text(&self, name: &str, max_length: usize) -> Checked<Option<String>> {
        self.nullable(name).map(|_| self.text(name, 0..=max_length)).transpose()
    }

    pub fn optional_text_or(&self, name: &str, max_length: usize, long: Issue) -> Checked<Option<String>> {
        self.nullable(name)
            .map(|_| self.text_or(name, 0..=max_length, long, long))
            .transpose()
    }

    /// One of several words.
    pub fn choice(&self, name: &str, words: &[&str]) -> Checked<String> {
        let word = self.required(name)?.as_str().filter(|word| words.contains(word));
        word.map(str::to_owned).ok_or(INVALID)
    }

    /// Like [`Self::choice`], with the word that a missing field stands for.
    pub fn choice_or(&self, name: &str, words: &[&str], default: &str) -> Checked<String> {
        self.get(name).map_or_else(|| Ok(default.to_owned()), |_| self.choice(name, words))
    }

    pub fn optional_choice(&self, name: &str, words: &[&str]) -> Checked<Option<String>> {
        self.nullable(name).map(|_| self.choice(name, words)).transpose()
    }

    pub fn integer(&self, name: &str, range: RangeInclusive<i32>) -> Checked<i32> {
        let integer = self.required(name)?.as_number().and_then(number::integer);
        let integer = integer.and_then(|integer| i32::try_from(integer).ok());
        integer.filter(|integer| range.contains(integer)).ok_or(INVALID)
    }

    pub fn optional_integer(&self, name: &str, range: RangeInclusive<i32>) -> Checked<Option<i32>> {
        self.nullable(name).map(|_| self.integer(name, range)).transpose()
    }

    pub fn flag(&self, name: &str) -> Checked<bool> {
        self.required(name)?.as_bool().ok_or(INVALID)
    }

    pub fn flag_or(&self, name: &str, default: bool) -> Checked<bool> {
        self.get(name).map_or(Ok(default), |_| self.flag(name))
    }

    pub fn link(&self, name: &str) -> Checked<String> {
        link(self.required(name)?)
    }

    pub fn optional_link(&self, name: &str) -> Checked<Option<String>> {
        self.nullable(name).map(link).transpose()
    }

    /// The address of a page or a picture on the web.
    pub fn web_address(&self, name: &str) -> Checked<String> {
        let (address, _) = url(self.required(name)?)?;
        if address.starts_with("http://") || address.starts_with("https://") {
            Ok(address)
        } else {
            Err(ATTACHMENT_INVALID)
        }
    }

    pub fn date(&self, name: &str) -> Checked<NaiveDate> {
        date(self.get(name).and_then(Value::as_str).ok_or(DATE_INVALID)?)
    }

    /// Like [`Self::date`], with something else to say about a field that was left empty.
    pub fn date_or(&self, name: &str, empty: Issue) -> Checked<NaiveDate> {
        if self.get(name).and_then(Value::as_str) == Some("") {
            return Err(empty);
        }
        self.date(name)
    }

    pub fn optional_date(&self, name: &str) -> Checked<Option<NaiveDate>> {
        self.nullable(name).map(|_| self.date(name)).transpose()
    }

    pub fn email(&self, name: &str, max_length: usize) -> Checked<String> {
        let email = self.raw_text(name, 0..=max_length)?;
        if EMAIL.is_match(&email) { Ok(email) } else { Err(INVALID) }
    }

    pub fn uuid(&self, name: &str) -> Checked<String> {
        uuid(self.required(name)?.as_str().ok_or(INVALID)?)
    }

    /// The identifier of something that may be new. Unlike other fields, it must not be `null`.
    pub fn id(&self) -> Checked<Option<String>> {
        self.get("id").map(|_| self.uuid("id")).transpose()
    }

    pub fn optional_uuid(&self, name: &str) -> Checked<Option<String>> {
        self.nullable(name).map(|_| self.uuid(name)).transpose()
    }

    pub fn required_list<T: Input>(&self, name: &str, max_length: usize) -> Checked<Vec<T>> {
        list(self.required(name)?, 0..=max_length)
    }

    /// A list that may be missing, which is the same as an empty one.
    pub fn list<T: Input>(&self, name: &str, max_length: usize) -> Checked<Vec<T>> {
        self.get(name).map_or_else(|| Ok(Vec::new()), |value| list(value, 0..=max_length))
    }
}
