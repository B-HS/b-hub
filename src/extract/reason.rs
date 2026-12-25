//! Finds out what is wrong with input, in words that clients translate for their users.
//!
//! The rules of `garde` and the deserializers of `serde` only write sentences. Those may repeat what was sent, which can be a
//! password or a key, so the client and the log both get the place and the reason instead.

use std::{borrow::Cow, error::Error as _, fmt::Display, iter, mem};

use axum::extract::rejection::QueryRejection;
use garde::{
    Validate,
    i18n::{I18n, InvalidCreditCard, InvalidEmail, InvalidPhoneNumber, InvalidUrl, IpKind, with_i18n},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Number, Value};
use serde_path_to_error::Path;

use crate::error::{AppError, Invalid, InvalidField};

/// Bodies may contain long lists of wrong values. Forms do not need more of them than this.
const MAX_FIELDS: usize = 100;

/// Why a value was refused. Rules of our own can name one of these as their message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::Display, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Reason {
    Required,
    TooShort,
    TooLong,
    OutOfRange,
    InvalidFormat,
    InvalidType,
    InvalidValue,
    /// Something ends before it starts.
    BeforeStart,
}

impl Reason {
    /// The message of a rule of our own that has a limit.
    pub fn with_limit(self, limit: impl Display) -> garde::Error {
        garde::Error::new(format!("{self} {limit}"))
    }
}

/// The message of a rule of our own.
impl From<Reason> for garde::Error {
    fn from(reason: Reason) -> Self {
        Self::new(reason)
    }
}

/// Makes `garde` answer with reasons, followed by the limit if there is one.
struct Reasons;

fn reason(reason: Reason) -> Cow<'static, str> {
    Cow::Borrowed(reason.into())
}

fn reason_with_limit(reason: Reason, limit: &dyn Display) -> Cow<'static, str> {
    Cow::Owned(format!("{reason} {limit}"))
}

impl I18n for Reasons {
    fn length_lower_than(&self, min: usize) -> Cow<'static, str> {
        reason_with_limit(Reason::TooShort, &min)
    }

    fn length_greater_than(&self, max: usize) -> Cow<'static, str> {
        reason_with_limit(Reason::TooLong, &max)
    }

    fn range_lower_than(&self, min: &dyn Display) -> Cow<'static, str> {
        reason_with_limit(Reason::OutOfRange, min)
    }

    fn range_greater_than(&self, max: &dyn Display) -> Cow<'static, str> {
        reason_with_limit(Reason::OutOfRange, max)
    }

    fn credit_card_invalid(&self, _: InvalidCreditCard) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn pattern_no_match(&self, _: &dyn Display) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn contains_missing(&self, _: &dyn Display) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn url_invalid(&self, _: InvalidUrl) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn prefix_missing(&self, _: &dyn Display) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn suffix_missing(&self, _: &dyn Display) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn phone_number_invalid(&self, _: InvalidPhoneNumber) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn ip_invalid(&self, _: IpKind) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn matches_field_mismatch(&self, _: &dyn Display) -> Cow<'static, str> {
        reason(Reason::InvalidValue)
    }

    fn email_invalid(&self, _: InvalidEmail) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn ascii_invalid(&self) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn alphanumeric_invalid(&self) -> Cow<'static, str> {
        reason(Reason::InvalidFormat)
    }

    fn required_not_set(&self) -> Cow<'static, str> {
        reason(Reason::Required)
    }
}

/// Reads what [`Reasons`] wrote. Rules of our own may say anything else, which is not passed on.
fn read_message(message: &str) -> (Reason, Option<Number>) {
    let (name, limit) = message.split_once(' ').unwrap_or((message, ""));
    match name.parse() {
        Ok(reason) => (reason, limit.parse().ok()),
        Err(_) => (Reason::InvalidValue, None),
    }
}

/// Rules know values by the names of their fields, which requests write in camel case.
fn camel_case(path: &str) -> String {
    let mut is_word_start = false;
    let mut converted = String::with_capacity(path.len());
    for char in path.chars() {
        if char == '_' {
            is_word_start = true;
        } else if mem::take(&mut is_word_start) {
            converted.push(char.to_ascii_uppercase());
        } else {
            converted.push(char);
        }
    }
    converted
}

/// Applies the rules of a value.
pub fn check<T: Validate<Context = ()>>(value: &T) -> Result<(), Invalid> {
    with_i18n(Reasons, || value.validate()).map_err(|report| {
        let fields = report.iter().take(MAX_FIELDS).map(|(path, error)| {
            let (reason, limit) = read_message(error.message());
            InvalidField {
                limit,
                ..InvalidField::new(camel_case(&path.to_string()), reason)
            }
        });
        Invalid::values(fields.collect())
    })
}

/// Describes a value that could not be read. The beginning of the sentence is all that tells why.
/// Without a path, all of the input is meant.
fn unreadable(path: &Path, message: &str) -> InvalidField {
    let mut path = if path.iter().len() == 0 { String::new() } else { path.to_string() };
    let named = [("missing field `", Reason::Required), ("duplicate field `", Reason::InvalidValue)]
        .into_iter()
        .find_map(|(beginning, reason)| Some((message.strip_prefix(beginning)?.split('`').next()?, reason)));
    let reason = if let Some((name, reason)) = named {
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(name);
        reason
    } else if message.starts_with("invalid type") {
        Reason::InvalidType
    } else if message.starts_with("invalid value: integer") || message.starts_with("number too") {
        Reason::OutOfRange
    } else if [
        "invalid value",
        "invalid length",
        "unknown variant",
        "unknown field",
        "data did not match any variant",
    ]
    .iter()
    .any(|beginning| message.starts_with(beginning))
    {
        Reason::InvalidValue
    } else {
        Reason::InvalidFormat
    };
    InvalidField::new(path, reason)
}

/// No form can point to all of its values at once.
fn has_place(field: &InvalidField) -> bool {
    !field.path.is_empty()
}

/// Mistakes in the notation itself do not belong to any value.
fn broken(error: &serde_json::Error) -> Invalid {
    Invalid {
        reason: format!("the JSON is broken at line {} column {}", error.line(), error.column()),
        fields: Vec::new(),
    }
}

/// Reads JSON.
pub fn from_json<T: DeserializeOwned>(body: &[u8]) -> Result<T, Invalid> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let value = serde_path_to_error::deserialize(&mut deserializer).map_err(|error| {
        let cause = error.inner();
        if !cause.is_data() {
            return broken(cause);
        }
        let mut invalid = Invalid::values(vec![unreadable(error.path(), &cause.to_string())]);
        invalid.fields.retain(has_place);
        invalid
    })?;
    deserializer.end().map_err(|error| broken(&error))?;
    Ok(value)
}

/// Reads a part of a body whose type depends on another part, as the content of a resume depends on its type.
/// Mistakes are named by their place in the whole body, which has this part at `name`.
pub fn read_part<T: DeserializeOwned + Validate<Context = ()>>(name: &str, value: Value) -> Result<T, AppError> {
    let read = || {
        let value = serde_path_to_error::deserialize(value).map_err(|error| vec![unreadable(error.path(), &error.inner().to_string())])?;
        check(&value).map_err(|invalid| invalid.fields)?;
        Ok(value)
    };
    read().map_err(|mut fields: Vec<InvalidField>| {
        for field in &mut fields {
            let separator = if field.path.is_empty() || field.path.starts_with('[') {
                ""
            } else {
                "."
            };
            field.path = format!("{name}{separator}{}", field.path);
        }
        AppError::invalid_fields(fields)
    })
}

/// Finds out which parameter of a query could not be read.
pub fn from_query(rejection: &QueryRejection) -> Invalid {
    let causes = iter::successors(rejection.source(), |&error| error.source());
    let field = causes
        .filter_map(|error| error.downcast_ref::<serde_path_to_error::Error<serde::de::value::Error>>())
        .map(|error| unreadable(error.path(), &error.inner().to_string()))
        .find(has_place);
    match field {
        Some(field) => Invalid::values(vec![field]),
        None => Invalid {
            reason: "the query cannot be read".to_owned(),
            fields: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use axum::{extract::Query, http::Uri};
    use garde::Validate;
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Deserialize, Validate)]
    #[serde(rename_all = "camelCase")]
    #[garde(allow_unvalidated)]
    struct Tool {
        #[garde(length(chars, min = 1, max = 3))]
        label: String,
        #[serde(default)]
        #[garde(range(max = 9))]
        sort_order: u8,
        #[garde(inner(custom(is_known)))]
        icon: Option<String>,
    }

    #[derive(Debug, Deserialize, Validate)]
    struct Contact {
        #[garde(email)]
        email: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Kind {
        Web,
    }

    #[derive(Debug, Deserialize, Validate)]
    #[garde(allow_unvalidated)]
    struct Form {
        #[garde(range(min = -1, max = 9))]
        priority: i8,
        #[garde(dive)]
        profile: Contact,
        #[serde(default)]
        #[garde(length(max = 2), dive)]
        tools: Vec<Tool>,
        #[expect(dead_code, reason = "only reading it matters")]
        kind: Option<Kind>,
        #[expect(dead_code, reason = "only reading it matters")]
        either: Option<Either>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(untagged)]
    #[expect(dead_code, reason = "only reading them matters")]
    enum Either {
        Text(String),
        Number(i32),
    }

    fn is_known(icon: &str, (): &()) -> garde::Result {
        match icon {
            "star" => Ok(()),
            "" => Err(Reason::Required.into()),
            "sunflower" => Err(Reason::TooLong.with_limit(8)),
            _ => Err(garde::Error::new(format!("unknown icon {icon}"))),
        }
    }

    fn fields(body: &str) -> Vec<(String, Reason, Option<i64>)> {
        let result = from_json::<Form>(body.as_bytes()).and_then(|form| check(&form));
        let fields = result.expect_err(body).fields.into_iter();
        fields
            .map(|field| (field.path, field.reason, field.limit.and_then(|limit| limit.as_i64())))
            .collect()
    }

    fn form(changes: &str) -> String {
        format!(r#"{{"priority":1,"profile":{{"email":"a@example.test"}}{changes}}}"#)
    }

    #[test]
    fn points_to_values_that_break_a_rule() {
        let field = |path: &str, reason, limit| (path.to_owned(), reason, limit);
        for (body, expected) in [
            (
                form(r#","tools":[{"label":"가"},{"label":""},{"label":"가나다라"}]"#),
                vec![
                    field("tools[1].label", Reason::TooShort, Some(1)),
                    field("tools[2].label", Reason::TooLong, Some(3)),
                    field("tools", Reason::TooLong, Some(2)),
                ],
            ),
            (
                form(r#","tools":[{"label":"a","icon":"moon"},{"label":"a","icon":""}]"#),
                vec![
                    field("tools[0].icon", Reason::InvalidValue, None),
                    field("tools[1].icon", Reason::Required, None),
                ],
            ),
            (
                form(r#","tools":[{"label":"a","icon":"sunflower"}]"#),
                vec![field("tools[0].icon", Reason::TooLong, Some(8))],
            ),
            (
                form(r#","tools":[{"label":"a","sortOrder":10}]"#),
                vec![field("tools[0].sortOrder", Reason::OutOfRange, Some(9))],
            ),
            (
                r#"{"priority":10,"profile":{"email":"nobody"}}"#.to_owned(),
                vec![
                    field("priority", Reason::OutOfRange, Some(9)),
                    field("profile.email", Reason::InvalidFormat, None),
                ],
            ),
            (
                r#"{"priority":-2,"profile":{"email":"a@example.test"}}"#.to_owned(),
                vec![field("priority", Reason::OutOfRange, Some(-1))],
            ),
        ] {
            assert_eq!(fields(&body), expected, "{body}");
        }
    }

    #[test]
    fn points_to_values_that_cannot_be_read() {
        for (body, path, reason) in [
            (r#"{"profile":{"email":"a@example.test"}}"#.to_owned(), "priority", Reason::Required),
            (r#"{"priority":1,"profile":{}}"#.to_owned(), "profile.email", Reason::Required),
            (form(r#","tools":[{"label":"a"},{}]"#), "tools[1].label", Reason::Required),
            (form(r#","tools":[{"label":1}]"#), "tools[0].label", Reason::InvalidType),
            (
                form(r#","tools":[{"label":"a","sortOrder":"1"}]"#),
                "tools[0].sortOrder",
                Reason::InvalidType,
            ),
            (form(r#","tools":null"#), "tools", Reason::InvalidType),
            (form(r#","kind":"none""#), "kind", Reason::InvalidValue),
            (form(r#","kind":"web","kind":"web""#), "kind", Reason::InvalidValue),
            (form(r#","either":true"#), "either", Reason::InvalidValue),
            (
                r#"{"priority":300,"profile":{"email":"a@example.test"}}"#.to_owned(),
                "priority",
                Reason::OutOfRange,
            ),
        ] {
            assert_eq!(fields(&body), [(path.to_owned(), reason, None)], "{body}");
        }
    }

    #[test]
    fn points_into_a_part_from_the_whole_body() {
        let tool = |value| read_part::<Tool>("tool", value);
        assert_eq!(tool(json!({ "label": "a" })).unwrap().label, "a");
        for (value, path, reason) in [
            (json!({}), "tool.label", Reason::Required),
            (json!({ "label": "" }), "tool.label", Reason::TooShort),
            (json!({ "label": "a", "sortOrder": 10 }), "tool.sortOrder", Reason::OutOfRange),
            (
                json!({ "label": "a", "sortOrder": "s3cret" }),
                "tool.sortOrder",
                Reason::InvalidType,
            ),
            (json!("s3cret"), "tool", Reason::InvalidType),
            (Value::Null, "tool", Reason::InvalidType),
        ] {
            let Err(AppError::ValidationError(invalid)) = tool(value) else {
                panic!("{path} is accepted");
            };
            let found: Vec<_> = invalid.fields.iter().map(|field| (field.path.as_str(), field.reason)).collect();
            assert_eq!(found, [(path, reason)]);
            assert_eq!(invalid.reason, format!("{path}: {reason}"));
        }
        let Err(AppError::ValidationError(invalid)) = read_part::<Vec<Tool>>("tools", json!([{}])) else {
            panic!("a tool without a label is accepted");
        };
        assert_eq!(invalid.fields[0].path, "tools[0].label");
    }

    #[test]
    fn points_nowhere_when_the_body_itself_is_broken() {
        for body in ["{bad", "", r#"{"priority":1"#, "[1]", "1", &format!("{} x", form(""))] {
            assert_eq!(fields(body), [], "{body}");
        }
    }

    #[test]
    fn limits_how_many_values_it_names() {
        #[derive(Validate)]
        struct Many {
            #[garde(inner(length(min = 1)))]
            names: Vec<String>,
        }
        let many = Many {
            names: vec![String::new(); MAX_FIELDS + 1],
        };
        assert_eq!(check(&many).unwrap_err().fields.len(), MAX_FIELDS);
    }

    #[test]
    fn never_repeats_what_was_sent() {
        let secret = "s3cret";
        let assert_secrecy = |invalid: &Invalid, input: &str| {
            assert!(!invalid.reason.is_empty(), "{input}");
            assert!(!invalid.reason.contains(secret), "{input}: {}", invalid.reason);
            assert!(!serde_json::to_string(&invalid.fields).unwrap().contains(secret), "{input}");
        };
        for body in [
            form(&format!(r#","tools":[{{"label":"{secret}","icon":"{secret}"}}]"#)),
            form(&format!(r#","kind":"{secret}""#)),
            form(&format!(r#","tools":"{secret}""#)),
            format!(r#"{{"priority":1,"profile":{{"email":"{secret}"}}}}"#),
            format!(r#"{{"priority":1,"profile":"{secret}"}}"#),
        ] {
            let invalid = from_json::<Form>(body.as_bytes()).and_then(|form| check(&form)).unwrap_err();
            assert!(!invalid.fields.is_empty(), "{body}");
            assert_secrecy(&invalid, &body);
        }
        for body in [format!(r#""{secret}""#), format!("{{{secret}"), format!("{} {secret}", form(""))] {
            assert_secrecy(&from_json::<Form>(body.as_bytes()).unwrap_err(), &body);
        }
        for value in [json!(secret), json!({ "label": secret }), json!({ "label": "a", "icon": secret })] {
            let input = value.to_string();
            let Err(AppError::ValidationError(invalid)) = read_part::<Tool>("tool", value) else {
                panic!("{input} is accepted");
            };
            assert_secrecy(&invalid, &input);
        }
    }

    #[test]
    fn tells_the_log_where_the_mistake_is() {
        let reason = |body: &str| from_json::<Form>(body.as_bytes()).and_then(|form| check(&form)).unwrap_err().reason;
        assert_eq!(reason(&form(r#","tools":[{"label":1}]"#)), "tools[0].label: invalid_type");
        assert_eq!(
            reason(r#"{"priority":10,"profile":{"email":"nobody"}}"#),
            "priority: out_of_range, profile.email: invalid_format"
        );
        assert_eq!(reason("1"), "invalid_type");
        assert_eq!(reason("{\n  bad"), "the JSON is broken at line 2 column 3");
    }

    #[test]
    fn points_to_parameters() {
        #[derive(Debug, Deserialize)]
        #[expect(dead_code, reason = "only reading them matters")]
        struct Parameters {
            page: u32,
            kind: Option<Kind>,
        }
        for (query, path, reason) in [
            ("", "page", Reason::Required),
            ("page=a", "page", Reason::InvalidFormat),
            ("page=-1", "page", Reason::InvalidFormat),
            ("page=4294967296", "page", Reason::OutOfRange),
            ("page=1&kind=none", "kind", Reason::InvalidValue),
            ("page=1&page=1", "page", Reason::InvalidValue),
        ] {
            let uri: Uri = format!("/list?{query}").parse().unwrap();
            let rejection = Query::<Parameters>::try_from_uri(&uri).unwrap_err();
            let [field] = &from_query(&rejection).fields[..] else {
                panic!("{query}");
            };
            assert_eq!((field.path.as_str(), field.reason), (path, reason), "{query}");
            assert_eq!(from_query(&rejection).reason, format!("{path}: {reason}"), "{query}");
        }
    }
}
