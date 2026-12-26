use serde_json::{Map, Value, json};

use crate::javascript::{number, text};

/// The form of an answer. The AI services are asked for exactly this, and what they answer is checked against it.
///
/// It only has what all services understand, so there are neither optional values nor several forms for the same one.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// The names of an object, all of which are required. Others are left out when an answer is read.
    Object(&'static [(&'static str, Shape)]),
    List(&'static Shape),
    /// A list that has something in it, but not more than this. The services are only told about the first.
    Filled(&'static Shape, usize),
    Text,
    /// A text without white space around it that has at most so many characters. The services are not told about it.
    Line(usize),
    Number,
    Integer,
    Choice(&'static [&'static str]),
}

impl Shape {
    /// Describes the form as JSON Schema, with the names in the same order as in the original server. They are part of what is sent.
    pub fn schema(&self) -> Value {
        match self {
            Self::Object(fields) => {
                let properties: Map<_, _> = fields.iter().map(|(name, shape)| ((*name).to_owned(), shape.schema())).collect();
                let required: Vec<_> = fields.iter().map(|(name, _)| *name).collect();
                json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
            }
            Self::List(item) => json!({ "type": "array", "items": item.schema() }),
            Self::Filled(item, _) => json!({ "minItems": 1, "type": "array", "items": item.schema() }),
            Self::Text | Self::Line(_) => json!({ "type": "string" }),
            Self::Number => json!({ "type": "number" }),
            Self::Integer => json!({ "type": "integer" }),
            Self::Choice(choices) => json!({ "type": "string", "enum": choices }),
        }
    }

    /// Reads a value that has this form. Names come in the order of the form, and whole numbers lose their point.
    pub fn read(&self, value: Value) -> Option<Value> {
        match (self, value) {
            (Self::Object(fields), Value::Object(mut values)) => {
                let read = |(name, shape): &(&str, Self)| Some(((*name).to_owned(), shape.read(values.remove(*name)?)?));
                fields.iter().map(read).collect::<Option<Map<_, _>>>().map(Value::Object)
            }
            (Self::List(item), Value::Array(items)) => items.into_iter().map(|value| item.read(value)).collect(),
            (Self::Filled(item, max), Value::Array(items)) if (1..=*max).contains(&items.len()) => {
                items.into_iter().map(|value| item.read(value)).collect()
            }
            (Self::Text, value @ Value::String(_)) => Some(value),
            (Self::Line(max), Value::String(line)) => {
                let line = text::trim(&line);
                (line.chars().count() <= *max).then(|| line.into())
            }
            (Self::Number, Value::Number(number)) => match number::integer(&number) {
                Some(integer) => Some(integer.into()),
                None => number.as_f64().map(Value::from),
            },
            (Self::Integer, Value::Number(number)) => number::integer(&number).map(Value::from),
            (Self::Choice(choices), Value::String(choice)) => choices.contains(&choice.as_str()).then(|| choice.into()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{golden, javascript::json, rbms::ai::testing};

    #[test]
    fn describes_answers_like_the_original() {
        let schemas = golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-feature.json"));
        for (feature, shape) in testing::SHAPES {
            let (_, original) = schemas.iter().find(|(input, _)| input["feature"] == feature).unwrap();
            assert_eq!(original["schema"], json::to_string(&shape.schema()), "{feature}");
        }
    }

    #[test]
    fn reads_answers_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-output.json")) {
            let (_, shape) = testing::SHAPES
                .into_iter()
                .find(|(feature, _)| input["feature"] == *feature)
                .unwrap();
            let value = serde_json::from_str(input["text"].as_str().unwrap()).ok();
            let read = value.and_then(|value| shape.read(value));
            assert_eq!(output.as_str(), read.map(|value| json::to_string(&value)).as_deref(), "{input}");
        }
    }
}
