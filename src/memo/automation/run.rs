use std::{collections::HashSet, slice::from_ref, str::FromStr};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json5, json};
use sqlx::types::Json;
use uuid::Uuid;

use super::{Action, Addressee, Automation, Cause, CauseKind, Failure, select_automations};
use crate::{
    error::{AppError, Result},
    memo::{
        Memo, NewWrittenPage, Operation, RowChanges, ValueChanges,
        access::Role,
        activity::as_automation,
        notification::{Kind, NewNotification},
        sharing::members_of,
        source::{Source, Value},
        webhook,
    },
    time::Timestamp,
};

/// How many rows one action changes.
const MAX_EDITED: usize = 500;
const AT_ONCE: u32 = 100;

/// What an automation knows of the moment that it runs in.
#[derive(Clone, Debug, Default)]
pub struct Occasion {
    /// Missing when the time has come, and when a stranger has filled in a form.
    pub actor: Option<String>,
    pub row: Option<Uuid>,
    /// The source that the row is in.
    pub source_id: Option<Uuid>,
}

/// Which row a button is pressed for.
#[derive(Debug, Default, Deserialize, Validate)]
#[serde(rename_all = "camelCase", default)]
#[garde(allow_unvalidated)]
pub struct Press {
    page_id: Option<Uuid>,
}

/// What has come of it.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// The pages and rows that are new.
    page_ids: Vec<Uuid>,
}

/// Fills in what a text leaves open.
fn fill(text: &str, title: &str, actor: &str, today: &str) -> String {
    // The title may have the others in it, and stays as it is then.
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        rest = &rest[start..];
        let names = [("{title}", title), ("{actor}", actor), ("{today}", today)];
        if let Some((name, value)) = names.into_iter().find(|(name, _)| rest.starts_with(name)) {
            filled.push_str(value);
            rest = &rest[name.len()..];
        } else {
            filled.push('{');
            rest = &rest[1..];
        }
    }
    filled + rest
}

impl Memo {
    /// Does what a button does, with the rights of whoever presses it.
    pub async fn press(&self, user_id: &str, id: Uuid, press: &Press) -> Result<Ran> {
        let automation = self.automation(user_id, id, Role::Viewer).await?;
        if automation.kind != CauseKind::Button || !automation.is_active {
            return Err(AppError::MemoAutomationNotFound);
        }
        let place = match (&automation.source_id, press.page_id) {
            (Some(_), Some(row)) => row.to_string(),
            (None, None) => automation.page_id.clone(),
            _ => return Err(AppError::MemoNoRow),
        };
        let (page, _) = self.open_page(user_id, &place, Role::ContentEditor).await?;
        if page.source_id != automation.source_id && automation.source_id.is_some() {
            return Err(AppError::MemoNoRow);
        }
        let occasion = Occasion {
            actor: Some(user_id.to_owned()),
            row: press.page_id,
            source_id: automation.source_id.as_deref().and_then(|id| id.parse().ok()),
        };
        self.carry_out(user_id, &automation, &occasion).await
    }

    /// Does everything that an automation does, one after the other. What has happened before a mistake stays.
    async fn carry_out(&self, runner: &str, automation: &Automation, occasion: &Occasion) -> Result<Ran> {
        let mut ran = Ran::default();
        for action in automation.actions.iter() {
            if let Some(page_id) = Box::pin(self.act(runner, automation, occasion, action)).await? {
                ran.page_ids.push(page_id);
            }
        }
        Ok(ran)
    }

    async fn act(&self, runner: &str, automation: &Automation, occasion: &Occasion, action: &Action) -> Result<Option<Uuid>> {
        match action {
            Action::SetValues { title, values } => {
                let (row, source_id) = occasion.row.zip(occasion.source_id).ok_or(AppError::MemoNoRow)?;
                if let Some(title) = title {
                    let title = self.fill_in(runner, automation, occasion, title).await?;
                    let changes = serde_json::from_value(json!({ "title": title }))?;
                    self.change(runner, Operation::Update { page_id: row, changes }).await?;
                }
                if !values.is_empty() {
                    let source = self.source_for(runner, source_id).await?;
                    let values = self.work_out(runner, values, &source, occasion).await?;
                    self.change_values(runner, row, values).await?;
                }
            }
            Action::AddRow { source_id, title, values } => {
                let source = self.source_for(runner, *source_id).await?;
                let title = self.fill_in(runner, automation, occasion, title).await?;
                let values = self.work_out(runner, values, &source, occasion).await?;
                let id = Uuid::new_v4();
                let row = json!({ "id": id, "sourceId": source_id, "title": title, "values": values });
                self.create(runner, serde_json::from_value::<NewWrittenPage>(row)?).await?;
                return Ok(Some(id));
            }
            Action::AddPage {
                parent_id,
                title,
                markdown,
            } => {
                let id = Uuid::new_v4();
                let title = self.fill_in(runner, automation, occasion, title).await?;
                let mut page = json!({ "id": id, "title": title });
                if let Some(parent_id) = parent_id {
                    page["parentId"] = json!(parent_id);
                }
                if !markdown.is_empty() {
                    page["markdown"] = json!(markdown);
                }
                self.create(runner, serde_json::from_value::<NewWrittenPage>(page)?).await?;
                return Ok(Some(id));
            }
            Action::EditRows { source_id, filter, values } => {
                let source = self.source_for(runner, *source_id).await?;
                let ids = self.matching(runner, *source_id, from_ref(filter), None, None).await?;
                let values = self.work_out(runner, values, &source, occasion).await?;
                self.edit_rows(runner, *source_id, &ids, &values).await?;
            }
            Action::Archive => {
                let page_id = occasion.row.ok_or(AppError::MemoNoRow)?;
                self.change(runner, Operation::Archive { page_id }).await?;
            }
            Action::Notify { to, text } => self.tell_people(runner, automation, occasion, to, text).await?,
            Action::Webhook { webhook_id } => self.tell_webhook(automation, occasion, *webhook_id).await?,
            Action::Confirm { .. } | Action::Open { .. } | Action::Insert { .. } => {}
        }
        Ok(None)
    }

    async fn source_for(&self, user_id: &str, id: Uuid) -> Result<Source> {
        let space = self.home(user_id, id, Role::Viewer).await?;
        Source::find(&mut *self.database.acquire().await?, &space.id, &id.to_string()).await
    }

    async fn edit_rows(&self, runner: &str, source_id: Uuid, ids: &[String], values: &ValueChanges) -> Result<()> {
        let rows: Vec<_> = ids
            .iter()
            .take(MAX_EDITED)
            .map(|id| json!({ "pageId": id, "values": values }))
            .collect();
        if !rows.is_empty() {
            let changes: RowChanges = serde_json::from_value(json!({ "rows": rows }))?;
            self.change_rows(runner, source_id, changes).await?;
        }
        Ok(())
    }

    /// The page that it is about, which is the row if there is one.
    fn subject(automation: &Automation, occasion: &Occasion) -> String {
        occasion.row.map_or_else(|| automation.page_id.clone(), |row| row.to_string())
    }

    async fn fill_in(&self, runner: &str, automation: &Automation, occasion: &Occasion, text: &str) -> Result<String> {
        if !text.contains('{') {
            return Ok(text.to_owned());
        }
        let title = sqlx::query_scalar!("SELECT title FROM memo_page WHERE id = ?", Self::subject(automation, occasion));
        let title = title.fetch_optional(&self.database).await?.unwrap_or_default();
        let actor = sqlx::query_scalar!("SELECT name FROM user WHERE id = ?", occasion.actor);
        let actor = actor.fetch_optional(&self.database).await?.unwrap_or_default();
        let today = self.calendar(runner, None).await?.today().to_string();
        Ok(fill(text, &title, &actor, &today))
    }

    async fn tell_people(&self, runner: &str, automation: &Automation, occasion: &Occasion, to: &[Addressee], text: &str) -> Result<()> {
        let page_id = Self::subject(automation, occasion);
        let owner_id = self.open(runner, &page_id, Role::Viewer).await?.space.user_id;
        let text = self.fill_in(runner, automation, occasion, text).await?;
        let mut connection = self.database.acquire().await?;
        let values = match occasion.row {
            Some(_) => crate::memo::source::values_of(&mut connection, &[&page_id]).await?.remove(&page_id),
            None => None,
        };
        let mut wanted = HashSet::new();
        for one in to {
            match one {
                Addressee::Owner => drop(wanted.insert(automation.created_by.clone())),
                Addressee::Actor => wanted.extend(occasion.actor.clone()),
                Addressee::User(id) => drop(wanted.insert(id.clone())),
                Addressee::Property(id) => {
                    if let Some(Value::Person(ids)) = values.as_ref().and_then(|values| values.get(id)) {
                        wanted.extend(ids.iter().cloned());
                    }
                }
            }
        }
        let members = members_of(&mut connection, &page_id).await?;
        wanted.retain(|id| *id == owner_id || members.contains(id));
        let mut told = Vec::with_capacity(wanted.len());
        for user_id in wanted {
            let new = NewNotification {
                user_id: &user_id,
                kind: Kind::Automation,
                actor_id: occasion.actor.as_deref(),
                page_id: Some(&page_id),
                schedule_id: None,
                data: json!({ "automationId": automation.id, "name": automation.name, "text": text }),
            };
            let id = new.insert(&mut connection).await?;
            told.push((user_id, id));
        }
        drop(connection);
        self.tell_of(&told);
        Ok(())
    }

    async fn tell_webhook(&self, automation: &Automation, occasion: &Occasion, webhook_id: Uuid) -> Result<()> {
        let page_id = Self::subject(automation, occasion);
        let mut connection = self.database.acquire().await?;
        let title = sqlx::query_scalar!("SELECT title FROM memo_page WHERE id = ?", page_id)
            .fetch_optional(&mut *connection)
            .await?;
        let values = crate::memo::source::values_of(&mut connection, &[&page_id]).await?.remove(&page_id);
        let details = json!({
            "automation": { "id": automation.id, "name": automation.name },
            "page": { "id": page_id, "title": title, "values": values.unwrap_or_default() },
        });
        webhook::call(&mut connection, &webhook_id.to_string(), &automation.created_by, &page_id, details).await?;
        drop(connection);
        self.courier.call(&automation.created_by);
        Ok(())
    }

    /// Runs an automation that nobody has asked for, with the rights of whoever has written it. One that cannot do its work
    /// stops, and is told apart by a `false`.
    pub(super) async fn run(&self, automation: &Automation, occasion: &Occasion) -> Result<bool> {
        let runner = &*automation.created_by;
        let work = async {
            self.open(runner, &automation.page_id, Role::ContentEditor).await?;
            self.carry_out(runner, automation, occasion).await
        };
        match as_automation(&automation.name, work).await {
            Err(error) if error.is_lasting() => self.stop(automation, error.describe()).await.map(|()| false),
            result => result.map(|_| true),
        }
    }

    pub(super) async fn stop(&self, automation: &Automation, error: Json5) -> Result<()> {
        let failure = Failure {
            at: Timestamp::now(),
            error,
        };
        let mut connection = self.database.acquire().await?;
        let stopped = sqlx::query!(
            "UPDATE memo_automation SET is_active = FALSE, next_at = NULL, failure = ? WHERE id = ? AND is_active",
            Json(&failure),
            automation.id
        );
        if stopped.execute(&mut *connection).await?.rows_affected() == 0 {
            return Ok(());
        }
        let new = NewNotification {
            user_id: &automation.created_by,
            kind: Kind::Automation,
            actor_id: None,
            page_id: Some(&automation.page_id),
            schedule_id: None,
            data: json!({ "automationId": automation.id, "name": automation.name, "failure": failure.error }),
        };
        let id = new.insert(&mut connection).await?;
        drop(connection);
        self.tell_of(&[(automation.created_by.clone(), id)]);
        Ok(())
    }

    /// Runs those whose time has come, and tells when the next one does.
    pub(in crate::memo) async fn run_due(&self) -> Result<Option<Timestamp>> {
        let now = Timestamp::now();
        let due = select_automations!("WHERE automation.next_at <= ? ORDER BY automation.next_at LIMIT ?", now, AT_ONCE);
        for automation in due.fetch_all(&self.database).await? {
            // Two servers may be there while one takes over from the other, and only one of them finds it as it was.
            let taken = sqlx::query!(
                "UPDATE memo_automation SET next_at = ?, last_run_at = ? WHERE id = ? AND next_at = ?",
                automation.cause.next_at(now),
                now,
                automation.id,
                automation.next_at
            );
            let is_alive = sqlx::query_scalar!(
                r#"SELECT page.trashed_at IS NULL AND source.trashed_at IS NULL AS "is_alive!: bool"
                   FROM memo_page AS page JOIN memo_source AS source ON source.id = ? WHERE page.id = ?"#,
                automation.source_id,
                automation.page_id
            );
            let is_alive = is_alive.fetch_optional(&self.database).await?.unwrap_or_default();
            if taken.execute(&self.database).await?.rows_affected() == 0 || !is_alive {
                continue;
            }
            let memo = self.clone();
            self.background.spawn("memo-automation", async move {
                if let Err(error) = memo.run(&automation, &Occasion::default()).await {
                    tracing::error!(%error, automation_id = %automation.id, "an automation did not get through");
                }
            });
        }
        let next = sqlx::query_scalar!(r#"SELECT MIN(next_at) AS "next_at: Timestamp" FROM memo_automation WHERE next_at IS NOT NULL"#);
        Ok(next.fetch_one(&self.database).await?)
    }
}

/// Whether an automation wants to hear of a row at all, before anybody looks at it.
pub(super) fn wants(cause: &Cause, is_new: bool, changed: &[Uuid]) -> bool {
    let Cause::Rows { on, property_ids, .. } = cause else {
        return false;
    };
    if is_new {
        on.contains(&super::RowEvent::Added)
    } else {
        let counts = |id: &Uuid| property_ids.is_empty() || property_ids.contains(id);
        on.contains(&super::RowEvent::Edited) && changed.iter().any(counts)
    }
}

pub(super) fn read_id(id: &str) -> Option<Uuid> {
    Uuid::from_str(id).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_what_a_text_leaves_open() {
        let filled = |text: &str| fill(text, "우유 {actor}", "나래", "2027-02-03");
        assert_eq!(filled("{title} 완료, {actor}"), "우유 {actor} 완료, 나래");
        assert_eq!(filled("{today} {없는 것} {"), "2027-02-03 {없는 것} {");
    }

    #[test]
    fn only_wants_what_it_waits_for() {
        let (status, note) = (Uuid::new_v4(), Uuid::new_v4());
        let cause = |cause: Json5| serde_json::from_value::<Cause>(cause).unwrap();
        let edited = cause(json!({ "type": "rows", "on": ["edited"], "propertyIds": [status] }));
        assert!(wants(&edited, false, &[note, status]));
        assert!(!wants(&edited, false, &[note]));
        assert!(!wants(&edited, true, &[status]), "a new row is not a changed one");
        assert!(wants(&cause(json!({ "type": "rows", "on": ["added"] })), true, &[]));
        assert!(!wants(&Cause::Button, true, &[]));
    }
}
