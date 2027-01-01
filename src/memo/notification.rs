//! What a user has to know of, in one list for all of their devices.

use std::collections::HashSet;

use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{MySqlConnection, types::Json};

use super::{
    Memo,
    access::{Person, roles},
    page::Icon,
};
use crate::{error::Result, time::Timestamp};

const MAX_LIMIT: u32 = 100;
/// What is older goes when something new comes.
const KEPT: TimeDelta = TimeDelta::days(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    Reminder,
    Mention,
    Comment,
    Reply,
    Reaction,
    Invite,
    AccessRequest,
    Suggestion,
    Assigned,
    Automation,
    /// A webhook was turned off, because nothing has arrived there for days.
    Webhook,
    Transfer,
}

/// What of a page a user wants to hear of. Without a choice, owners hear of everything and others of what has to do with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Notify {
    None,
    Mentions,
    /// Also what is said where the user has said something.
    Replies,
    All,
}

pub struct NewNotification<'a> {
    pub user_id: &'a str,
    pub kind: Kind,
    /// Who has caused it, unless it was the hub itself.
    pub actor_id: Option<&'a str>,
    pub page_id: Option<&'a str>,
    pub schedule_id: Option<&'a str>,
    pub data: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub id: u64,
    pub kind: Kind,
    pub page_id: Option<String>,
    pub page_title: Option<String>,
    page_icon: Option<Json<Icon>>,
    pub schedule_id: Option<String>,
    actor: Option<Json<Person>>,
    pub data: Option<Json<Value>>,
    pub read_at: Option<Timestamp>,
    archived_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationList {
    items: Vec<Notification>,
    next_cursor: Option<String>,
    unread_count: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shelf {
    /// Everything that nobody has put away.
    #[default]
    Inbox,
    Unread,
    Archived,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NotificationQuery {
    #[serde(default)]
    state: Shelf,
    /// The last one that the client has.
    cursor: Option<u64>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

/// Some notifications, or all that are there.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct NotificationSelection {
    #[garde(inner(length(max = 500)))]
    #[serde(default)]
    ids: Option<Vec<u64>>,
    /// `false` takes it back.
    #[serde(default = "super::yes")]
    value: bool,
}

impl NewNotification<'_> {
    pub async fn insert(self, connection: &mut MySqlConnection) -> sqlx::Result<u64> {
        let now = Timestamp::now();
        sqlx::query!(
            "DELETE FROM memo_notification WHERE user_id = ? AND created_at < ? LIMIT 100",
            self.user_id,
            now - KEPT
        )
        .execute(&mut *connection)
        .await?;
        let inserted = sqlx::query!(
            "INSERT INTO memo_notification (user_id, kind, actor_id, page_id, schedule_id, data, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            self.user_id,
            self.kind,
            self.actor_id,
            self.page_id,
            self.schedule_id,
            Json(self.data),
            now
        );
        Ok(inserted.execute(connection).await?.last_insert_id())
    }
}

impl Notification {
    /// Who has caused it, unless it was the hub itself or somebody who is gone.
    pub fn actor_name(&self) -> Option<&str> {
        self.actor.as_ref().map(|actor| &*actor.name)
    }

    #[cfg(test)]
    pub fn for_test(kind: Kind, data: Value) -> Self {
        Self {
            id: 1,
            kind,
            page_id: Some("page".to_owned()),
            page_title: None,
            page_icon: None,
            schedule_id: None,
            actor: Some(Json(Person {
                id: "one".to_owned(),
                name: "하나".to_owned(),
                image: None,
            })),
            data: Some(Json(data)),
            read_at: None,
            archived_at: None,
            created_at: Timestamp::now(),
        }
    }
}

macro_rules! select_notifications {
    ($condition:literal, $($argument:expr),* $(,)?) => {
        sqlx::query_as!(
            Notification,
            r#"SELECT notification.id, notification.kind AS "kind: Kind", notification.page_id, page.title AS "page_title?",
                      page.icon AS "page_icon: Json<Icon>", notification.schedule_id, notification.data AS "data: Json<Value>",
                      IF(actor.id IS NULL, NULL, JSON_OBJECT('id', actor.id, 'name', actor.name, 'image', actor.image)) AS "actor?: Json<Person>",
                      notification.read_at, notification.archived_at, notification.created_at
               FROM memo_notification AS notification LEFT JOIN memo_page AS page ON page.id = notification.page_id
                    LEFT JOIN user AS actor ON actor.id = notification.actor_id "# + $condition,
            $($argument),*
        )
    };
}

impl Memo {
    pub async fn notifications(&self, user_id: &str, query: &NotificationQuery) -> Result<NotificationList> {
        let limit = query.limit.unwrap_or(MAX_LIMIT);
        let items = select_notifications!(
            "WHERE notification.user_id = ? AND (? IS NULL OR notification.id < ?)
               AND (notification.archived_at IS NOT NULL) = ? AND (? = FALSE OR notification.read_at IS NULL)
             ORDER BY notification.id DESC LIMIT ?",
            user_id,
            query.cursor,
            query.cursor,
            query.state == Shelf::Archived,
            query.state == Shelf::Unread,
            limit + 1
        );
        let mut items = items.fetch_all(&self.database).await?;
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        self.hide_titles(user_id, &mut items).await?;
        Ok(NotificationList {
            next_cursor: items.last().filter(|_| has_more).map(|last| last.id.to_string()),
            items,
            unread_count: self.unread(user_id).await?,
        })
    }

    /// Takes away what the pages are called that the user may not see anymore.
    async fn hide_titles(&self, user_id: &str, items: &mut [Notification]) -> Result<()> {
        let ids: Vec<_> = items.iter().filter_map(|item| item.page_id.as_deref()).collect();
        let mut connection = self.database.acquire().await?;
        let own = sqlx::query_scalar!(
            "SELECT page.id FROM memo_page AS page JOIN memo_space AS space ON space.id = page.space_id
             JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named ON named.id = page.id WHERE space.user_id = ?",
            Json(&ids),
            user_id
        );
        let mut visible: HashSet<_> = own.fetch_all(&mut *connection).await?.into_iter().collect();
        let others: Vec<_> = ids.into_iter().filter(|id| !visible.contains(*id)).collect();
        visible.extend(roles(&mut connection, user_id, &others).await?.into_keys());
        for item in items
            .iter_mut()
            .filter(|item| item.page_id.as_ref().is_some_and(|id| !visible.contains(id)))
        {
            (item.page_title, item.page_icon) = (None, None);
        }
        Ok(())
    }

    pub async fn unread(&self, user_id: &str) -> Result<i64> {
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_notification WHERE user_id = ? AND archived_at IS NULL AND read_at IS NULL",
            user_id
        );
        Ok(count.fetch_one(&self.database).await?)
    }

    pub async fn notification(&self, user_id: &str, id: u64) -> Result<Option<Notification>> {
        let notification = select_notifications!("WHERE notification.id = ? AND notification.user_id = ?", id, user_id);
        Ok(notification.fetch_optional(&self.database).await?)
    }

    /// Notes that the user has seen some of them. Returns how many are left.
    pub async fn read_notifications(&self, user_id: &str, selection: &NotificationSelection) -> Result<i64> {
        let now = selection.value.then(Timestamp::now);
        sqlx::query!(
            "UPDATE memo_notification SET read_at = ? WHERE user_id = ? AND archived_at IS NULL AND (read_at IS NULL) = ?
               AND (? IS NULL OR id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id bigint unsigned PATH '$')) AS chosen))",
            now,
            user_id,
            selection.value,
            selection.ids.as_ref().map(Json),
            selection.ids.as_ref().map(Json)
        )
        .execute(&self.database)
        .await?;
        self.left(user_id).await
    }

    /// Puts some of them away. What is put away counts as seen.
    pub async fn archive_notifications(&self, user_id: &str, selection: &NotificationSelection) -> Result<i64> {
        let now = Timestamp::now();
        sqlx::query!(
            "UPDATE memo_notification SET archived_at = ?, read_at = COALESCE(read_at, ?) WHERE user_id = ? AND (archived_at IS NULL) = ?
               AND (? IS NULL OR id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id bigint unsigned PATH '$')) AS chosen))",
            selection.value.then_some(now),
            now,
            user_id,
            selection.value,
            selection.ids.as_ref().map(Json),
            selection.ids.as_ref().map(Json)
        )
        .execute(&self.database)
        .await?;
        self.left(user_id).await
    }

    async fn left(&self, user_id: &str) -> Result<i64> {
        self.live.notified(user_id, None);
        self.unread(user_id).await
    }
}
