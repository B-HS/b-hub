//! What the columns of the database can hold, read the way the original server reads it.

use std::{
    fmt::{self, Formatter},
    marker::PhantomData,
    str::FromStr,
};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer},
};
use serde_json::{Number, Value};

use crate::javascript::{
    json,
    number::{self, deserialize_integer},
    text::trim,
};

/// The largest number that a column for short fractions holds.
pub const MAX_SINGLE: f64 = 3.402_823_466e38;
/// The deepest document that a column takes, where a number or an empty list is one level.
pub const MAX_JSON_DEPTH: usize = 100;
/// How long a name in such a document may be, in bytes.
pub const MAX_JSON_KEY_LENGTH: usize = 65_535;
const NOT_IN_RANGE: &str = "expected an integer in range";

/// How many there are of something. Below zero and beyond what a column holds, there is no such number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Count(i32);

/// Text of which only so many characters are kept, instead of refusing what it came with.
#[derive(Clone, Debug, Default)]
pub struct Cut<const LENGTH: usize>(String);

/// A hash in lowercase, which may also be empty or too short to be one.
#[derive(Clone, Debug, Default)]
pub struct Hex<const LENGTH: usize>(String);

/// What the notes of a chart were shuffled with. Older versions of the game sent numbers that JavaScript cannot tell apart, which are
/// stored as zero.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seed(pub i64);

/// Whatever else a client wants to be stored, as the text of an object. As values, it could take forty times as much memory.
#[derive(Clone, Debug)]
pub struct Extra(String);

/// Whatever else a client sends that is not stored, although it has to be something that could be.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unstored;

/// Checks JSON while it is read, and writes it down if somebody needs it.
struct Document {
    text: Option<String>,
    is_storable: bool,
}

/// The next value of a document, which may have only so many levels.
struct Part<'a> {
    document: &'a mut Document,
    levels: usize,
}

/// Something that has to be written as an object. Rust also reads a list of its fields otherwise, even an empty one.
#[derive(Clone, Debug)]
pub struct Object<T>(pub T);

impl Count {
    pub const fn get(self) -> i32 {
        self.0
    }
}

/// Takes the largest number that a column holds for everything beyond it.
impl From<i64> for Count {
    fn from(count: i64) -> Self {
        Self(i32::try_from(count.max(0)).unwrap_or(i32::MAX))
    }
}

/// Reads a column, which holds nothing below zero.
impl From<i32> for Count {
    fn from(count: i32) -> Self {
        Self(count)
    }
}

impl From<Count> for i64 {
    fn from(count: Count) -> Self {
        count.0.into()
    }
}

impl<'de> Deserialize<'de> for Count {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let count = deserialize_integer(deserializer)?;
        if count >= 0 {
            Ok(Self(count))
        } else {
            Err(D::Error::custom(NOT_IN_RANGE))
        }
    }
}

impl<const LENGTH: usize> Cut<LENGTH> {
    fn new(text: &str) -> Self {
        Self(text.chars().take(LENGTH).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de, const LENGTH: usize> Deserialize<'de> for Cut<LENGTH> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| Self::new(&text))
    }
}

/// Reads text without the white space around it. What is missing is empty.
pub fn deserialize_trimmed<'de, D: Deserializer<'de>, const LENGTH: usize>(deserializer: D) -> Result<Cut<LENGTH>, D::Error> {
    Option::<String>::deserialize(deserializer).map(|text| Cut::new(trim(&text.unwrap_or_default())))
}

impl<const LENGTH: usize> Hex<LENGTH> {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_complete(&self) -> bool {
        self.0.len() == LENGTH
    }
}

impl<'de, const LENGTH: usize> Deserialize<'de> for Hex<LENGTH> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let hash = String::deserialize(deserializer)?;
        if hash.len() <= LENGTH && hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(Self(hash))
        } else {
            Err(D::Error::custom("expected a hash in lowercase"))
        }
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, fields: A) -> Result<Object<T>, A::Error> {
        T::deserialize(MapAccessDeserializer::new(fields)).map(Object)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

impl<'de> Deserialize<'de> for Seed {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Number::deserialize(deserializer).map(|seed| Self(number::integer(&seed).unwrap_or_default()))
    }
}

/// Reads something that has to be written as an object into a field of its own type.
pub fn deserialize_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    Object::deserialize(deserializer).map(|Object(value)| value)
}

/// Reads a word by its name. Otherwise something that is no text would count as a mistake in the notation, whose place nobody is told.
pub fn deserialize_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<T, D::Error> {
    let name = String::deserialize(deserializer)?;
    name.parse().map_err(|_| D::Error::custom("this name is not known"))
}

/// Like [`deserialize_name`], for a field that may be `null`. One that may be missing also needs a default.
pub fn deserialize_optional_name<'de, D: Deserializer<'de>, T: FromStr>(deserializer: D) -> Result<Option<T>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    name.map(|name| name.parse().map_err(|_| D::Error::custom("this name is not known")))
        .transpose()
}

/// Like [`deserialize_object`], for a list of them.
pub fn deserialize_objects<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let values = Vec::<Object<T>>::deserialize(deserializer)?;
    Ok(values.into_iter().map(|Object(value)| value).collect())
}

/// Like [`deserialize_objects`], for a list that is only accepted with up to `MAX` of them. See [`deserialize_few`].
pub fn deserialize_few_objects<'de, D: Deserializer<'de>, T: Deserialize<'de>, const MAX: usize>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let values: Vec<Object<T>> = deserialize_few::<_, _, MAX>(deserializer)?;
    Ok(values.into_iter().map(|Object(value)| value).collect())
}

struct FewVisitor<T, const MAX: usize>(PhantomData<T>);

impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for FewVisitor<T, MAX> {
    type Value = Vec<T>;

    fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Vec<T>, A::Error> {
        let mut kept = Vec::new();
        while let Some(item) = items.next_element()? {
            if kept.len() <= MAX {
                kept.push(item);
            }
        }
        Ok(kept)
    }
}

/// Reads a list that is only accepted with up to `MAX` items. Of a longer one, a single item more is kept, by which its rule refuses it.
/// The rest is read as well, because a mistake in it is told first, but it takes no memory.
pub fn deserialize_few<'de, D: Deserializer<'de>, T: Deserialize<'de>, const MAX: usize>(deserializer: D) -> Result<Vec<T>, D::Error> {
    deserializer.deserialize_seq(FewVisitor::<T, MAX>(PhantomData))
}

impl Default for Extra {
    fn default() -> Self {
        Self("{}".to_owned())
    }
}

impl Extra {
    /// Adds a field. It counts instead of one with the same name, because the database keeps the last one.
    pub fn add(&mut self, name: &str, value: impl Into<Value>) {
        self.0.pop();
        if self.0.len() > 1 {
            self.0.push(',');
        }
        for part in [&json::to_string(&name.into()), ":", &json::to_string(&value.into()), "}"] {
            self.0.push_str(part);
        }
    }

    /// The numbers are written like in JavaScript, so that whole ones are stored as such.
    pub fn into_json(self) -> String {
        self.0
    }
}

impl<'de> Deserialize<'de> for Extra {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = read_document(deserializer, Some(String::new()))?;
        Ok(Self(text.unwrap_or_default()))
    }
}

impl<'de> Deserialize<'de> for Unstored {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read_document(deserializer, None).map(|_| Self)
    }
}

/// Reads an object and adds its text to the one that is given.
fn read_document<'de, D: Deserializer<'de>>(deserializer: D, text: Option<String>) -> Result<Option<String>, D::Error> {
    let mut document = Document { text, is_storable: true };
    deserializer.deserialize_map(Part {
        document: &mut document,
        levels: MAX_JSON_DEPTH,
    })?;
    if document.is_storable {
        Ok(document.text)
    } else {
        Err(D::Error::custom("the database cannot store this"))
    }
}

impl Document {
    fn write(&mut self, part: &str) {
        if let Some(text) = &mut self.text {
            text.push_str(part);
        }
    }

    fn write_value(&mut self, value: impl Into<Value>) {
        if self.text.is_some() {
            self.write(&json::to_string(&value.into()));
        }
    }

    /// Ends a list or an object, in which every part was written with a comma behind it.
    fn close(&mut self, is_empty: bool, end: &str) {
        if let Some(text) = &mut self.text {
            if !is_empty {
                text.pop();
            }
            text.push_str(end);
        }
    }
}

impl Part<'_> {
    /// What is inside of this one.
    fn inner(&mut self) -> Part<'_> {
        Part {
            document: self.document,
            levels: self.levels.saturating_sub(1),
        }
    }
}

impl<'de> DeserializeSeed<'de> for Part<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        self.document.is_storable &= self.levels > 0;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Part<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.document.write_value(());
        Ok(())
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        self.document.write_value(value);
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        self.document.write_value(value);
        Ok(())
    }

    fn visit_u64<E>(self, value: u64) -> Result<(), E> {
        self.document.write_value(value);
        Ok(())
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        self.document.write_value(value);
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        self.document.write_value(value);
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut items: A) -> Result<(), A::Error> {
        self.document.write("[");
        let mut is_empty = true;
        while items.next_element_seed(self.inner())?.is_some() {
            self.document.write(",");
            is_empty = false;
        }
        self.document.close(is_empty, "]");
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut fields: A) -> Result<(), A::Error> {
        self.document.write("{");
        let mut is_empty = true;
        while let Some(name) = fields.next_key::<String>()? {
            self.document.is_storable &= name.len() <= MAX_JSON_KEY_LENGTH;
            self.document.write_value(name);
            self.document.write(":");
            fields.next_value_seed(self.inner())?;
            self.document.write(",");
            is_empty = false;
        }
        self.document.close(is_empty, "}");
        Ok(())
    }
}

/// Reads a number that fits into a column of single precision.
pub fn deserialize_single<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let number = f64::deserialize(deserializer)?;
    if number.abs() <= MAX_SINGLE {
        Ok(number)
    } else {
        Err(D::Error::custom("expected a number in range"))
    }
}

/// Reads an integer from a query like `Number(text)`, for which nothing is zero.
pub fn deserialize_text_integer<'de, D: Deserializer<'de>, T: TryFrom<i64>>(deserializer: D) -> Result<T, D::Error> {
    let text = String::deserialize(deserializer)?;
    let text = trim(&text);
    let is_plain = text.bytes().all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte));
    let number = if text.is_empty() {
        Some(0.0)
    } else {
        text.parse().ok().filter(|_| is_plain)
    };
    let integer = number.and_then(Number::from_f64).and_then(|number| number::integer(&number));
    integer
        .and_then(|integer| T::try_from(integer).ok())
        .ok_or_else(|| D::Error::custom(NOT_IN_RANGE))
}

/// Like [`deserialize_text_integer`], for a parameter that also needs a default because it may be missing.
pub fn deserialize_optional_text_integer<'de, D: Deserializer<'de>, T: TryFrom<i64>>(deserializer: D) -> Result<Option<T>, D::Error> {
    deserialize_text_integer(deserializer).map(Some)
}

/// Reads `true` or `false` from a query, in any case.
pub fn deserialize_text_flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let text = String::deserialize(deserializer)?;
    text.to_ascii_lowercase()
        .parse()
        .map_err(|_| D::Error::custom("expected true or false"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn writes_down_what_the_original_stores() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/shared/json-text.json")) {
            let written = serde_json::from_str::<Extra>(&format!(r#"{{ "a": {} }}"#, input.as_str().unwrap()));
            let written: Value = serde_json::from_str(&written.unwrap().into_json()).unwrap();
            let expected: Value = serde_json::from_str(output["text"].as_str().unwrap()).unwrap();
            assert_eq!(written, json!({ "a": expected }), "{input}");
        }
        for (sent, stored) in [
            ("{}", "{}"),
            (r#"{ "a": [ ], "b": { }, "c": [[], {}] }"#, r#"{"a":[],"b":{},"c":[[],{}]}"#),
            (
                r#"{ "a": [1.0, -0.0, 1e2, 1.5, "\t,\"", null, true] }"#,
                r#"{"a":[1,0,100,1.5,"\t,\"",null,true]}"#,
            ),
        ] {
            assert_eq!(serde_json::from_str::<Extra>(sent).unwrap().into_json(), stored);
        }
        assert_eq!(Extra::default().into_json(), "{}");
    }

    #[test]
    fn keeps_no_more_of_a_list_than_shows_that_it_is_too_long() {
        let read = |count: usize| {
            let text = format!("[{}]", vec!["\"a\""; count].join(","));
            deserialize_few::<_, String, 3>(&mut serde_json::Deserializer::from_str(&text)).unwrap()
        };
        for (sent, kept) in [(0, 0), (3, 3), (4, 4), (5, 4), (50_000, 4)] {
            let list = read(sent);
            assert_eq!(list.len(), kept);
            assert!(list.capacity() < 10, "{sent}");
        }
        for wrong in ["null", "{}", "[1]", r#"["a", "a", "a", "a", "a", 1]"#, r#"["a""#] {
            let mut text = serde_json::Deserializer::from_str(wrong);
            assert!(deserialize_few::<_, String, 3>(&mut text).is_err(), "{wrong}");
        }
    }

    #[test]
    fn adds_fields_behind_those_that_came() {
        let mut extra = Extra::default();
        extra.add("flags", vec!["ASSIST"]);
        extra.add("\"", true);
        assert_eq!(extra.into_json(), r#"{"flags":["ASSIST"],"\"":true}"#);
        let mut extra: Extra = serde_json::from_str(r#"{ "flags": 1, "a": {} }"#).unwrap();
        extra.add("flags", 2);
        assert_eq!(extra.into_json(), r#"{"flags":1,"a":{},"flags":2}"#);
    }

    #[test]
    fn refuses_what_the_database_cannot_store() {
        let nested = |lists: usize| format!(r#"{{"a":{}{}}}"#, "[".repeat(lists), "]".repeat(lists));
        let named = |length: usize| format!(r#"{{"b":{{"{}":1}}}}"#, "a".repeat(length));
        for (body, is_accepted) in [
            (nested(99), true),
            (nested(100), false),
            (named(MAX_JSON_KEY_LENGTH), true),
            (named(MAX_JSON_KEY_LENGTH + 1), false),
            ("[]".to_owned(), false),
            ("null".to_owned(), false),
        ] {
            assert_eq!(serde_json::from_str::<Extra>(&body).is_ok(), is_accepted, "{body:.20}");
            assert_eq!(serde_json::from_str::<Unstored>(&body).is_ok(), is_accepted, "{body:.20}");
        }
    }
}
