use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlExecutor, types::Json};
use uuid::Uuid;

use super::Calendar;
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

/// The colors that the calendar offers, named after the classes that show them.
const COLORS: [&str; 9] = [
    "bg-red-500",
    "bg-orange-500",
    "bg-amber-500",
    "bg-green-500",
    "bg-emerald-500",
    "bg-blue-500",
    "bg-indigo-500",
    "bg-purple-500",
    "bg-pink-500",
];
const HEX_COLOR_DIGITS: usize = 6;

/// Where events are: in a group, or in none, which requests write as `none`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum GroupChoice {
    None,
    Group(String),
}

impl From<String> for GroupChoice {
    fn from(text: String) -> Self {
        if text == "none" { Self::None } else { Self::Group(text) }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub color: String,
    pub sort_order: i32,
    pub is_visible: bool,
    pub event_count: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedGroup {
    id: String,
    user_id: String,
    name: String,
    color: String,
    sort_order: i32,
    is_visible: bool,
}

#[derive(Deserialize, Validate)]
pub struct NewGroup {
    #[garde(length(chars, min = 1, max = 255))]
    name: String,
    #[garde(custom(is_known_color))]
    color: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct GroupChanges {
    #[garde(inner(length(chars, min = 1, max = 255)))]
    name: Option<String>,
    #[garde(inner(length(chars, min = 1, max = 50)))]
    color: Option<String>,
    sort_order: Option<i32>,
    is_visible: Option<bool>,
}

macro_rules! select_groups {
    ($condition:literal, $($argument:expr),+ $(,)?) => {
        sqlx::query_as!(
            Group,
            r#"SELECT id AS "id!", user_id AS "user_id!", name AS "name!", color AS "color!", sort_order AS "sort_order!",
                      is_visible AS "is_visible!: bool", created_at AS "created_at!", updated_at AS "updated_at!",
                      (SELECT COUNT(*) FROM calendar_event WHERE calendar_event.group_id = calendar_group.id) AS "event_count!"
               FROM calendar_group WHERE "# + $condition,
            $($argument),+
        )
    };
}

/// All groups of a user in their new order.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct GroupOrder {
    group_ids: Vec<String>,
}

/// Accepts the colors of the calendar, and those of the pages of the hub until they are gone.
fn is_color(text: &str) -> bool {
    let is_hex = |digits: &str| digits.len() == HEX_COLOR_DIGITS && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    COLORS.contains(&text) || text.strip_prefix('#').is_some_and(is_hex)
}

fn is_known_color(text: &str, (): &()) -> garde::Result {
    if is_color(text) { Ok(()) } else { Err(Reason::InvalidValue.into()) }
}

/// Finds a group of a user. The database ignores case, so the returned id is the one to compare with others.
pub(super) async fn find_group(database: impl MySqlExecutor<'_>, user_id: &str, id: &str) -> Result<String> {
    sqlx::query_scalar!("SELECT id FROM calendar_group WHERE id = ? AND user_id = ?", id, user_id)
        .fetch_optional(database)
        .await?
        .ok_or(AppError::CalendarGroupNotFound)
}

async fn describe_group(database: impl MySqlExecutor<'_>, user_id: &str, id: &str) -> Result<Group> {
    select_groups!("id = ? AND user_id = ?", id, user_id)
        .fetch_optional(database)
        .await?
        .ok_or(AppError::CalendarGroupNotFound)
}

impl Calendar {
    pub async fn groups(&self, user_id: &str) -> sqlx::Result<Vec<Group>> {
        select_groups!("user_id = ? ORDER BY sort_order, id", user_id)
            .fetch_all(&self.database)
            .await
    }

    /// Creates a group that comes after all others.
    pub async fn create_group(&self, user_id: String, NewGroup { name, color }: NewGroup) -> Result<CreatedGroup> {
        let id = Uuid::new_v4().to_string();
        let mut calendar = self.begin_change(&user_id).await?;
        let last = sqlx::query_scalar!("SELECT MAX(sort_order) FROM calendar_group WHERE user_id = ?", user_id)
            .fetch_one(calendar.connection())
            .await?;
        let sort_order = last.map_or(0, |last| last.saturating_add(1));
        sqlx::query!(
            "INSERT INTO calendar_group (id, user_id, name, color, sort_order) VALUES (?, ?, ?, ?, ?)",
            id,
            user_id,
            name,
            color,
            sort_order
        )
        .execute(calendar.connection())
        .await?;
        calendar.finish().await?;
        Ok(CreatedGroup {
            id,
            user_id,
            name,
            color,
            sort_order,
            is_visible: true,
        })
    }

    /// Changes a group. Clients send back the color that they were given, so a group keeps the one it has, whatever that is.
    pub async fn change_group(&self, user_id: &str, id: &str, changes: GroupChanges) -> Result<Group> {
        let mut calendar = self.begin_change(user_id).await?;
        let current = describe_group(calendar.connection(), user_id, id).await?;
        if changes
            .color
            .as_ref()
            .is_some_and(|color| *color != current.color && !is_color(color))
        {
            return Err(AppError::invalid_field("color", Reason::InvalidValue));
        }
        sqlx::query!(
            "
            UPDATE calendar_group
            SET name = COALESCE(?, name), color = COALESCE(?, color), sort_order = COALESCE(?, sort_order),
                is_visible = COALESCE(?, is_visible), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.name,
            changes.color,
            changes.sort_order,
            changes.is_visible,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(calendar.connection())
        .await?;
        let group = describe_group(calendar.connection(), user_id, id).await?;
        calendar.finish().await?;
        Ok(group)
    }

    /// Changes the order of groups. All groups of the user must be named exactly once.
    pub async fn reorder_groups(&self, user_id: &str, GroupOrder { group_ids }: GroupOrder) -> Result<()> {
        let mut calendar = self.begin_change(user_id).await?;
        let mut owned = sqlx::query_scalar!("SELECT id FROM calendar_group WHERE user_id = ?", user_id)
            .fetch_all(calendar.connection())
            .await?;
        if group_ids.iter().any(|id| !owned.contains(id)) {
            return Err(AppError::CalendarGroupNotFound);
        }
        let mut requested = group_ids.clone();
        owned.sort_unstable();
        requested.sort_unstable();
        if owned != requested {
            return Err(AppError::invalid_field("groupIds", Reason::InvalidValue));
        }
        sqlx::query!(
            "
            UPDATE calendar_group
            JOIN JSON_TABLE(?, '$[*]' COLUMNS (position FOR ORDINALITY, id VARCHAR(36) COLLATE utf8mb4_bin PATH '$')) requested
                ON requested.id = calendar_group.id
            SET calendar_group.sort_order = requested.position - 1, calendar_group.updated_at = ?
            WHERE calendar_group.user_id = ? AND calendar_group.sort_order <> requested.position - 1
            ",
            Json(group_ids) as _,
            Timestamp::now(),
            user_id
        )
        .execute(calendar.connection())
        .await?;
        calendar.finish().await?;
        Ok(())
    }

    /// Deletes a group. Its events have to be moved somewhere, unless there are none.
    pub async fn delete_group(&self, user_id: &str, id: &str, move_to: Option<GroupChoice>) -> Result<()> {
        let mut calendar = self.begin_change(user_id).await?;
        let group = describe_group(calendar.connection(), user_id, id).await?;
        match move_to {
            Some(GroupChoice::Group(target)) => {
                let target = calendar.find_group(&target).await?;
                if target == group.id {
                    return Err(AppError::invalid_field("moveTo", Reason::InvalidValue));
                }
                calendar.move_events(&group.id, Some(&target)).await?;
            }
            Some(GroupChoice::None) => calendar.move_events(&group.id, None).await?,
            None if group.event_count > 0 => return Err(AppError::CalendarGroupHasEvents),
            None => {}
        }
        sqlx::query!("DELETE FROM calendar_group WHERE id = ? AND user_id = ?", group.id, user_id)
            .execute(calendar.connection())
            .await?;
        calendar.finish().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_colors_of_the_calendar_and_of_the_hub() {
        for color in COLORS.into_iter().chain(["#3b82f6", "#ABCDEF"]) {
            assert!(is_color(color), "{color}");
        }
        for color in [
            "",
            "red",
            "bg-slate-400",
            "bg-red-500 ",
            "#fff",
            "#3b82f",
            "#3b82f6f",
            "#3b82fg",
            "3b82f6",
            "#가나",
        ] {
            assert!(!is_color(color), "{color}");
        }
    }

    #[test]
    fn tells_no_group_from_the_name_of_one() {
        assert_eq!(GroupChoice::from("none".to_owned()), GroupChoice::None);
        assert_eq!(GroupChoice::from("None".to_owned()), GroupChoice::Group("None".to_owned()));
    }
}
