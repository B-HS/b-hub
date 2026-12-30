//! What every row of a source has a place for.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    DELETED_KEPT, Source,
    query::Function,
    value::{Value, Values, all_values_of},
};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    memo::{
        page::{Color, is_place},
        position,
        tree::Editor,
    },
    text::truncated,
    time::Timestamp,
};

pub(super) const MAX_NAME_CHARS: usize = 100;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_OPTION_DESCRIPTION_CHARS: usize = 255;
const MAX_PROPERTIES: usize = 200;
pub(super) const MAX_OPTIONS: usize = 500;
const MAX_PREFIX_BYTES: usize = 10;
const MAX_FORMULA_CHARS: usize = 10_000;
/// What the property is called at first that is the title of the rows.
const TITLE: &str = "이름";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum PropertyType {
    /// The title of the page. Every source has this once.
    Title,
    Text,
    Number,
    Select,
    MultiSelect,
    Status,
    Date,
    Person,
    Files,
    Checkbox,
    Url,
    Email,
    Phone,
    /// Rows of a source, which may be the same one.
    Relation,
    /// Something of the rows that a relation leads to.
    Rollup,
    Formula,
    /// The number of the row, which never changes and never comes back.
    UniqueId,
    CreatedTime,
    CreatedBy,
    EditedTime,
    EditedBy,
    /// Somewhere on a map.
    Place,
    /// Who has said that the row is right, and until when.
    Verification,
    /// Does something with the row when somebody presses it. See [`crate::memo::automation`].
    Button,
}

impl PropertyType {
    pub fn has_options(self) -> bool {
        matches!(self, Self::Select | Self::MultiSelect | Self::Status)
    }

    /// Whether users write what is in it. The page itself knows the rest.
    pub fn is_written(self) -> bool {
        !matches!(
            self,
            Self::Title
                | Self::Rollup
                | Self::Formula
                | Self::UniqueId
                | Self::CreatedTime
                | Self::CreatedBy
                | Self::EditedTime
                | Self::EditedBy
                | Self::Button
        )
    }

    /// Whether it is worked out from other properties whenever somebody asks.
    pub fn is_calculated(self) -> bool {
        matches!(self, Self::Rollup | Self::Formula)
    }

    /// Whether it means nothing without saying where it looks.
    fn needs_config(self) -> bool {
        matches!(self, Self::Relation | Self::Rollup | Self::Formula)
    }
}

/// Whether what an option stands for is still to be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum StatusGroup {
    Todo,
    InProgress,
    Complete,
}

/// How clients show a property, and what new rows have in it. Only the parts that go with its type count.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct PropertyConfig {
    #[garde(dive)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<NumberFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<DateFormat>,
    /// What stands before the numbers, as in `TASK-12`.
    #[garde(inner(length(bytes, min = 1, max = MAX_PREFIX_BYTES), alphanumeric))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Only lets clients choose one person. A relation leads to one row at most with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_single: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<RelationTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup: Option<Rollup>,
    #[garde(dive)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<FormulaText>,
    /// What a button does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<Uuid>,
}

impl PropertyChanges {
    pub(super) fn config(&self) -> Option<&PropertyConfig> {
        self.config.as_ref()
    }
}

/// Where a relation leads. It stays there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelationTarget {
    pub source_id: Uuid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rollup {
    /// A relation of the same source.
    pub relation_id: Uuid,
    /// A property of the rows there.
    pub property_id: Uuid,
    pub function: Summary,
}

/// What a rollup makes of what the rows have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Summary {
    ShowOriginal,
    ShowUnique,
    #[serde(untagged)]
    Calculate(Function),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormulaText {
    /// With the ids of the properties, however they were named when somebody wrote it.
    #[garde(length(chars, min = 1, max = MAX_FORMULA_CHARS))]
    pub expression: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct NumberFormat {
    #[serde(default)]
    unit: Unit,
    #[garde(inner(range(max = 10)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decimals: Option<u8>,
    #[serde(default)]
    shape: NumberShape,
    /// What a full bar or ring stands for.
    #[garde(inner(range(min = 0.0)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    full: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<Color>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Unit {
    #[default]
    Plain,
    WithCommas,
    Percent,
    Won,
    Dollar,
    Euro,
    Yen,
    Yuan,
    Pound,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum NumberShape {
    #[default]
    Number,
    Bar,
    Ring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DateFormat {
    #[serde(default)]
    day: DayFormat,
    #[serde(default)]
    time: TimeFormat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DayFormat {
    #[default]
    Full,
    Short,
    YearMonthDay,
    MonthDayYear,
    DayMonthYear,
    Relative,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TimeFormat {
    #[default]
    TwelveHours,
    TwentyFourHours,
    Hidden,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Property {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: PropertyType,
    pub config: PropertyConfig,
    pub description: Option<String>,
    pub position: String,
    /// The relation that this one shows from the other side. Only that one is stored.
    pub mirror_of: Option<String>,
    /// Deleted ones can be brought back for a while, with everything that the rows have in them.
    pub deleted_at: Option<Timestamp>,
    pub options: Vec<ChoiceOption>,
    /// Whether queries find it among what was worked out for them, and not in the table. See [`super::calculate`].
    #[serde(skip)]
    pub is_made: bool,
}

/// What the other side of a relation is called.
#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewMirror {
    #[serde(default = "Uuid::new_v4")]
    pub(super) id: Uuid,
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    pub(super) name: String,
}

/// Where a query finds what rows have in a property, and what that is.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub kind: PropertyType,
    pub is_made: bool,
}

/// Something to choose in a property.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceOption {
    pub id: String,
    pub name: String,
    pub color: Option<Color>,
    pub description: Option<String>,
    /// Only options of a status have this.
    pub group: Option<StatusGroup>,
    pub position: String,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewProperty {
    #[serde(default = "Uuid::new_v4")]
    pub(super) id: Uuid,
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    pub(super) name: String,
    #[serde(rename = "type")]
    pub(super) kind: PropertyType,
    #[garde(dive)]
    #[serde(default)]
    pub(super) config: PropertyConfig,
    #[garde(inner(length(chars, max = MAX_DESCRIPTION_CHARS)))]
    pub(super) description: Option<String>,
    #[garde(inner(custom(is_place)))]
    pub(super) position: Option<String>,
    /// Clients that leave them out for a status get one for each group.
    #[garde(length(max = MAX_OPTIONS), dive)]
    #[serde(default)]
    pub(super) options: Vec<NewOption>,
    /// Lets the source that a relation leads to show it as well.
    #[garde(dive)]
    #[serde(default)]
    pub(super) mirror: Option<NewMirror>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewOption {
    #[serde(default = "Uuid::new_v4")]
    pub(super) id: Uuid,
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    pub(super) name: String,
    pub(super) color: Option<Color>,
    #[garde(inner(length(chars, max = MAX_OPTION_DESCRIPTION_CHARS)))]
    pub(super) description: Option<String>,
    pub(super) group: Option<StatusGroup>,
    #[garde(inner(custom(is_place)))]
    pub(super) position: Option<String>,
}

/// Changes to a property that leave the values as they are.
#[derive(Clone, Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PropertyChanges {
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    /// Takes the place of everything that is there.
    #[garde(dive)]
    config: Option<PropertyConfig>,
    #[garde(inner(length(chars, max = MAX_DESCRIPTION_CHARS)))]
    #[serde(default)]
    description: Patch<String>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
    /// `null` takes the other side of a relation away.
    #[garde(dive)]
    #[serde(default)]
    mirror: Patch<NewMirror>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct OptionChanges {
    /// The name of another option puts the two together.
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    #[serde(default)]
    color: Patch<Color>,
    #[garde(inner(length(chars, max = MAX_OPTION_DESCRIPTION_CHARS)))]
    #[serde(default)]
    description: Patch<String>,
    group: Option<StatusGroup>,
    #[garde(inner(custom(is_place)))]
    position: Option<String>,
}

impl PropertyChanges {
    pub(super) fn named(name: String) -> Self {
        Self {
            name: Some(name),
            ..Self::default()
        }
    }
}

impl NewProperty {
    pub(super) fn title() -> Self {
        Self::plain(TITLE.to_owned(), PropertyType::Title)
    }

    pub(super) fn plain(name: String, kind: PropertyType) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            kind,
            config: PropertyConfig::default(),
            description: None,
            position: None,
            options: Vec::new(),
            mirror: None,
        }
    }
}

impl NewOption {
    pub(super) fn named(name: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            color: None,
            description: None,
            group: None,
            position: None,
        }
    }

    fn of_status() -> Vec<Self> {
        let options = [
            ("시작 전", Color::Gray, StatusGroup::Todo),
            ("진행 중", Color::Blue, StatusGroup::InProgress),
            ("완료", Color::Green, StatusGroup::Complete),
        ];
        let options = options.map(|(name, color, group)| Self {
            color: Some(color),
            group: Some(group),
            ..Self::named(name)
        });
        options.into()
    }
}

impl Property {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// Refuses a configuration that says something about another type, or whose default is none of the values that fit.
    fn check_config(&self) -> Result<()> {
        let config = &self.config;
        let has_dates = matches!(self.kind, PropertyType::Date | PropertyType::CreatedTime | PropertyType::EditedTime);
        let fits = (config.number.is_none() || self.kind == PropertyType::Number || self.kind.is_calculated())
            && (config.date.is_none() || has_dates || self.kind.is_calculated())
            && config.relation.is_some() == (self.kind == PropertyType::Relation)
            && config.rollup.is_some() == (self.kind == PropertyType::Rollup)
            && config.formula.is_some() == (self.kind == PropertyType::Formula)
            && (config.prefix.is_none() || self.kind == PropertyType::UniqueId)
            && (config.is_single.is_none() || matches!(self.kind, PropertyType::Person | PropertyType::Relation))
            // Files belong to one row.
            && config.default.as_ref().is_none_or(|value| value.fits(self) && value.files().is_empty());
        if fits { Ok(()) } else { Err(AppError::MemoPropertyConfig) }
    }

    /// What a new row has here.
    pub(super) fn default_value(&self) -> Option<Value> {
        let default = self.config.default.clone().filter(|value| value.fits(self));
        let of_status = || {
            let first = self.options.iter().find(|option| option.group == Some(StatusGroup::Todo))?;
            first.id.parse().ok().map(Value::Status)
        };
        default.or_else(|| if self.kind == PropertyType::Status { of_status() } else { None })
    }

    pub(super) fn option_named(&self, name: &str) -> Option<&ChoiceOption> {
        let name = name.to_lowercase();
        self.options.iter().find(|option| option.name.to_lowercase() == name)
    }
}

/// A name that nothing has yet, made from another one.
pub(super) fn free_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(name) {
        return name.to_owned();
    }
    let numbers = 1..;
    let names = numbers.map(|number| {
        let end = format!(" ({number})");
        let beginning = truncated(name, MAX_NAME_CHARS - end.len());
        beginning + &end
    });
    names.into_iter().find(|name| !is_taken(name)).unwrap_or_default()
}

impl Editor<'_> {
    pub(super) async fn add_title(&mut self, source_id: &str) -> Result<()> {
        self.insert_property(source_id, &NewProperty::title(), position::after(None)).await
    }

    pub(super) async fn insert_property(&mut self, source_id: &str, new: &NewProperty, position: String) -> Result<()> {
        sqlx::query!(
            "INSERT INTO memo_property (id, source_id, name, type, config, description, position) VALUES (?, ?, ?, ?, ?, ?, ?)",
            new.id.to_string(),
            source_id,
            new.name,
            new.kind,
            Json(&new.config),
            new.description,
            position
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    pub(super) async fn insert_options(&mut self, property: &Property, options: &[NewOption]) -> Result<()> {
        if property.options.len() + options.len() > MAX_OPTIONS {
            return Err(AppError::MemoLimitReached);
        }
        let mut names: Vec<_> = property.options.iter().map(|option| option.name.to_lowercase()).collect();
        let mut last = property.options.iter().map(|option| option.position.clone()).max();
        for option in options {
            let name = option.name.to_lowercase();
            if names.contains(&name) {
                return Err(AppError::MemoNameTaken);
            }
            names.push(name);
            let position = option.position.clone().unwrap_or_else(|| position::after(last.as_deref()));
            let group = (property.kind == PropertyType::Status).then(|| option.group.unwrap_or(StatusGroup::Todo));
            sqlx::query!(
                "INSERT INTO memo_option (id, property_id, name, color, description, status_group, position) VALUES (?, ?, ?, ?, ?, ?, ?)",
                option.id.to_string(),
                property.id,
                option.name,
                option.color,
                option.description,
                group,
                position
            )
            .execute(&mut *self.connection)
            .await?;
            last = last.max(Some(position));
        }
        Ok(())
    }

    pub(super) async fn add_property(&mut self, source: &Source, new: &NewProperty) -> Result<()> {
        if let Some(known) = source.properties.iter().find(|property| property.id == new.id.to_string()) {
            // The same request again.
            return if known.kind == new.kind {
                Ok(())
            } else {
                Err(AppError::MemoIdTaken)
            };
        }
        if new.kind == PropertyType::Title {
            return Err(AppError::MemoTitleProperty);
        }
        if (!new.kind.has_options() && !new.options.is_empty()) || (new.kind != PropertyType::Relation && new.mirror.is_some()) {
            return Err(AppError::MemoPropertyConfig);
        }
        source.check_room()?;
        source.check_name(&new.name, None)?;
        self.forget_old_properties(&source.id).await?;
        let position = new.position.clone().unwrap_or_else(|| source.end_of_properties());
        self.insert_property(&source.id, new, position).await?;
        let mut property = self.property(&source.id, &new.id.to_string()).await?;
        let of_status = NewOption::of_status();
        let is_plain_status = new.kind == PropertyType::Status && new.options.is_empty();
        let options = if is_plain_status { &of_status } else { &new.options };
        self.insert_options(&property, options).await?;
        property.options = self.property(&source.id, &property.id).await?.options;
        property.check_config()?;
        if new.kind.needs_config() {
            self.check_references(&source.id, &property).await?;
        }
        if let Some(mirror) = &new.mirror {
            self.add_mirror(&source.id, &property, mirror).await?;
        }
        Ok(())
    }

    pub(super) async fn change_property(&mut self, source: &Source, id: Uuid, changes: PropertyChanges) -> Result<()> {
        let mut property = source.property(id)?.clone();
        if let Some(name) = changes.name {
            source.check_name(&name, Some(&property.id))?;
            property.name = name;
        }
        let mut has_other_config = false;
        if let Some(config) = changes.config {
            if property.config.relation != config.relation {
                return Err(AppError::MemoPropertyConfig);
            }
            has_other_config = true;
            property.config = config;
            property.check_config()?;
        }
        sqlx::query!(
            "UPDATE memo_property SET name = ?, config = ?, description = ?, position = ? WHERE id = ?",
            property.name,
            Json(&property.config),
            changes.description.or_keep(property.description.clone()),
            changes.position.as_ref().unwrap_or(&property.position),
            property.id
        )
        .execute(&mut *self.connection)
        .await?;
        if has_other_config && property.kind.needs_config() {
            self.check_references(&source.id, &property).await?;
        }
        match changes.mirror {
            Patch::Keep => Ok(()),
            _ if property.kind != PropertyType::Relation || property.mirror_of.is_some() => Err(AppError::MemoPropertyConfig),
            Patch::Clear => self.delete_mirror(&property.id, Timestamp::now()).await,
            Patch::Set(mirror) => self.add_mirror(&source.id, &property, &mirror).await,
        }
    }

    /// Hides a property with everything that the rows have in it.
    pub(super) async fn delete_property(&mut self, source: &Source, id: Uuid) -> Result<()> {
        let property = source.property(id)?;
        if property.kind == PropertyType::Title {
            return Err(AppError::MemoTitleProperty);
        }
        self.forget_old_properties(&source.id).await?;
        let now = Timestamp::now();
        sqlx::query!("UPDATE memo_property SET deleted_at = ? WHERE id = ?", now, property.id)
            .execute(&mut *self.connection)
            .await?;
        self.delete_mirror(&property.id, now).await
    }

    /// Deletes for good what was deleted too long ago to be brought back.
    pub(super) async fn forget_old_properties(&mut self, source_id: &str) -> Result<()> {
        sqlx::query!(
            "DELETE FROM memo_property WHERE source_id = ? AND deleted_at < ?",
            source_id,
            Timestamp::now() - DELETED_KEPT
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    pub(super) async fn restore_property(&mut self, source: &Source, id: Uuid) -> Result<()> {
        let id = id.to_string();
        let property = source.properties.iter().find(|property| property.id == id);
        let property = property.ok_or(AppError::MemoPropertyNotFound)?;
        if !property.is_deleted() {
            return Ok(());
        }
        source.check_room()?;
        let name = free_name(&property.name, |name| source.has_name(name));
        sqlx::query!("UPDATE memo_property SET deleted_at = NULL, name = ? WHERE id = ?", name, id)
            .execute(&mut *self.connection)
            .await?;
        self.restore_other_side(property).await?;
        self.record_rows_with(&id).await
    }

    /// Copies a property with everything that the rows have in it.
    pub(super) async fn duplicate_property(&mut self, source: &Source, id: Uuid, copy_id: Uuid) -> Result<()> {
        if source.properties.iter().any(|property| property.id == copy_id.to_string()) {
            return Ok(());
        }
        let property = source.property(id)?;
        if property.kind == PropertyType::Title {
            return Err(AppError::MemoTitleProperty);
        }
        source.check_room()?;
        let name = free_name(&property.name, |name| source.has_name(name));
        self.copy_property(&source.id, property, copy_id, name, source.end_of_properties(), Uuid::new_v4)
            .await?;
        if let Some(mirror_of) = &property.mirror_of {
            self.copy_mirrored(mirror_of, copy_id).await?;
            return self.record_rows_with(&copy_id.to_string()).await;
        }
        sqlx::query!(
            "INSERT INTO memo_value (page_id, property_id, position, text, number, date_from, date_to, has_time, time_zone, option_id,
                                     target_page_id, target_user_id, file_id, content)
             SELECT value.page_id, ?, value.position, value.text, value.number, value.date_from, value.date_to, value.has_time,
                    value.time_zone, copy.id, value.target_page_id, value.target_user_id, value.file_id, NULL
             FROM memo_value AS value
             LEFT JOIN memo_option AS original ON original.id = value.option_id
             LEFT JOIN memo_option AS copy ON copy.property_id = ? AND copy.name = original.name
             WHERE value.property_id = ?",
            copy_id.to_string(),
            copy_id.to_string(),
            property.id
        )
        .execute(&mut *self.connection)
        .await?;
        self.record_rows_with(&copy_id.to_string()).await
    }

    /// Copies a property without the values. The name of the copy of every option comes from outside.
    pub(super) async fn copy_property(
        &mut self,
        source_id: &str,
        property: &Property,
        copy_id: Uuid,
        name: String,
        position: String,
        mut option_id: impl FnMut() -> Uuid,
    ) -> Result<()> {
        let options: Vec<_> = property
            .options
            .iter()
            .map(|option| NewOption {
                id: option_id(),
                name: option.name.clone(),
                color: option.color,
                description: option.description.clone(),
                group: option.group,
                position: Some(option.position.clone()),
            })
            .collect();
        let copy_of = |id: Uuid| {
            let place = property.options.iter().position(|option| option.id == id.to_string())?;
            options.get(place).map(|option| option.id)
        };
        let mut config = property.config.clone();
        config.default = config.default.and_then(|value| value.with_options(copy_of));
        let new = NewProperty {
            id: copy_id,
            name,
            kind: property.kind,
            config,
            description: property.description.clone(),
            position: None,
            options: Vec::new(),
            mirror: None,
        };
        self.insert_property(source_id, &new, position).await?;
        let copy = Property {
            id: copy_id.to_string(),
            options: Vec::new(),
            ..property.clone()
        };
        self.insert_options(&copy, &options).await
    }

    pub(super) async fn add_option(&mut self, source: &Source, property_id: Uuid, new: NewOption) -> Result<()> {
        let property = source.property(property_id)?;
        if property.options.iter().any(|option| option.id == new.id.to_string()) {
            return Ok(());
        }
        if !property.kind.has_options() {
            return Err(AppError::MemoPropertyConfig);
        }
        self.insert_options(property, &[new]).await
    }

    pub(super) async fn change_option(&mut self, source: &Source, id: Uuid, changes: OptionChanges) -> Result<()> {
        let (property, option) = source.option(id)?;
        let name = changes.name.unwrap_or_else(|| option.name.clone());
        if let Some(other) = property.option_named(&name).filter(|other| other.id != option.id) {
            return self.merge_options(&option.id, &other.id).await;
        }
        let group = (property.kind == PropertyType::Status).then(|| changes.group.or(option.group).unwrap_or(StatusGroup::Todo));
        sqlx::query!(
            "UPDATE memo_option SET name = ?, color = ?, description = ?, status_group = ?, position = ? WHERE id = ?",
            name,
            changes.color.or_keep(option.color),
            changes.description.or_keep(option.description.clone()),
            group,
            changes.position.as_ref().unwrap_or(&option.position),
            option.id
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    /// Lets every row with an option have another one instead.
    async fn merge_options(&mut self, id: &str, other_id: &str) -> Result<()> {
        self.record_rows_that_chose(id).await?;
        // Rows with both keep the other one.
        sqlx::query!(
            "DELETE value FROM memo_value AS value
             JOIN memo_value AS other ON other.page_id = value.page_id AND other.property_id = value.property_id AND other.option_id = ?
             WHERE value.option_id = ?",
            other_id,
            id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!("UPDATE memo_value SET option_id = ? WHERE option_id = ?", other_id, id)
            .execute(&mut *self.connection)
            .await?;
        sqlx::query!("DELETE FROM memo_option WHERE id = ?", id)
            .execute(&mut *self.connection)
            .await?;
        Ok(())
    }

    /// Deletes an option. Rows that chose it have nothing there anymore.
    pub(super) async fn delete_option(&mut self, source: &Source, id: Uuid) -> Result<()> {
        let (_, option) = source.option(id)?;
        self.record_rows_that_chose(&option.id).await?;
        sqlx::query!("DELETE FROM memo_option WHERE id = ?", option.id)
            .execute(&mut *self.connection)
            .await?;
        Ok(())
    }

    async fn record_rows_that_chose(&mut self, option_id: &str) -> Result<()> {
        let ids = sqlx::query_scalar!("SELECT DISTINCT page_id FROM memo_value WHERE option_id = ?", option_id)
            .fetch_all(&mut *self.connection)
            .await?;
        Ok(self.record_all(&ids).await?)
    }

    pub(super) async fn record_rows_with(&mut self, property_id: &str) -> Result<()> {
        let ids = sqlx::query_scalar!("SELECT DISTINCT page_id FROM memo_value WHERE property_id = ?", property_id)
            .fetch_all(&mut *self.connection)
            .await?;
        Ok(self.record_all(&ids).await?)
    }

    pub(super) async fn property(&mut self, source_id: &str, id: &str) -> Result<Property> {
        let mut properties = properties_of(self.connection, &[source_id]).await?;
        let found = properties.iter().position(|(_, property)| property.id == id);
        found
            .map(|place| properties.swap_remove(place).1)
            .ok_or(AppError::MemoPropertyNotFound)
    }

    /// Reads what one row has now.
    pub(in crate::memo) async fn values(&mut self, page_id: &str) -> Result<Values> {
        Ok(all_values_of(self.connection, &[page_id])
            .await?
            .remove(page_id)
            .unwrap_or_default())
    }
}

/// Reads the properties of sources in their order, each with the name of its source.
pub(super) async fn properties_of(connection: &mut MySqlConnection, source_ids: &[&str]) -> sqlx::Result<Vec<(String, Property)>> {
    let ids = Json(source_ids);
    let rows = sqlx::query!(
        r#"SELECT id, source_id, name, type AS "kind: PropertyType", config AS "config: Json<PropertyConfig>", description, position, mirror_of,
                  deleted_at
           FROM memo_property WHERE source_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY position, id"#,
        ids
    );
    let rows = rows.fetch_all(&mut *connection).await?;
    let options = sqlx::query!(
        r#"SELECT chosen.id, chosen.property_id, chosen.name, chosen.color AS "color: Color", chosen.description,
                  chosen.status_group AS "status_group: StatusGroup", chosen.position
           FROM memo_option AS chosen JOIN memo_property AS property ON property.id = chosen.property_id
           WHERE property.source_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)
           ORDER BY chosen.position, chosen.id"#,
        ids
    );
    let mut options = options.fetch_all(connection).await?;
    let properties = rows.into_iter().map(|row| {
        let own = options.extract_if(.., |option| option.property_id == row.id);
        let own = own.map(|option| ChoiceOption {
            id: option.id,
            name: option.name,
            color: option.color,
            description: option.description,
            group: option.status_group,
            position: option.position,
        });
        let property = Property {
            options: own.collect(),
            id: row.id,
            name: row.name,
            kind: row.kind,
            config: row.config.map_or_default(|Json(config)| config),
            description: row.description,
            position: row.position,
            mirror_of: row.mirror_of,
            deleted_at: row.deleted_at,
            is_made: false,
        };
        (row.source_id, property)
    });
    Ok(properties.collect())
}

impl Source {
    /// One that is not deleted.
    pub(in crate::memo) fn property(&self, id: Uuid) -> Result<&Property> {
        let id = id.to_string();
        let found = self.living().find(|property| property.id == id);
        found.ok_or(AppError::MemoPropertyNotFound)
    }

    pub(super) fn kind_of(&self, id: Uuid) -> Option<PropertyType> {
        self.property(id).ok().map(|property| property.kind)
    }

    /// What conditions have to know of a property.
    pub(in crate::memo) fn held(&self, id: Uuid) -> Option<Held> {
        let property = self.property(id).ok()?;
        Some(Held {
            kind: property.kind,
            is_made: property.is_made,
        })
    }

    fn option(&self, id: Uuid) -> Result<(&Property, &ChoiceOption)> {
        let id = id.to_string();
        let found = self
            .living()
            .find_map(|property| Some((property, property.options.iter().find(|option| option.id == id)?)));
        found.ok_or(AppError::MemoOptionNotFound)
    }

    pub(super) fn living(&self) -> impl Iterator<Item = &Property> {
        self.properties.iter().filter(|property| !property.is_deleted())
    }

    pub(super) fn has_name(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.living().any(|property| property.name.to_lowercase() == name)
    }

    pub(super) fn check_name(&self, name: &str, own_id: Option<&str>) -> Result<()> {
        let name = name.to_lowercase();
        let is_taken = |property: &Property| property.name.to_lowercase() == name && Some(&*property.id) != own_id;
        if self.living().any(is_taken) {
            Err(AppError::MemoNameTaken)
        } else {
            Ok(())
        }
    }

    pub(super) fn check_room(&self) -> Result<()> {
        if self.living().count() >= MAX_PROPERTIES {
            Err(AppError::MemoLimitReached)
        } else {
            Ok(())
        }
    }

    pub(super) fn end_of_properties(&self) -> String {
        position::after(self.properties.iter().map(|property| &*property.position).max())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_name_that_is_free() {
        let taken = ["상태", "상태 (1)"];
        assert_eq!(free_name("상태", |name| taken.contains(&name)), "상태 (2)");
        assert_eq!(free_name("날짜", |name| taken.contains(&name)), "날짜");
        let long = "가".repeat(MAX_NAME_CHARS);
        let free = free_name(&long, |name| name == long);
        assert_eq!(free.chars().count(), MAX_NAME_CHARS);
        assert!(free.ends_with(" (1)"));
    }
}
