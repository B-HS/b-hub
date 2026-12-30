//! What a source is for: how its rows look as pages, which row a new one begins with, and which properties make tasks of them.

use std::collections::BTreeMap;

use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Source,
    property::{Property, PropertyType},
    value::{DateValue, Moment, Value},
};
use crate::{
    error::{AppError, Result},
    memo::{filter::Calendar, formula::Clock},
};

const MAX_LAYOUT: usize = 200;
const MAX_TEMPLATES: usize = 100;
const MAX_PINNED: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct SourceSettings {
    /// How clients show the rows as pages. Properties that are missing here are always shown.
    #[garde(length(max = MAX_LAYOUT))]
    layout: BTreeMap<Uuid, Visibility>,
    /// The template that clients take when nobody has chosen one.
    #[serde(skip_serializing_if = "Option::is_none")]
    default_template_id: Option<Uuid>,
    /// What templates leave open until somebody makes a row of them, by template and property.
    #[garde(length(max = MAX_TEMPLATES))]
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    templates: BTreeMap<Uuid, BTreeMap<Uuid, Filling>>,
    /// The relation that leads from a row to the one that it is a part of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parent_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dependencies: Option<Dependencies>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) tasks: Option<Tasks>,
    /// Where clients put the properties when they show a row as a page.
    #[garde(dive)]
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<PageLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sprints: Option<Sprints>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Visibility {
    Shown,
    HiddenWhenEmpty,
    Hidden,
}

/// What a property has as soon as a row is made of a template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Filling {
    Today,
    Now,
    /// Whoever makes the row.
    Me,
}

/// Rows that wait for others, and what happens to their dates when those move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependencies {
    /// The relation that leads to the rows that have to be done first.
    pub(super) relation_id: Uuid,
    pub(super) date_id: Uuid,
    #[serde(default)]
    pub(super) shift: Shift,
    /// Whether nothing begins on a Saturday or a Sunday after it was moved.
    #[serde(default)]
    pub(super) skips_weekends: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shift {
    #[default]
    Never,
    /// Everything that waits moves as far as the row itself.
    KeepGaps,
    /// Only what would begin too early moves.
    WhenOverlapping,
}

/// The properties that make a row a task. Those rows are among the tasks of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tasks {
    /// A status or a checkbox.
    status_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    person_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
pub struct PageLayout {
    /// Those that stand out below the title, in this order. Clients pass over what is gone, as in the layout.
    #[garde(length(max = MAX_PINNED))]
    #[serde(default)]
    pinned: Vec<Uuid>,
    #[garde(skip)]
    #[serde(default)]
    place: Place,
}

/// Where the other properties are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Place {
    /// Above the text.
    #[default]
    Top,
    /// Next to it.
    Side,
}

/// Which sprint a task is in. Sprints are the rows of another source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sprints {
    /// The relation that leads from a task to its sprint.
    pub(super) relation_id: Uuid,
    /// From when to when a sprint goes. This and the status belong to the source of the sprints.
    pub(super) date_id: Uuid,
    pub(super) status_id: Uuid,
}

impl Source {
    /// Whether a property is a relation of the source to itself, which nobody shows only from the other side.
    fn leads_to_itself(&self, property: &Property) -> bool {
        let target = property.config.relation.map(|relation| relation.source_id.to_string());
        target.as_ref() == Some(&self.id) && property.mirror_of.is_none()
    }

    /// Refuses settings that name something of another kind than they need.
    pub(super) fn check_settings(&self, settings: &SourceSettings) -> Result<()> {
        let is = |id: Uuid, fits: &dyn Fn(&Property) -> bool| self.property(id).is_ok_and(fits);
        let is_kind = |id: Uuid, kind: PropertyType| is(id, &|property| property.kind == kind);
        let parent = settings.parent_id.is_none_or(|id| {
            is(id, &|property| {
                self.leads_to_itself(property) && property.config.is_single == Some(true)
            })
        });
        let dependencies = settings.dependencies.is_none_or(|wanted| {
            is(wanted.relation_id, &|property| self.leads_to_itself(property)) && is_kind(wanted.date_id, PropertyType::Date)
        });
        let tasks = settings.tasks.is_none_or(|tasks| {
            is(tasks.status_id, &|property| {
                matches!(property.kind, PropertyType::Status | PropertyType::Checkbox)
            }) && tasks.person_id.is_none_or(|id| is_kind(id, PropertyType::Person))
                && tasks.date_id.is_none_or(|id| is_kind(id, PropertyType::Date))
        });
        if parent && dependencies && tasks {
            Ok(())
        } else {
            Err(AppError::MemoPropertyConfig)
        }
    }
}

impl Sprints {
    /// Whether a relation leads a row to its only sprint. Returns the source that the sprints are in.
    pub(super) fn target(self, source: &Source) -> Option<Uuid> {
        let relation = source.property(self.relation_id).ok()?;
        let target = relation.config.relation.filter(|_| relation.config.is_single == Some(true))?;
        Some(target.source_id)
    }

    /// Whether the sprints have what is needed.
    pub(super) fn fit(self, sprints: &Source) -> bool {
        let is = |id: Uuid, kind: PropertyType| sprints.property(id).is_ok_and(|property| property.kind == kind);
        is(self.date_id, PropertyType::Date) && is(self.status_id, PropertyType::Status)
    }
}

impl SourceSettings {
    /// What a template leaves open, filled in for whoever makes a row of it now.
    pub(super) fn fillings(&self, template_id: Uuid, user_id: &str, calendar: Calendar) -> Vec<(Uuid, Value)> {
        let clock = Clock {
            zone: calendar.zone,
            now: calendar.now,
        };
        let at = |from| {
            Value::Date(DateValue {
                from,
                to: None,
                time_zone: matches!(from, Moment::Time(_)).then(|| calendar.zone.name().to_owned()),
                reminder: None,
            })
        };
        let fill = |filling: &Filling| match filling {
            Filling::Today => at(clock.today()),
            Filling::Now => at(clock.now()),
            Filling::Me => Value::Person(vec![user_id.to_owned()]),
        };
        let fillings = self.templates.get(&template_id).into_iter().flatten();
        fillings.map(|(id, filling)| (*id, fill(filling))).collect()
    }

    /// The same for the copy of a source.
    pub(super) fn renamed(&self, name: &impl Fn(&str) -> Uuid) -> Self {
        let name = |id: Uuid| name(&id.to_string());
        Self {
            layout: self.layout.iter().map(|(id, visibility)| (name(*id), *visibility)).collect(),
            default_template_id: self.default_template_id.map(name),
            templates: self
                .templates
                .iter()
                .map(|(id, fillings)| (name(*id), fillings.iter().map(|(id, filling)| (name(*id), *filling)).collect()))
                .collect(),
            parent_id: self.parent_id.map(name),
            dependencies: self.dependencies.map(|dependencies| Dependencies {
                relation_id: name(dependencies.relation_id),
                date_id: name(dependencies.date_id),
                ..dependencies
            }),
            tasks: self.tasks.map(|tasks| Tasks {
                status_id: name(tasks.status_id),
                person_id: tasks.person_id.map(name),
                date_id: tasks.date_id.map(name),
            }),
            page: self.page.as_ref().map(|page| PageLayout {
                pinned: page.pinned.iter().map(|id| name(*id)).collect(),
                place: page.place,
            }),
            // Whether the sprints are copied as well is only known when everything is there.
            sprints: self.sprints.map(|sprints| Sprints {
                relation_id: name(sprints.relation_id),
                ..sprints
            }),
        }
    }
}
