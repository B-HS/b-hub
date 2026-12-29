//! Who has done what with a page, and with which program.

use std::sync::Arc;

use chrono::TimeDelta;
use serde::Serialize;
use serde_json::Value;
use sqlx::{MySqlConnection, types::Json};
use tokio::task_local;

use super::webhook;
use crate::time::Timestamp;

/// Doing the same again within this time only makes the entry longer.
const SAME_WORK: TimeDelta = TimeDelta::minutes(10);
const MAX_NAME_CHARS: usize = 100;

task_local! {
    /// The program that a request comes from, if it is not one of the user's own devices.
    static PROGRAM: Option<Arc<str>>;
    /// What an automation is called that does something by itself.
    static AUTOMATION: Arc<str>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum ActivityKind {
    Created,
    Edited,
    Renamed,
    Moved,
    Trashed,
    Restored,
    Archived,
    Unarchived,
    /// Nobody but the devices of the user can read it from then on.
    Locked,
    Unlocked,
    VersionRestored,
    /// Something in the properties of a row.
    ValuesChanged,
    Published,
    Unpublished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Source {
    /// The user, on one of their devices.
    App,
    /// A program with a token of the user.
    Token,
    /// Something that the user has told the hub to do whenever its time has come.
    Automation,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub kind: ActivityKind,
    pub source: Source,
    /// What the user has called the token of the program, or the automation.
    pub token_name: Option<String>,
    pub user_name: Option<String>,
    /// What it was before and after.
    pub details: Option<Json<Value>>,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

/// Does something for a program with a token, so that everything that comes of it carries the name of the token.
pub async fn as_program<T>(name: Option<&str>, work: impl Future<Output = T>) -> T {
    let name = name.map(|name| name.chars().take(MAX_NAME_CHARS).collect::<String>().into());
    PROGRAM.scope(name, work).await
}

/// Does what an automation does, which does not set off any others.
pub async fn as_automation<T>(name: &str, work: impl Future<Output = T>) -> T {
    AUTOMATION.scope(name.into(), work).await
}

pub fn is_automated() -> bool {
    AUTOMATION.try_with(|_| ()).is_ok()
}

/// Notes that a user has done something.
pub async fn note(
    connection: &mut MySqlConnection,
    user_id: &str,
    page_id: &str,
    kind: ActivityKind,
    details: Option<Value>,
) -> sqlx::Result<()> {
    let automation = AUTOMATION.try_with(Clone::clone).ok();
    let source = if automation.is_some() { Some(Source::Automation) } else { None };
    let program = automation.or_else(|| PROGRAM.try_with(Clone::clone).ok().flatten());
    let source = source.unwrap_or(if program.is_some() { Source::Token } else { Source::App });
    webhook::queue(connection, page_id, kind, source, program.as_deref()).await?;
    let now = Timestamp::now();
    let last = sqlx::query!(
        r#"SELECT id, user_id, source AS "source: Source", token_name, kind AS "kind: String", ended_at, details AS "details: Json<Value>"
           FROM memo_activity WHERE page_id = ? ORDER BY id DESC LIMIT 1"#,
        page_id
    )
    .fetch_optional(&mut *connection)
    .await?;
    let same = last.filter(|last| {
        last.user_id.as_deref() == Some(user_id)
            && last.source == source
            && last.token_name.as_deref() == program.as_deref()
            && is_same_kind(&last.kind, kind)
            && now - last.ended_at < SAME_WORK
    });
    if let Some(same) = same {
        // It still began where the first of them did.
        let details = details.map(|details| {
            Json(match &same.details {
                Some(Json(known)) => together(known, details),
                None => details,
            })
        });
        sqlx::query!(
            "UPDATE memo_activity SET ended_at = ?, details = ? WHERE id = ?",
            now,
            details,
            same.id
        )
        .execute(connection)
        .await?;
        return Ok(());
    }
    sqlx::query!(
        "INSERT INTO memo_activity (page_id, user_id, source, token_name, kind, details, started_at, ended_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        page_id,
        user_id,
        source,
        program.as_deref(),
        kind,
        details.map(Json),
        now,
        now
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Puts what was before and after two changes together into one.
fn together(known: &Value, mut details: Value) -> Value {
    for (side, is_first) in [("from", true), ("to", false)] {
        match (known.get(side), details.get_mut(side)) {
            // Each property has a value of its own on both sides.
            (Some(Value::Object(known)), Some(Value::Object(new))) => {
                for (name, value) in known {
                    if is_first || !new.contains_key(name) {
                        new.insert(name.clone(), value.clone());
                    }
                }
            }
            (Some(known), Some(new)) if is_first => *new = known.clone(),
            _ => {}
        }
    }
    details
}

/// The names of kinds that a later version has added are not known here.
fn is_same_kind(name: &str, kind: ActivityKind) -> bool {
    serde_json::to_value(kind).is_ok_and(|kind| kind == name)
}
