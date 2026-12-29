//! Buttons and automations. Both do the same things, but somebody presses a button, and an automation waits for something to happen.

mod given;
mod run;
mod watch;

use std::collections::{BTreeMap, BTreeSet, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use run::Occasion;
pub use run::{Press, Ran};
pub use watch::{Touch, Watch};

use self::given::Given;
use super::{Memo, access::Role, filter::RowFilter, schedule::Timing, settings::TimeZone, source::Source};
use crate::{
    calendar::Recurrence,
    error::{AppError, Result, is_duplicate},
    extract::Reason,
    time::Timestamp,
};

const MAX_AUTOMATIONS: i64 = 50;
const MAX_NAME_CHARS: usize = 100;
const MAX_ACTIONS: usize = 20;
const MAX_VALUES: usize = 100;
const MAX_TEXT_CHARS: usize = 2000;
const MAX_MARKDOWN_BYTES: usize = 64 * 1024;
const MAX_ADDRESS_BYTES: usize = 2048;
/// Whom one action tells at most.
const MAX_ADDRESSEES: usize = 20;

/// When an automation begins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum Cause {
    /// When somebody presses it. It is on a page, or it is a property of the rows of a source.
    Button,
    /// When there is a new row, or when somebody has changed one.
    Rows {
        #[garde(length(min = 1))]
        on: BTreeSet<RowEvent>,
        /// Only changes of these count. Without any, all of them do.
        #[garde(length(max = MAX_VALUES))]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        property_ids: Vec<Uuid>,
        /// What has to be true for the row then.
        #[garde(dive)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<RowFilter>,
    },
    Time {
        starts_at: Timestamp,
        time_zone: TimeZone,
        #[garde(dive)]
        repeat: Recurrence,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowEvent {
    Added,
    Edited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum CauseKind {
    Button,
    Rows,
    Time,
}

/// What happens then, one after the other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum Action {
    /// Changes the row itself.
    SetValues {
        #[garde(inner(length(chars, min = 1, max = MAX_TEXT_CHARS)))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[garde(length(max = MAX_VALUES))]
        #[serde(default)]
        values: BTreeMap<Uuid, Given>,
    },
    AddRow {
        source_id: Uuid,
        #[garde(length(chars, max = MAX_TEXT_CHARS))]
        #[serde(default)]
        title: String,
        #[garde(length(max = MAX_VALUES))]
        #[serde(default)]
        values: BTreeMap<Uuid, Given>,
    },
    AddPage {
        /// Goes to the default folder without this.
        #[serde(default)]
        parent_id: Option<Uuid>,
        #[garde(length(chars, max = MAX_TEXT_CHARS))]
        #[serde(default)]
        title: String,
        #[garde(length(bytes, max = MAX_MARKDOWN_BYTES))]
        #[serde(default)]
        markdown: String,
    },
    /// Changes the rows of a source that fit.
    EditRows {
        source_id: Uuid,
        #[garde(dive)]
        filter: RowFilter,
        #[garde(length(min = 1, max = MAX_VALUES))]
        values: BTreeMap<Uuid, Given>,
    },
    /// Puts the row away.
    Archive,
    Notify {
        #[garde(length(min = 1, max = MAX_ADDRESSEES))]
        to: Vec<Addressee>,
        #[garde(length(chars, min = 1, max = MAX_TEXT_CHARS))]
        text: String,
    },
    /// Tells one of the webhooks that the user has.
    Webhook { webhook_id: Uuid },
    /// These are for the device where somebody presses a button. The hub leaves them out.
    Confirm {
        #[garde(length(chars, min = 1, max = MAX_TEXT_CHARS))]
        text: String,
    },
    Open {
        #[garde(length(bytes, min = 1, max = MAX_ADDRESS_BYTES))]
        address: String,
    },
    Insert {
        #[garde(length(bytes, min = 1, max = MAX_MARKDOWN_BYTES))]
        markdown: String,
        place: Place,
    },
}

/// Where a button puts what it inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Above,
    Below,
    Start,
    End,
}

/// Somebody to tell. Those who may not see the page hear nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Addressee {
    /// Whoever has made the automation.
    Owner,
    /// Whoever has pressed the button or changed the row.
    Actor,
    User(String),
    /// Everybody whom the row has in this property.
    Property(Uuid),
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: String,
    /// The page that a button is on, or the database.
    pub page_id: String,
    pub source_id: Option<String>,
    /// Only rows that this view shows count.
    pub view_id: Option<String>,
    pub name: String,
    #[serde(skip)]
    pub kind: CauseKind,
    #[serde(rename = "trigger")]
    pub cause: Json<Cause>,
    pub actions: Json<Vec<Action>>,
    pub is_active: bool,
    /// Why it has stopped by itself.
    pub failure: Option<Json<Failure>>,
    pub next_at: Option<Timestamp>,
    pub last_run_at: Option<Timestamp>,
    /// Whoever has written it last. It may do what they may.
    pub created_by: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Failure {
    at: Timestamp,
    error: Value,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(transparent)]
pub struct Actions(#[garde(length(max = MAX_ACTIONS), dive)] Vec<Action>);

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewAutomation {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// Only for the button of a page. The others belong to the database of their source.
    page_id: Option<Uuid>,
    source_id: Option<Uuid>,
    view_id: Option<Uuid>,
    #[garde(length(chars, min = 1, max = MAX_NAME_CHARS))]
    name: String,
    #[garde(dive)]
    trigger: Cause,
    #[garde(dive)]
    actions: Actions,
}

#[derive(Clone, Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct AutomationChanges {
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    name: Option<String>,
    #[garde(dive)]
    trigger: Option<Cause>,
    #[garde(dive)]
    actions: Option<Actions>,
    is_active: Option<bool>,
}

macro_rules! select_automations {
    ($rest:literal $(, $argument:expr)* $(,)?) => {
        sqlx::query_as!(
            $crate::memo::automation::Automation,
            r#"SELECT automation.id, automation.page_id, automation.source_id, automation.view_id, automation.name,
                      automation.kind AS "kind: CauseKind",
                      automation.cause AS "cause: Json<Cause>",
                      automation.actions AS "actions: Json<Vec<Action>>",
                      automation.is_active AS "is_active: bool",
                      automation.failure AS "failure: Json<Failure>",
                      automation.next_at, automation.last_run_at, automation.created_by, automation.created_at, automation.updated_at
               FROM memo_automation AS automation "# + $rest
            $(, $argument)*
        )
    };
}
use select_automations;

impl Cause {
    fn kind(&self) -> CauseKind {
        match self {
            Self::Button => CauseKind::Button,
            Self::Rows { .. } => CauseKind::Rows,
            Self::Time { .. } => CauseKind::Time,
        }
    }

    fn next_at(&self, now: Timestamp) -> Option<Timestamp> {
        let Self::Time {
            starts_at,
            time_zone,
            repeat,
        } = self
        else {
            return None;
        };
        Timing::repeated(*starts_at, time_zone.0, repeat.clone()).next(now)
    }
}

impl Action {
    /// Whether it is about the row that something has happened to.
    fn needs_row(&self) -> bool {
        matches!(self, Self::SetValues { .. } | Self::Archive)
            || matches!(self, Self::Notify { to, .. } if to.iter().any(|one| matches!(one, Addressee::Property(_))))
    }

    fn is_for_devices(&self) -> bool {
        matches!(self, Self::Confirm { .. } | Self::Open { .. } | Self::Insert { .. })
    }

    /// The source whose rows it changes, unless that is the row itself.
    fn source_id(&self) -> Option<Uuid> {
        match self {
            Self::AddRow { source_id, .. } | Self::EditRows { source_id, .. } => Some(*source_id),
            _ => None,
        }
    }

    fn has_formula(&self) -> bool {
        match self {
            Self::SetValues { values, .. } | Self::AddRow { values, .. } | Self::EditRows { values, .. } => {
                values.values().any(Given::is_worked_out)
            }
            _ => false,
        }
    }
}

/// Refuses actions that have nothing to work on.
fn check_actions(cause: &Cause, has_rows: bool, actions: &[Action]) -> Result<()> {
    let has_row = has_rows && cause.kind() != CauseKind::Time;
    let is_wrong = |action: &Action| {
        (!has_row && (action.needs_row() || action.has_formula())) || (action.is_for_devices() && cause.kind() != CauseKind::Button)
    };
    match actions.iter().position(is_wrong) {
        Some(index) => Err(AppError::invalid_field(format!("actions[{index}]"), Reason::InvalidValue)),
        None => Ok(()),
    }
}

impl Memo {
    /// The buttons of a page, and everything that happens by itself in the sources of a database.
    pub async fn automations(&self, user_id: &str, page_id: Uuid) -> Result<Vec<Automation>> {
        let page_id = page_id.to_string();
        self.open(user_id, &page_id, Role::Viewer).await?;
        let automations = select_automations!(
            "WHERE automation.page_id = ? ORDER BY automation.created_at, automation.id",
            page_id
        );
        Ok(automations.fetch_all(&self.database).await?)
    }

    /// Finds an automation whose page a user may do something with.
    async fn automation(&self, user_id: &str, id: Uuid, needed: Role) -> Result<Automation> {
        let automation = select_automations!("WHERE automation.id = ?", id.to_string());
        let automation = automation.fetch_optional(&self.database).await?;
        let automation = automation.ok_or(AppError::MemoAutomationNotFound)?;
        self.open(user_id, &automation.page_id, needed).await.map_err(|error| match error {
            AppError::MemoPageNotFound => AppError::MemoAutomationNotFound,
            error => error,
        })?;
        Ok(automation)
    }

    pub async fn add_automation(&self, user_id: &str, new: NewAutomation) -> Result<Automation> {
        let page_id = match (&new.trigger, new.page_id, new.source_id) {
            (Cause::Button, Some(page_id), None) => page_id.to_string(),
            (_, None, Some(source_id)) => self.home_of(source_id).await?.ok_or(AppError::MemoSourceNotFound)?,
            _ => return Err(AppError::invalid_field("sourceId", Reason::InvalidValue)),
        };
        self.open(user_id, &page_id, Role::Editor).await?;
        if let Some(view_id) = new.view_id {
            let of_source = sqlx::query_scalar!(
                "SELECT source_id FROM memo_view WHERE id = ? AND page_id = ?",
                view_id.to_string(),
                page_id
            );
            let of_source = of_source.fetch_optional(&self.database).await?.flatten();
            if new.trigger.kind() != CauseKind::Rows || of_source != new.source_id.map(|id| id.to_string()) {
                return Err(AppError::MemoViewNotFound);
            }
        }
        self.check_automation(user_id, new.source_id, &new.trigger, &new.actions.0).await?;
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_automation WHERE page_id = ?", page_id);
        if count.fetch_one(&self.database).await? >= MAX_AUTOMATIONS {
            return Err(AppError::MemoLimitReached);
        }
        let id = new.id.to_string();
        let inserted = sqlx::query!(
            "INSERT INTO memo_automation (id, page_id, source_id, view_id, name, kind, cause, actions, next_at, created_by)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            page_id,
            new.source_id.map(|id| id.to_string()),
            new.view_id.map(|id| id.to_string()),
            new.name,
            new.trigger.kind(),
            Json(&new.trigger),
            Json(&new.actions.0),
            new.trigger.next_at(Timestamp::now()),
            user_id
        );
        match inserted.execute(&self.database).await {
            // The same request again.
            Err(error) if !is_duplicate(&error) => return Err(error.into()),
            _ => {}
        }
        self.bell.notify_one();
        match self.automation(user_id, new.id, Role::Editor).await {
            Ok(automation) if automation.page_id == page_id => Ok(automation),
            Ok(_) | Err(AppError::MemoAutomationNotFound) => Err(AppError::MemoIdTaken),
            Err(error) => Err(error),
        }
    }

    /// Refuses an automation that could not work, or that would reach further than its writer.
    async fn check_automation(&self, user_id: &str, source_id: Option<Uuid>, cause: &Cause, actions: &[Action]) -> Result<()> {
        check_actions(cause, source_id.is_some(), actions)?;
        for id in actions.iter().filter_map(Action::source_id).collect::<HashSet<_>>() {
            let home = self.home_of(id).await?.ok_or(AppError::MemoSourceNotFound)?;
            self.open(user_id, &home, Role::ContentEditor).await.map_err(|error| match error {
                AppError::MemoPageNotFound => AppError::MemoSourceNotFound,
                error => error,
            })?;
        }
        for action in actions {
            if let Action::Webhook { webhook_id } = action {
                self.webhook(user_id, *webhook_id).await?;
            }
        }
        if let (Cause::Rows { filter: Some(filter), .. }, Some(source_id)) = (cause, source_id) {
            let space = self.home(user_id, source_id, Role::Viewer).await?;
            let mut connection = self.database.acquire().await?;
            let source = Source::find(&mut connection, &space.id, &source_id.to_string()).await?;
            if !filter.clone().fit(&|id| source.held(id)) {
                return Err(AppError::MemoFilterInvalid);
            }
        }
        Ok(())
    }

    /// Changes an automation. Whoever writes what it does is the one whose rights it has from then on.
    pub async fn change_automation(&self, user_id: &str, id: Uuid, changes: AutomationChanges) -> Result<Automation> {
        let known = self.automation(user_id, id, Role::Editor).await?;
        let is_rewritten = changes.trigger.is_some() || changes.actions.is_some();
        let cause = changes.trigger.unwrap_or(known.cause.0);
        let actions = changes.actions.map_or(known.actions.0, |actions| actions.0);
        // A button has its place, and the others have none.
        if (cause.kind() == CauseKind::Button) != (known.kind == CauseKind::Button) {
            return Err(AppError::invalid_field("trigger", Reason::InvalidValue));
        }
        let writer = if is_rewritten { user_id } else { &known.created_by };
        let source_id = known.source_id.as_deref().and_then(|id| id.parse().ok());
        if is_rewritten {
            self.check_automation(user_id, source_id, &cause, &actions).await?;
        }
        let is_active = changes.is_active.unwrap_or(known.is_active);
        let now = Timestamp::now();
        sqlx::query!(
            "UPDATE memo_automation SET name = ?, kind = ?, cause = ?, actions = ?, is_active = ?, failure = IF(?, NULL, failure),
                    next_at = ?, created_by = ?, updated_at = ? WHERE id = ?",
            changes.name.unwrap_or(known.name),
            cause.kind(),
            Json(&cause),
            Json(&actions),
            is_active,
            is_active,
            cause.next_at(now).filter(|_| is_active),
            writer,
            now,
            known.id
        )
        .execute(&self.database)
        .await?;
        self.bell.notify_one();
        self.automation(user_id, id, Role::Editor).await
    }

    pub async fn delete_automation(&self, user_id: &str, id: Uuid) -> Result<()> {
        let known = self.automation(user_id, id, Role::Editor).await?;
        sqlx::query!("DELETE FROM memo_automation WHERE id = ?", known.id)
            .execute(&self.database)
            .await?;
        Ok(())
    }
}

/// Those that wait for changes in the rows of a source.
async fn waiting_for_rows(connection: &mut MySqlConnection, source_id: &str) -> sqlx::Result<Vec<Automation>> {
    let automations = select_automations!(
        "JOIN memo_page AS page ON page.id = automation.page_id AND page.trashed_at IS NULL
         JOIN memo_source AS source ON source.id = automation.source_id AND source.trashed_at IS NULL
         WHERE automation.source_id = ? AND automation.kind = 'rows' AND automation.is_active ORDER BY automation.created_at, automation.id",
        source_id
    );
    automations.fetch_all(connection).await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(actions: Value) -> Vec<Action> {
        serde_json::from_value(actions).unwrap()
    }

    #[test]
    fn needs_a_row_for_what_is_about_a_row() {
        let time: Cause = serde_json::from_value(json!({
            "type": "time", "startsAt": "2027-01-01T00:00:00.000Z", "timeZone": "Asia/Seoul", "repeat": { "freq": "DAILY" },
        }))
        .unwrap();
        let archive = read(json!([{ "type": "archive" }]));
        assert!(check_actions(&time, true, &archive).is_err());
        assert!(check_actions(&Cause::Button, false, &archive).is_err());
        assert!(check_actions(&Cause::Button, true, &archive).is_ok());
        let asks = read(json!([{ "type": "confirm", "text": "보낼까요?" }]));
        assert!(check_actions(&Cause::Button, false, &asks).is_ok());
        assert!(check_actions(&time, true, &asks).is_err(), "nobody is there to answer");
        let source_id = Uuid::new_v4();
        let worked = read(json!([{ "type": "add_row", "sourceId": source_id, "values": { source_id: { "formula": "1 + 1" } } }]));
        assert!(check_actions(&time, true, &worked).is_err());
        assert!(check_actions(&Cause::Button, true, &worked).is_ok());
    }
}
