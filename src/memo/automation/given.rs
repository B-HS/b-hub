use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::Occasion;
use crate::{
    error::{AppError, Result},
    memo::{
        Memo,
        filter::Calendar,
        source::{DateValue, Made, Moment, Property, PropertyType, Source, Value, ValueChanges},
    },
    time::Timestamp,
};

/// What a property gets, which may only be known when it happens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Given {
    Taken(Take),
    /// A formula that reads the row.
    Worked(Formula),
    /// Always the same, and `null` takes away what is there.
    Fixed(Option<Value>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    take: Taken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Taken {
    Today,
    Now,
    /// Whoever has pressed the button or changed the row.
    Actor,
    /// The row itself, for a relation.
    Row,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Formula {
    formula: String,
}

impl Given {
    pub fn is_worked_out(&self) -> bool {
        matches!(self, Self::Worked(_))
    }
}

/// Reads what something was worked out to as the type of a property wants it. What does not fit is nothing.
fn read(made: Made, property: &Property) -> Option<Value> {
    let option = |name: &str| {
        let option = property
            .options
            .iter()
            .find(|option| option.name.to_lowercase() == name.to_lowercase())?;
        option.id.parse().ok()
    };
    Some(match (property.kind, made) {
        (PropertyType::Number, Made::Number(number)) => Value::Number(number),
        (PropertyType::Number, Made::Text(text)) => Value::Number(text.trim().parse().ok()?),
        (PropertyType::Checkbox, Made::Checkbox(is_checked)) => Value::Checkbox(is_checked),
        (PropertyType::Date, Made::Date(date)) => Value::Date(date),
        (PropertyType::Select, Made::Text(name)) => Value::Select(option(&name)?),
        (PropertyType::Status, Made::Text(name)) => Value::Status(option(&name)?),
        (PropertyType::MultiSelect, Made::Text(name)) => Value::MultiSelect(vec![option(&name)?]),
        (PropertyType::MultiSelect, Made::List(items)) => {
            let names = items.iter().map(Made::write);
            Value::MultiSelect(names.filter_map(|name| option(&name)).collect())
        }
        (PropertyType::Person, Made::Person(id)) => Value::Person(vec![id]),
        (PropertyType::Person, Made::List(items)) => {
            let people = items.into_iter().filter_map(|item| match item {
                Made::Person(id) => Some(id),
                _ => None,
            });
            Value::Person(people.collect())
        }
        (PropertyType::Relation, Made::Page(id)) => Value::Relation(vec![id.parse().ok()?]),
        (PropertyType::Text, made) => Value::Text(made.write()),
        (PropertyType::Url, Made::Text(text)) => Value::Url(text),
        (PropertyType::Email, Made::Text(text)) => Value::Email(text),
        (PropertyType::Phone, Made::Text(text)) => Value::Phone(text),
        _ => return None,
    })
}

fn take(taken: Taken, kind: PropertyType, occasion: &Occasion, calendar: Calendar) -> Option<Value> {
    let date = |from: Moment| DateValue {
        from,
        to: None,
        time_zone: matches!(from, Moment::Time(_)).then(|| calendar.zone.name().to_owned()),
        reminder: None,
    };
    let value = match taken {
        Taken::Today => Value::Date(date(Moment::Day(calendar.today()))),
        Taken::Now => Value::Date(date(Moment::Time(Timestamp::now()))),
        Taken::Actor => Value::Person(vec![occasion.actor.clone()?]),
        Taken::Row => Value::Relation(vec![occasion.row?]),
    };
    (value.kind() == kind).then_some(value)
}

impl Memo {
    /// Finds out what properties get. Those that are gone since get nothing.
    pub(super) async fn work_out(
        &self,
        runner: &str,
        given: &BTreeMap<Uuid, Given>,
        target: &Source,
        occasion: &Occasion,
    ) -> Result<ValueChanges> {
        let calendar = self.calendar(runner, None).await?;
        let mut values = ValueChanges::new();
        for (id, given) in given {
            let Ok(property) = target.property(*id) else { continue };
            let value = match given {
                Given::Fixed(value) => value.clone(),
                Given::Taken(Take { take: taken }) => take(*taken, property.kind, occasion, calendar),
                Given::Worked(Formula { formula }) => {
                    let (Some(row), Some(source_id)) = (occasion.row, occasion.source_id) else {
                        return Err(AppError::MemoNoRow);
                    };
                    let made = self.evaluate(runner, source_id, formula, row).await?;
                    made.and_then(|made| read(made, property))
                }
            };
            values.insert(*id, value);
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tells_what_is_given_by_its_shape() {
        let read = |given: serde_json::Value| serde_json::from_value::<Given>(given);
        assert_eq!(read(json!({ "take": "today" })).unwrap(), Given::Taken(Take { take: Taken::Today }));
        assert!(read(json!({ "formula": "1 + 1" })).unwrap().is_worked_out());
        assert_eq!(read(json!(null)).unwrap(), Given::Fixed(None));
        assert_eq!(read(json!({ "number": 3.0 })).unwrap(), Given::Fixed(Some(Value::Number(3.0))));
        assert!(read(json!({ "take": "tomorrow" })).is_err());
        assert!(read(json!({ "nothing": 1 })).is_err());
    }
}
