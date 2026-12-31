//! Forms ask somebody else for a row. A form is a view of a source, and each of its questions is a property.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Source,
    property::{ChoiceOption, NumberFormat, Property, PropertyType},
    value::{Value, ValueChanges},
    view::View,
};
use crate::{
    error::{AppError, InvalidField, Result, retry_locked},
    extract::Reason,
    memo::{
        Memo,
        access::Role,
        mutation::split,
        page::{Color, NewPage},
        space::Space,
        tree::Editor,
    },
    time::Timestamp,
};

const MAX_QUESTIONS: usize = 100;
const MAX_TITLE_CHARS: usize = 300;
const MAX_TEXT_CHARS: usize = 5000;
const MAX_LABEL_CHARS: usize = 50;
const MAX_WANTED: usize = 100;

/// What a form asks, and whom.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct Form {
    /// Nobody can answer before somebody opens it.
    is_open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    closes_at: Option<Timestamp>,
    audience: Respondents,
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    title: String,
    #[garde(length(chars, max = MAX_TEXT_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    description: String,
    #[garde(length(max = MAX_QUESTIONS), dive, custom(are_in_order))]
    questions: Vec<Question>,
    #[garde(length(chars, max = MAX_LABEL_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    submit_label: String,
    /// What whoever has answered gets to read.
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    done_title: String,
    #[garde(length(chars, max = MAX_TEXT_CHARS))]
    #[serde(skip_serializing_if = "String::is_empty")]
    done_text: String,
    /// Does not note who has answered, even if they are signed in.
    is_anonymous: bool,
    /// What those who are signed in may do with their answer afterwards. Without this they do not see it again.
    #[garde(inner(custom(is_for_respondents)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    respondent_role: Option<Role>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Respondents {
    #[default]
    Anyone,
    /// Everybody who has an account on this hub.
    SignedIn,
    /// Those who may see the database anyway.
    Members,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Question {
    property_id: Uuid,
    /// Instead of the name of the property.
    #[garde(inner(length(chars, min = 1, max = MAX_TITLE_CHARS)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[garde(inner(length(chars, min = 1, max = MAX_TEXT_CHARS)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default)]
    is_required: bool,
    #[serde(flatten)]
    #[garde(dive)]
    shape: Shape,
    /// Otherwise it is always there.
    #[garde(dive)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown_if: Option<Answered>,
}

/// How a question looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
struct Shape {
    /// Has room for several lines.
    is_long: bool,
    /// Shows the options in a menu, and not one below the other.
    is_dropdown: bool,
    #[garde(inner(range(min = 1, max = 100)))]
    #[serde(skip_serializing_if = "Option::is_none")]
    max_choices: Option<u8>,
}

/// One of some answers to a question before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Answered {
    property_id: Uuid,
    /// The names of options, or `true` and `false`.
    #[garde(length(min = 1, max = MAX_WANTED), inner(length(bytes, max = 36)))]
    any_of: Vec<String>,
}

/// A form as somebody sees it who is about to answer.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenForm {
    id: String,
    title: String,
    description: String,
    submit_label: String,
    audience: Respondents,
    is_anonymous: bool,
    questions: Vec<OpenQuestion>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenQuestion {
    property_id: Uuid,
    #[serde(rename = "type")]
    kind: PropertyType,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    is_required: bool,
    #[serde(flatten)]
    shape: Shape,
    #[serde(skip_serializing_if = "Option::is_none")]
    shown_if: Option<Answered>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<NumberFormat>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<OpenOption>,
}

#[derive(Debug, Serialize)]
struct OpenOption {
    id: String,
    name: String,
    color: Option<Color>,
}

/// What somebody has answered.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewAnswers {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// The answer to the question whose property is the title.
    #[garde(length(chars, max = MAX_TITLE_CHARS))]
    #[serde(default)]
    title: String,
    #[garde(length(max = MAX_QUESTIONS))]
    #[serde(default)]
    values: ValueChanges,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thanks {
    title: String,
    text: String,
    /// Where the answer is, for those who may see it.
    page_id: Option<Uuid>,
}

/// A form with everything that it needs.
struct Found {
    user_id: String,
    view_id: String,
    source: Source,
    form: Form,
}

fn is_for_respondents(role: &Role, (): &()) -> garde::Result {
    match role {
        Role::Viewer | Role::Commenter | Role::Editor => Ok(()),
        _ => Err(Reason::InvalidValue.into()),
    }
}

/// A question only depends on what was asked before it, and no property is asked for twice.
fn are_in_order(questions: &[Question], (): &()) -> garde::Result {
    let mut known = HashSet::new();
    let is_fine = questions.iter().all(|question| {
        let follows = question
            .shown_if
            .as_ref()
            .is_none_or(|answered| known.contains(&answered.property_id));
        follows && known.insert(question.property_id)
    });
    if is_fine { Ok(()) } else { Err(Reason::InvalidValue.into()) }
}

impl PropertyType {
    /// Whether somebody can answer it who knows nothing of the space. Nobody is asked where they are.
    fn is_asked(self) -> bool {
        matches!(
            self,
            Self::Title
                | Self::Text
                | Self::Number
                | Self::Select
                | Self::MultiSelect
                | Self::Status
                | Self::Date
                | Self::Checkbox
                | Self::Url
                | Self::Email
                | Self::Phone
        )
    }
}

impl Answered {
    fn is_met(&self, values: &ValueChanges) -> bool {
        let given = values.get(&self.property_id).and_then(Option::as_ref);
        let is_wanted = |answer: &str| self.any_of.iter().any(|wanted| wanted == answer);
        match given {
            Some(Value::Select(id) | Value::Status(id)) => is_wanted(&id.to_string()),
            Some(Value::MultiSelect(ids)) => ids.iter().any(|id| is_wanted(&id.to_string())),
            Some(Value::Checkbox(true)) => is_wanted("true"),
            // Nobody has to say that something is off.
            Some(Value::Checkbox(false)) | None => is_wanted("false"),
            Some(_) => false,
        }
    }
}

impl Form {
    /// The questions whose properties are still there, with those.
    fn asked<'a>(&'a self, source: &'a Source) -> impl Iterator<Item = (&'a Question, &'a Property)> {
        self.questions.iter().filter_map(|question| {
            let id = question.property_id.to_string();
            let property = source.living().find(|property| property.id == id)?;
            property.kind.is_asked().then_some((question, property))
        })
    }

    /// Leaves out what was not asked, and refuses answers that miss something.
    fn check(&self, source: &Source, answers: &NewAnswers) -> Result<NewAnswers> {
        if answers.values.values().flatten().any(|answer| matches!(answer, Value::Place(_))) {
            return Err(AppError::MemoValueInvalid);
        }
        let mut left = NewAnswers {
            id: answers.id,
            title: String::new(),
            values: ValueChanges::new(),
        };
        let mut missing = Vec::new();
        for (question, property) in self.asked(source) {
            if !question.shown_if.as_ref().is_none_or(|answered| answered.is_met(&left.values)) {
                continue;
            }
            let id = question.property_id;
            let is_answered = if property.kind == PropertyType::Title {
                answers.title.trim().clone_into(&mut left.title);
                !left.title.is_empty()
            } else {
                let answer = answers.values.get(&id).and_then(Option::as_ref);
                let answer = answer.filter(|answer| !answer.is_empty());
                let is_too_much = |answer: &Value| {
                    let most = question.shape.max_choices.map_or(usize::MAX, usize::from);
                    matches!(answer, Value::MultiSelect(ids) if ids.len() > most)
                };
                if answer.is_some_and(is_too_much) {
                    return Err(AppError::MemoValueInvalid);
                }
                // A question without an answer has not even the default of its property.
                left.values.insert(id, answer.cloned());
                answer.is_some()
            };
            if question.is_required && !is_answered {
                missing.push(InvalidField::new(format!("values.{id}"), Reason::Required));
            }
        }
        if missing.is_empty() {
            Ok(left)
        } else {
            Err(AppError::invalid_fields(missing))
        }
    }

    fn is_open(&self) -> bool {
        self.is_open && self.closes_at.is_none_or(|end| end > Timestamp::now())
    }
}

impl OpenQuestion {
    fn new(question: &Question, property: &Property) -> Self {
        let option = |option: &ChoiceOption| OpenOption {
            id: option.id.clone(),
            name: option.name.clone(),
            color: option.color,
        };
        Self {
            property_id: question.property_id,
            kind: property.kind,
            text: question.text.clone().unwrap_or_else(|| property.name.clone()),
            description: question.description.clone(),
            is_required: question.is_required,
            shape: question.shape,
            shown_if: question.shown_if.clone(),
            number: property.config.number.clone(),
            options: property.options.iter().map(option).collect(),
        }
    }
}

impl Memo {
    /// Finds a form that somebody may answer. `visitor` is who that is, if they are signed in.
    async fn find_form(&self, visitor: Option<&str>, view_id: Uuid) -> Result<Found> {
        let mut connection = self.database.acquire().await?;
        let place = sqlx::query!(
            "SELECT space.id AS space_id, space.user_id, view.page_id, view.source_id FROM memo_view AS view
             JOIN memo_page AS page ON page.id = view.page_id AND page.trashed_at IS NULL
             JOIN memo_space AS space ON space.id = page.space_id
             WHERE view.id = ? AND view.type = 'form'",
            view_id.to_string()
        );
        let place = place.fetch_optional(&mut *connection).await?.ok_or(AppError::MemoViewNotFound)?;
        let view = View::find(&mut connection, &place.user_id, &place.space_id, &view_id.to_string()).await?;
        let source_id = place.source_id.ok_or(AppError::MemoViewNotFound)?;
        let source = Source::find(&mut connection, &place.space_id, &source_id).await?;
        let is_gone = sqlx::query_scalar!(
            r#"SELECT trashed_at IS NOT NULL AS "is_gone: bool" FROM memo_page WHERE id = ?"#,
            source.database_id
        );
        if source.trashed_at.is_some() || is_gone.fetch_one(&mut *connection).await? {
            return Err(AppError::MemoViewNotFound);
        }
        drop(connection);
        let form = view.config.0.form.ok_or(AppError::MemoFormClosed)?;
        let is_owner = visitor == Some(&*place.user_id);
        match form.audience {
            Respondents::SignedIn | Respondents::Members if visitor.is_none() => return Err(AppError::Unauthorized),
            Respondents::Members if !is_owner => {
                self.open(visitor.unwrap_or_default(), &source.database_id, Role::Viewer)
                    .await
                    .map_err(|error| if error.is_lasting() { AppError::MemoViewNotFound } else { error })?;
            }
            Respondents::Anyone | Respondents::SignedIn | Respondents::Members => {}
        }
        // Whoever makes the form looks at it before it opens.
        if !form.is_open() && !is_owner {
            return Err(AppError::MemoFormClosed);
        }
        Ok(Found {
            user_id: place.user_id,
            view_id: view.id,
            source,
            form: *form,
        })
    }

    pub async fn form(&self, visitor: Option<&str>, view_id: Uuid) -> Result<OpenForm> {
        let Found { source, form, view_id, .. } = self.find_form(visitor, view_id).await?;
        Ok(OpenForm {
            id: view_id,
            questions: form
                .asked(&source)
                .map(|(question, property)| OpenQuestion::new(question, property))
                .collect(),
            title: form.title,
            description: form.description,
            submit_label: form.submit_label,
            audience: form.audience,
            is_anonymous: form.is_anonymous,
        })
    }

    /// Makes a row of what somebody has answered.
    pub async fn answer_form(&self, visitor: Option<&str>, view_id: Uuid, answers: NewAnswers) -> Result<Thanks> {
        let found = self.find_form(visitor, view_id).await?;
        let answers = found.form.check(&found.source, &answers)?;
        let page_id = answers.id;
        let respondent = visitor.filter(|_| !found.form.is_anonymous);
        let is_new = retry_locked(|| self.try_answer(respondent, &found, &answers)).await??;
        let role = found.form.respondent_role.zip(respondent.filter(|id| **id != *found.user_id));
        if is_new && let Some((role, respondent)) = role {
            self.let_respondent_in(respondent, &found.user_id, page_id, role).await?;
        }
        Ok(Thanks {
            title: found.form.done_title,
            text: found.form.done_text,
            page_id: (is_new && role.is_some()).then_some(page_id),
        })
    }

    /// Returns whether there is a new row. Otherwise the name of it was taken, mostly because the same was sent before.
    async fn try_answer(&self, respondent: Option<&str>, found: &Found, answers: &NewAnswers) -> sqlx::Result<Result<bool>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, &found.user_id).await?;
        let id = answers.id.to_string();
        let known = sqlx::query_scalar!("SELECT 1 FROM memo_page WHERE id = ?", id);
        if known.fetch_optional(&mut *transaction).await?.is_some() {
            return Ok(Ok(false));
        }
        let source_id = found.source.id.parse().unwrap_or_default();
        let row = NewPage::row(answers.id, source_id, answers.title.clone(), answers.values.clone());
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id: respondent.unwrap_or(&found.user_id),
        };
        if let Err(refusal) = split(editor.create(row).await)? {
            return Ok(Err(refusal));
        }
        if respondent.is_none() {
            // The owner has not written it, and nobody knows who has.
            for touch in &mut space.touches {
                touch.actor = None;
            }
            sqlx::query!("UPDATE memo_page SET created_by = NULL, updated_by = NULL WHERE id = ?", id)
                .execute(&mut *transaction)
                .await?;
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(Ok(true))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_depends_on_questions_before() {
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let is_valid = |questions: serde_json::Value| {
            let form: Form = serde_json::from_value(json!({ "questions": questions })).unwrap();
            form.validate().is_ok()
        };
        let follows = |id: Uuid, other: Uuid| json!({ "propertyId": id, "shownIf": { "propertyId": other, "anyOf": ["true"] } });
        assert!(is_valid(json!([{ "propertyId": first }, follows(second, first)])));
        assert!(!is_valid(json!([follows(second, first), { "propertyId": first }])));
        assert!(!is_valid(json!([{ "propertyId": first }, { "propertyId": first }])));
        assert!(!is_valid(json!([follows(first, first)])));
        let owner: Form = serde_json::from_value(json!({ "respondentRole": "owner" })).unwrap();
        assert!(owner.validate().is_err());
    }
}
