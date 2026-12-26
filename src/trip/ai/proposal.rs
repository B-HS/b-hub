//! Changes to the schedule of a trip that a model has proposed. They are made once the user has agreed, and only while the trip is still the one
//! that the model has seen.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{MySqlConnection, query, types::Json};
use uuid::Uuid;

use super::{JobKind, failure::Failure, word};
use crate::{
    error::AppError,
    javascript::{number, text},
    time::Timestamp,
    trip::{
        Level, Result, Trip, TripDetail, TripError,
        content::EditedDay,
        day::save_day_within,
        detail::{DayDetail, find_detail},
        error::retry,
        input::{Checked, Fields, INVALID, Input, uuid},
        lock,
    },
};

const MAX_CHANGES: usize = 100;
const MAX_TIME_LABEL_LENGTH: usize = 40;
const MAX_TITLE_LENGTH: usize = 200;
const MAX_NOTE_LENGTH: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
enum Operation {
    Add,
    Update,
    Delete,
}

/// One change as a model has written it. What cannot be used of it is left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedChange {
    operation: Operation,
    day_index: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// The inner one is missing where the note is to be removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[allow(clippy::option_option, reason = "a note that is not mentioned stays")]
    note: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum ProposalStatus {
    Pending,
    Approved,
    Applying,
    Rejected,
    Applied,
}

/// What the user thinks of a proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, Serialize)]
pub struct Decided {
    status: ProposalStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    status: ProposalStatus,
    trip_id: String,
}

/// The state of a trip that a model has seen.
#[derive(Clone, Copy, Debug)]
pub struct Base {
    revision: i32,
    updated_at: Timestamp,
}

impl ProposalStatus {
    /// The original once marked proposals as `applying` for ten minutes. One that it never finished can be applied again.
    pub fn read(stored: Self, lease_expires_at: Option<Timestamp>) -> Self {
        let is_abandoned = || lease_expires_at.is_none_or(|end| end <= Timestamp::now());
        if stored == Self::Applying && is_abandoned() {
            Self::Approved
        } else {
            stored
        }
    }
}

impl Input for Decision {
    fn read(value: &Value) -> Checked<Self> {
        word(Fields::of(value)?, "decision")
    }
}

/// A text that is cut where it is too long. Anything else counts as missing.
fn loose_text(fields: Fields<'_>, name: &str, max_length: usize) -> Option<String> {
    let trimmed = text::trim(fields.get(name)?.as_str()?);
    (!trimmed.is_empty()).then(|| text::prefix(trimmed, max_length).to_owned())
}

impl Input for ProposedChange {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let id = |name| fields.get(name).and_then(Value::as_str).map(str::to_owned);
        let day_index = fields.get("dayIndex").and_then(|index| number::integer(index.as_number()?));
        Ok(Self {
            operation: word(fields, "operation")?,
            day_index: day_index.filter(|index| *index >= 0).ok_or(INVALID)?,
            item_id: id("itemId"),
            time_label: loose_text(fields, "timeLabel", MAX_TIME_LABEL_LENGTH),
            title: loose_text(fields, "title", MAX_TITLE_LENGTH),
            note: match fields.get("note") {
                Some(Value::Null) => Some(None),
                Some(Value::String(note)) => Some(Some(text::prefix(note, MAX_NOTE_LENGTH).to_owned())),
                _ => None,
            },
            kind_id: id("kindId"),
        })
    }
}

impl ProposedChange {
    /// Whether the change says everything that it needs.
    fn is_complete(&self) -> bool {
        match self.operation {
            Operation::Add => self.time_label.is_some() && self.title.is_some() && self.kind_id.is_some(),
            Operation::Update | Operation::Delete => self.item_id.is_some(),
        }
    }

    /// Changes the entries of a day, which are written like those of the form.
    fn apply(&self, items: &mut Vec<Value>) -> Result<()> {
        if self.operation == Operation::Add {
            let (Some(time_label), Some(title), Some(kind_id)) = (&self.time_label, &self.title, &self.kind_id) else {
                return Err(unfit());
            };
            items.push(json!({ "timeLabel": time_label, "title": title, "note": self.note, "kindId": kind_id }));
            return Ok(());
        }
        let place = self
            .item_id
            .as_ref()
            .and_then(|id| items.iter().position(|item| item["id"] == **id));
        let place = place.ok_or_else(unfit)?;
        if self.operation == Operation::Delete {
            items.remove(place);
            return Ok(());
        }
        let item = &mut items[place];
        for (name, text) in [("timeLabel", &self.time_label), ("title", &self.title), ("kindId", &self.kind_id)] {
            if let Some(text) = text {
                item[name] = json!(text);
            }
        }
        if let Some(note) = &self.note {
            item["note"] = json!(note);
        }
        Ok(())
    }
}

/// The proposal asks for something that the trip does not have.
fn unfit() -> TripError {
    TripError::invalid("error.aiProposalUnreadable")
}

fn proposal_not_found() -> TripError {
    TripError::not_found("error.aiProposalNotFound")
}

fn already_decided() -> TripError {
    TripError::invalid("error.aiProposalAlreadyDecided")
}

/// Reads stored changes. They do not have to be complete, because the original once stored others.
pub fn read_changes(stored: &Value) -> Checked<Vec<ProposedChange>> {
    stored.as_array().ok_or(INVALID)?.iter().map(ProposedChange::read).collect()
}

/// Finds the changes in the answer to a proposal, which may have other words around them. The answer to a question has none.
pub fn read_answer(kind: JobKind, answer: &str) -> std::result::Result<Option<Vec<ProposedChange>>, Failure> {
    if text::trim(answer).is_empty() {
        return Err(Failure::JobFailed);
    }
    if kind == JobKind::Question {
        return Ok(None);
    }
    let changes = || {
        let json = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
        let answer: Value = serde_json::from_str(json).ok()?;
        let changes = read_changes(answer.get("changes")?).ok()?;
        (changes.len() <= MAX_CHANGES && changes.iter().all(ProposedChange::is_complete)).then_some(changes)
    };
    changes().map(Some).ok_or(Failure::ProposalUnreadable)
}

pub async fn insert_proposal(
    connection: &mut MySqlConnection,
    job_id: &str,
    trip_id: &str,
    changes: &[ProposedChange],
    base: Base,
) -> sqlx::Result<()> {
    let now = Timestamp::now();
    query!(
        "INSERT INTO trip_ai_proposal (id, job_id, trip_id, changes, base_trip_revision, base_trip_updated_at, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        Uuid::new_v4().to_string(),
        job_id,
        trip_id,
        Json(changes),
        base.revision,
        base.updated_at,
        now,
        now
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// The part of a trip that a model gets to see.
#[derive(Debug, Serialize)]
pub struct Context<'a> {
    title: &'a str,
    destination: &'a str,
    dates: [chrono::NaiveDate; 2],
    kinds: Vec<ContextKind<'a>>,
    days: Vec<ContextDay<'a>>,
    bookings: Vec<ContextBooking<'a>>,
}

#[derive(Debug, Serialize)]
struct ContextKind<'a> {
    id: &'a str,
    label: &'a str,
}

/// The index is the place of the day in the list, which is not always the one that is stored.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextDay<'a> {
    day_index: usize,
    date: chrono::NaiveDate,
    title: &'a str,
    items: Vec<ContextItem<'a>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextItem<'a> {
    id: &'a str,
    time: &'a str,
    title: &'a str,
    note: Option<&'a str>,
    kind_id: &'a str,
}

#[derive(Debug, Serialize)]
struct ContextBooking<'a> {
    title: &'a str,
    when: Option<&'a str>,
    status: Option<&'a str>,
}

impl<'a> Context<'a> {
    pub fn of(trip: &'a TripDetail) -> Self {
        let kinds = trip.schedule_kinds.iter().map(|kind| ContextKind {
            id: &kind.id,
            label: &kind.row.label,
        });
        let days = trip.days.iter().enumerate().map(|(day_index, day)| ContextDay {
            day_index,
            date: day.day.row.date,
            title: &day.day.row.title,
            items: context_items(day),
        });
        let bookings = trip.bookings.iter().map(|booking| ContextBooking {
            title: &booking.booking.row.title,
            when: booking.booking.row.when_label.as_deref(),
            status: booking.booking.row.plan_status.as_deref(),
        });
        Self {
            title: &trip.basics.title,
            destination: &trip.basics.destination,
            dates: [trip.basics.start_date, trip.basics.end_date],
            kinds: kinds.collect(),
            days: days.collect(),
            bookings: bookings.collect(),
        }
    }
}

fn context_items(day: &DayDetail) -> Vec<ContextItem<'_>> {
    let items = day.schedule_items.iter().map(|item| ContextItem {
        id: &item.id,
        time: &item.row.time_label,
        title: &item.row.title,
        note: item.row.note.as_deref(),
        kind_id: &item.row.kind_id,
    });
    items.collect()
}

impl Base {
    /// A proposal has to name the state that its context was read from. If the trip changes while the model writes, it is out of date.
    pub fn of(trip: &TripDetail) -> Self {
        Self {
            revision: trip.revision,
            updated_at: trip.updated_at,
        }
    }
}

/// The days as they are after the changes, in the order in which these name them.
fn changed_days(trip: &TripDetail, changes: &[ProposedChange]) -> Result<Vec<EditedDay>> {
    let is_known = |id: &String| trip.schedule_kinds.iter().any(|kind| kind.id == *id);
    if !changes.iter().filter_map(|change| change.kind_id.as_ref()).all(is_known) {
        return Err(unfit());
    }
    let mut seen = HashSet::new();
    let indexes = changes.iter().map(|change| change.day_index).filter(|index| seen.insert(*index));
    let days = indexes.map(|index| {
        let day = usize::try_from(index)
            .ok()
            .and_then(|index| trip.days.get(index))
            .ok_or_else(unfit)?;
        let mut day = serde_json::to_value(day).map_err(AppError::from)?;
        let mut items = day["scheduleItems"].as_array().cloned().unwrap_or_default();
        for change in changes.iter().filter(|change| change.day_index == index) {
            change.apply(&mut items)?;
        }
        day["scheduleItems"] = items.into();
        Ok(EditedDay::read(&day)?)
    });
    days.collect()
}

impl Trip {
    /// Finds the trip of a proposal that was made for the user, who also still has to be allowed to change that trip.
    async fn trip_of_proposal(&self, user_id: &str, proposal_id: &str) -> Result<String> {
        uuid(proposal_id)?;
        let proposal = query!(
            "SELECT proposal.trip_id, conversation.user_id FROM trip_ai_proposal AS proposal
             JOIN trip_ai_job AS job ON job.id = proposal.job_id
             JOIN trip_ai_conversation AS conversation ON conversation.id = job.conversation_id
             WHERE proposal.id = ?",
            proposal_id
        );
        let proposal = proposal.fetch_optional(self.database()).await?;
        let proposal = proposal
            .filter(|proposal| proposal.user_id == user_id)
            .ok_or_else(proposal_not_found)?;
        self.authorize(&proposal.trip_id, user_id, Level::Edit).await?;
        Ok(proposal.trip_id)
    }

    /// Accepts or declines a proposal, which cannot be taken back.
    pub async fn decide_proposal(&self, user_id: &str, proposal_id: &str, decision: Decision) -> Result<Decided> {
        self.trip_of_proposal(user_id, proposal_id).await?;
        let status = match decision {
            Decision::Approve => ProposalStatus::Approved,
            Decision::Reject => ProposalStatus::Rejected,
        };
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let stored = query!(
                r#"SELECT status AS "status: ProposalStatus" FROM trip_ai_proposal WHERE id = ? FOR UPDATE"#,
                proposal_id
            );
            let stored = stored.fetch_optional(&mut *transaction).await?.ok_or_else(proposal_not_found)?;
            if stored.status != ProposalStatus::Pending {
                return Err(already_decided());
            }
            query!(
                "UPDATE trip_ai_proposal SET status = ?, updated_at = ? WHERE id = ?",
                status,
                Timestamp::now(),
                proposal_id
            )
            .execute(&mut *transaction)
            .await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(Decided { status })
    }

    /// Writes an accepted proposal into the trip, completely or not at all. One that was applied already stays as it is.
    pub async fn apply_proposal(&self, user_id: &str, proposal_id: &str) -> Result<Applied> {
        let trip_id = self.trip_of_proposal(user_id, proposal_id).await?;
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock(&mut transaction, &trip_id).await?;
            let proposal = query!(
                r#"SELECT status AS "status: ProposalStatus", lease_expires_at, changes AS "changes: Json<Value>", base_trip_revision
                   FROM trip_ai_proposal WHERE id = ? FOR UPDATE"#,
                proposal_id
            );
            let proposal = proposal.fetch_optional(&mut *transaction).await?.ok_or_else(proposal_not_found)?;
            match ProposalStatus::read(proposal.status, proposal.lease_expires_at) {
                ProposalStatus::Approved => {}
                ProposalStatus::Applied => return Ok(()),
                ProposalStatus::Applying => return Err(already_decided()),
                ProposalStatus::Pending | ProposalStatus::Rejected => return Err(TripError::invalid("error.aiProposalApprovalRequired")),
            }
            let trip = find_detail(&mut transaction, &trip_id)
                .await?
                .ok_or_else(TripError::trip_not_found)?;
            if proposal.base_trip_revision.is_some_and(|revision| revision != trip.revision) {
                return Err(TripError::new(AppError::PreconditionFailed, "error.aiProposalStale"));
            }
            for day in changed_days(&trip, &read_changes(&proposal.changes)?)? {
                save_day_within(&mut transaction, &trip_id, &day).await?;
            }
            query!(
                "UPDATE trip_ai_proposal SET status = 'applied', lease_id = NULL, lease_expires_at = NULL, updated_at = ? WHERE id = ?",
                Timestamp::now(),
                proposal_id
            )
            .execute(&mut *transaction)
            .await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(Applied {
            status: ProposalStatus::Applied,
            trip_id,
        })
    }
}
