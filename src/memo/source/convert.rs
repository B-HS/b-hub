//! Reads what rows have in a property as another type.

use std::collections::HashMap;

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Source,
    property::{MAX_NAME_CHARS, MAX_OPTIONS, NewOption, Property, PropertyConfig, PropertyType, StatusGroup},
    value::{self, DateValue, Moment, Value, values_of},
};
use crate::{
    error::{AppError, Result},
    memo::{Memo, access::Role, schedule, tree::Editor},
};

/// What stands between several names in one text.
const SEPARATOR: &str = ", ";

#[derive(Clone, Copy, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewType {
    #[serde(rename = "type")]
    pub(super) kind: PropertyType,
}

/// What would become of the values with another type.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    /// How many rows have something in the property.
    value_count: usize,
    /// How many of them would lose it, because the other type cannot say it.
    lost_count: usize,
}

/// The values of a property as another type, and the options that they need.
pub(super) struct Converted {
    pub(super) values: Vec<(String, Value)>,
    pub(super) new_options: Vec<NewOption>,
    pub(super) lost_count: usize,
}

/// Names options, and makes those up that are missing.
struct Options<'a> {
    known: &'a Property,
    /// By the name in small letters.
    new: HashMap<String, NewOption>,
    order: Vec<String>,
}

impl Options<'_> {
    fn find(&mut self, name: &str) -> Option<Uuid> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
            return None;
        }
        if let Some(option) = self.known.option_named(name) {
            return option.id.parse().ok();
        }
        let key = name.to_lowercase();
        if let Some(option) = self.new.get(&key) {
            return Some(option.id);
        }
        if self.known.options.len() + self.new.len() >= MAX_OPTIONS {
            return None;
        }
        let option = NewOption::named(name);
        let id = option.id;
        self.new.insert(key.clone(), option);
        self.order.push(key);
        Some(id)
    }
}

/// Writes a number as briefly as it can be read again.
fn write_number(number: f64) -> String {
    number.to_string()
}

fn write_date(date: &DateValue) -> String {
    let from = String::from(date.from);
    date.to.map_or_else(|| from.clone(), |to| format!("{from}/{}", String::from(to)))
}

fn read_date(text: &str) -> Option<DateValue> {
    let (from, to) = text.split_once('/').map_or((text, None), |(from, to)| (from, Some(to)));
    Some(DateValue {
        from: Moment::try_from(from.trim().to_owned()).ok()?,
        to: to.map(|to| Moment::try_from(to.trim().to_owned())).transpose().ok()?,
        time_zone: None,
        reminder: None,
    })
}

/// Reads a number as people write it, with commas, a currency or a percent sign.
pub(super) fn read_number(text: &str) -> Option<f64> {
    let digits: String = text
        .chars()
        .filter(|sign| !matches!(sign, ',' | ' ' | '₩' | '$' | '€' | '¥' | '£'))
        .collect();
    let digits = digits.strip_suffix('%').or_else(|| digits.strip_suffix('원')).unwrap_or(&digits);
    digits.parse().ok().filter(|number: &f64| number.is_finite())
}

impl Value {
    /// What somebody would write for it.
    fn write(&self, property: &Property) -> Option<String> {
        let name = |id: &Uuid| {
            let option = property.options.iter().find(|option| option.id == id.to_string())?;
            Some(option.name.clone())
        };
        match self {
            Self::Text(text) | Self::Url(text) | Self::Email(text) | Self::Phone(text) => Some(text.clone()),
            Self::Number(number) => Some(write_number(*number)),
            Self::Checkbox(is_checked) => Some(is_checked.to_string()),
            Self::Select(id) | Self::Status(id) => name(id),
            Self::MultiSelect(ids) => Some(ids.iter().filter_map(name).collect::<Vec<_>>().join(SEPARATOR)),
            Self::Date(date) => Some(write_date(date)),
            Self::Place(place) => Some(place.name.clone()),
            Self::Verification(_) | Self::Person(_) | Self::Files(_) | Self::Relation(_) | Self::Rollup(_) | Self::Formula(_) => None,
        }
    }

    fn converted(&self, property: &Property, kind: PropertyType, options: &mut Options<'_>) -> Option<Self> {
        if let (Self::MultiSelect(ids), PropertyType::Select | PropertyType::Status) = (self, kind) {
            // One can stay, and the user is told that the others do not.
            let first = *ids.first().filter(|_| ids.len() == 1)?;
            return Some(if kind == PropertyType::Select {
                Self::Select(first)
            } else {
                Self::Status(first)
            });
        }
        let text = self.write(property)?;
        let value = match kind {
            PropertyType::Text => Self::Text(text),
            PropertyType::Url => Self::Url(text),
            PropertyType::Email => Self::Email(text),
            PropertyType::Phone => Self::Phone(text),
            PropertyType::Number => match self {
                Self::Checkbox(is_checked) => Self::Number(f64::from(u8::from(*is_checked))),
                _ => Self::Number(read_number(&text)?),
            },
            PropertyType::Checkbox => match self {
                Self::Number(number) => Self::Checkbox(*number != 0.0),
                _ => Self::Checkbox(matches!(&*text.trim().to_lowercase(), "true" | "yes" | "y" | "1" | "예" | "완료")),
            },
            PropertyType::Date => Self::Date(read_date(&text)?),
            PropertyType::Select => Self::Select(options.find(&text)?),
            PropertyType::Status => Self::Status(options.find(&text)?),
            PropertyType::MultiSelect => match self {
                // Commas in the name of one option do not make several of it.
                Self::Select(id) | Self::Status(id) => Self::MultiSelect(vec![*id]),
                _ => {
                    let mut ids = Vec::new();
                    for name in text.split(',').filter(|name| !name.trim().is_empty()) {
                        let id = options.find(name)?;
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    Self::MultiSelect(ids)
                }
            },
            _ => return None,
        };
        Some(value)
    }
}

/// Converts the values of the rows, without changing anything.
pub(super) fn convert(property: &Property, kind: PropertyType, values: Vec<(String, Value)>) -> Converted {
    let mut options = Options {
        known: property,
        new: HashMap::new(),
        order: Vec::new(),
    };
    let mut lost_count = 0;
    let mut converted = Vec::with_capacity(values.len());
    let target = Property { kind, ..property.clone() };
    for (page_id, value) in values {
        match value.converted(property, kind, &mut options) {
            // Options that are new are missing in the property, and they fit anyway.
            Some(value) if kind.has_options() || value.fits(&target) => converted.push((page_id, value)),
            _ => lost_count += 1,
        }
    }
    let Options { mut new, order, .. } = options;
    Converted {
        values: converted,
        new_options: order.iter().filter_map(|name| new.remove(name)).collect(),
        lost_count,
    }
}

impl Editor<'_> {
    /// What the rows have in a property, also those in the trash.
    async fn values_in(&mut self, property: &Property) -> Result<Vec<(String, Value)>> {
        let ids = sqlx::query_scalar!("SELECT DISTINCT page_id FROM memo_value WHERE property_id = ?", property.id)
            .fetch_all(&mut *self.connection)
            .await?;
        let ids: Vec<_> = ids.iter().map(String::as_str).collect();
        let id: Uuid = property.id.parse().unwrap_or_default();
        let mut pages = values_of(self.connection, &ids).await?;
        let values = pages
            .iter_mut()
            .filter_map(|(page_id, values)| Some((page_id.clone(), values.remove(&id)?)));
        let mut values: Vec<_> = values.collect();
        // Options are made in the same order every time.
        values.sort_by(|(one, _), (other, _)| one.cmp(other));
        Ok(values)
    }

    fn check_types(property: &Property, kind: PropertyType) -> Result<()> {
        if property.kind == PropertyType::Title || kind == PropertyType::Title {
            return Err(AppError::MemoTitleProperty);
        }
        // A new type says nothing about where it looks, and the other side of a relation would be left alone.
        if property.kind == PropertyType::Relation || kind == PropertyType::Relation || kind.is_calculated() {
            return Err(AppError::MemoPropertyConfig);
        }
        Ok(())
    }

    pub(super) async fn convert_property(&mut self, source: &Source, id: Uuid, kind: PropertyType) -> Result<()> {
        let property = source.property(id)?;
        Self::check_types(property, kind)?;
        if property.kind == kind {
            return Ok(());
        }
        let converted = convert(property, kind, self.values_in(property).await?);
        self.record_rows_with(&property.id).await?;
        schedule::forget_property(self.connection, self.space, &property.id).await?;
        sqlx::query!("DELETE FROM memo_value WHERE property_id = ?", property.id)
            .execute(&mut *self.connection)
            .await?;
        // What says how the old type looks means nothing for the new one.
        sqlx::query!(
            "UPDATE memo_property SET type = ?, config = ? WHERE id = ?",
            kind,
            Json(PropertyConfig::default()),
            property.id
        )
        .execute(&mut *self.connection)
        .await?;
        let group = (kind == PropertyType::Status).then_some(StatusGroup::Todo);
        if kind.has_options() {
            // Other types have no groups.
            sqlx::query!("UPDATE memo_option SET status_group = ? WHERE property_id = ?", group, property.id)
                .execute(&mut *self.connection)
                .await?;
        }
        let target = Property { kind, ..property.clone() };
        self.insert_options(&target, &converted.new_options).await?;
        let values = converted
            .values
            .into_iter()
            .map(|(page_id, value)| (page_id, property.id.clone(), value));
        value::insert(self.connection, values.collect()).await?;
        Ok(())
    }
}

impl Memo {
    /// Tells what would become of the values of a property with another type.
    pub async fn try_conversion(&self, user_id: &str, id: Uuid, new: NewType) -> Result<Conversion> {
        let mut space = self.home(user_id, id, Role::Editor).await?;
        // Nothing is stored, and the transaction only lets everything fit together.
        let mut transaction = self.database.begin().await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        let source = editor.unlocked_source_of_property(id).await?;
        let property = source.property(id)?;
        Editor::check_types(property, new.kind)?;
        if property.kind == new.kind {
            return Ok(Conversion::default());
        }
        let values = editor.values_in(property).await?;
        Ok(Conversion {
            value_count: values.len(),
            lost_count: convert(property, new.kind, values).lost_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memo::source::property::ChoiceOption;

    fn property(kind: PropertyType, names: &[&str]) -> Property {
        let options = names.iter().map(|name| ChoiceOption {
            id: Uuid::new_v4().to_string(),
            name: (*name).to_owned(),
            color: None,
            description: None,
            group: None,
            position: "a0".to_owned(),
        });
        Property {
            id: Uuid::new_v4().to_string(),
            name: "속성".to_owned(),
            kind,
            config: PropertyConfig::default(),
            description: None,
            position: "a0".to_owned(),
            mirror_of: None,
            deleted_at: None,
            options: options.collect(),
            is_made: false,
        }
    }

    fn of_texts(kind: PropertyType, texts: &[&str]) -> Converted {
        let values = texts.iter().map(|text| ((*text).to_owned(), Value::Text((*text).to_owned())));
        convert(&property(PropertyType::Text, &[]), kind, values.collect())
    }

    #[test]
    fn reads_texts_as_numbers_and_dates() {
        let numbers = of_texts(PropertyType::Number, &["1,200원", "35%", "-0.5", "₩3,000", "열둘"]);
        let read: Vec<_> = numbers.values.into_iter().map(|(_, value)| value).collect();
        assert_eq!(read, [1200.0, 35.0, -0.5, 3000.0].map(Value::Number));
        assert_eq!(numbers.lost_count, 1);

        let dates = of_texts(PropertyType::Date, &["2027-02-03", "2027-02-03/2027-02-05", "내일"]);
        assert_eq!((dates.values.len(), dates.lost_count), (2, 1));
    }

    #[test]
    fn makes_options_of_texts() {
        let tags = of_texts(PropertyType::MultiSelect, &["일, 집", "집", "Work,work"]);
        let names: Vec<_> = tags.new_options.iter().map(|option| &*option.name).collect();
        assert_eq!(names, ["일", "집", "Work"]);
        assert_eq!(tags.values[1].1, Value::MultiSelect(vec![tags.new_options[1].id]));
        assert_eq!(tags.values[2].1, Value::MultiSelect(vec![tags.new_options[2].id]));
    }

    #[test]
    fn keeps_options_among_choices() {
        let known = property(PropertyType::MultiSelect, &["a, b", "c"]);
        let ids: Vec<Uuid> = known.options.iter().map(|option| option.id.parse().unwrap()).collect();
        let values = vec![
            ("one".to_owned(), Value::MultiSelect(vec![ids[0]])),
            ("both".to_owned(), Value::MultiSelect(ids.clone())),
        ];
        let converted = convert(&known, PropertyType::Select, values);
        assert_eq!(converted.values, [("one".to_owned(), Value::Select(ids[0]))]);
        assert_eq!(converted.lost_count, 1);

        let known = property(PropertyType::Select, &["a, b"]);
        let id: Uuid = known.options[0].id.parse().unwrap();
        let converted = convert(&known, PropertyType::MultiSelect, vec![("one".to_owned(), Value::Select(id))]);
        assert_eq!(converted.values, [("one".to_owned(), Value::MultiSelect(vec![id]))]);
        assert!(converted.new_options.is_empty());
    }
}
