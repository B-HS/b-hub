use std::fmt::Write;

use serde_json::{Map, Number, Value};

use super::number;

/// The largest name that counts as the place in a list.
const MAX_INDEX: u32 = u32::MAX - 1;

#[derive(Clone, Copy)]
enum Order {
    /// Names that are integers come first, and the rest stays as it is.
    Object,
    Sorted,
}

/// Writes JSON like `JSON.stringify` does with what `JSON.parse` returned.
pub fn to_string(value: &Value) -> String {
    write(value, Order::Object)
}

/// Writes JSON in which the names in objects are sorted, so that values that differ in nothing else have the same text.
pub fn to_sorted_string(value: &Value) -> String {
    write(value, Order::Sorted)
}

/// Sorts the names in all objects. Unlike in [`to_sorted_string`], names that are integers come first once the result is written with
/// [`to_string`], like those of an object that JavaScript filled in this order.
pub fn sort_keys(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sort_keys).collect(),
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.into_iter().map(|(name, value)| (name, sort_keys(value))).collect();
            fields.sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
            Value::Object(fields.into_iter().collect())
        }
        _ => value,
    }
}

fn write(value: &Value, order: Order) -> String {
    let mut text = String::new();
    write_value(&mut text, value, order);
    text
}

fn write_value(text: &mut String, value: &Value, order: Order) {
    match value {
        Value::Number(number) => text.push_str(&write_number(number)),
        Value::Array(items) => {
            text.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_value(text, item, order);
            }
            text.push(']');
        }
        Value::Object(fields) => {
            text.push('{');
            for (index, (name, value)) in ordered(fields, order).into_iter().enumerate() {
                if index > 0 {
                    text.push(',');
                }
                write_literal(text, &Value::from(name.as_str()));
                text.push(':');
                write_value(text, value, order);
            }
            text.push('}');
        }
        Value::Null | Value::Bool(_) | Value::String(_) => write_literal(text, value),
    }
}

/// These look the same in both languages.
fn write_literal(text: &mut String, value: &Value) {
    write!(text, "{value}").expect("writing to a text does not fail");
}

fn write_number(number: &Number) -> String {
    match number::integer(number) {
        Some(integer) => integer.to_string(),
        None => number.as_f64().map_or_else(|| number.to_string(), number::to_string),
    }
}

fn ordered(fields: &Map<String, Value>, order: Order) -> Vec<(&String, &Value)> {
    let mut fields: Vec<_> = fields.iter().collect();
    match order {
        Order::Object => fields.sort_by_key(|(name, _)| index(name).unwrap_or(u32::MAX)),
        Order::Sorted => fields.sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16())),
    }
    fields
}

/// Reads a name that is written like the place in a list.
fn index(name: &str) -> Option<u32> {
    let is_plain = name == "0" || (!name.starts_with('0') && name.bytes().all(|byte| byte.is_ascii_digit()));
    name.parse().ok().filter(|index| is_plain && *index <= MAX_INDEX)
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::golden;

    #[test]
    fn writes_json_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/shared/json-text.json")) {
            let value: Value = serde_json::from_str(input.as_str().unwrap()).unwrap();
            assert_eq!(output["text"], to_string(&value), "{input}");
            assert_eq!(output["sorted"], to_string(&sort_keys(value)), "{input}");
        }
    }

    #[test]
    fn sorts_the_names_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/lazy/stable-json.json")) {
            assert_eq!(output, to_sorted_string(&input));
        }
    }

    #[test]
    fn writes_requests_like_the_original() {
        for (mut input, output) in golden::cases(include_str!("../../tools/compare/golden/trip/request-fingerprint.json")) {
            let path = input["path"].as_str().unwrap().replace("/sites/trip", "").replace("?dry=1", "");
            input["path"] = path.into();
            assert_eq!(output, hex::encode(Sha256::digest(to_string(&input))));
        }
    }
}
