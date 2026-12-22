use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::Calendar;
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub color: String,
    pub sort_order: i32,
    pub is_visible: bool,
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
    #[garde(length(chars, min = 1, max = 50))]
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

impl Calendar {
    pub async fn groups(&self, user_id: &str) -> sqlx::Result<Vec<Group>> {
        sqlx::query_as!(
            Group,
            r#"
            SELECT id, user_id, name, color, sort_order, is_visible AS "is_visible: bool", created_at, updated_at
            FROM calendar_group
            WHERE user_id = ?
            ORDER BY sort_order, id
            "#,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn create_group(&self, user_id: String, NewGroup { name, color }: NewGroup) -> sqlx::Result<CreatedGroup> {
        let id = Uuid::new_v4().to_string();
        sqlx::query!(
            "INSERT INTO calendar_group (id, user_id, name, color) VALUES (?, ?, ?, ?)",
            id,
            user_id,
            name,
            color
        )
        .execute(&self.database)
        .await?;
        Ok(CreatedGroup {
            id,
            user_id,
            name,
            color,
            sort_order: 0,
            is_visible: true,
        })
    }

    pub async fn change_group(&self, user_id: &str, id: &str, changes: GroupChanges) -> Result<Group> {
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
        .execute(&self.database)
        .await?;
        sqlx::query_as!(
            Group,
            r#"
            SELECT id, user_id, name, color, sort_order, is_visible AS "is_visible: bool", created_at, updated_at
            FROM calendar_group
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::CalendarGroupNotFound)
    }

    /// Deletes a group, unless events are still in it.
    pub async fn delete_group(&self, user_id: &str, id: &str) -> Result<()> {
        let has_events = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (SELECT 1 FROM calendar_event WHERE group_id = calendar_group.id) AS "has_events!: bool"
            FROM calendar_group
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::CalendarGroupNotFound)?;
        if has_events {
            return Err(AppError::CalendarGroupHasEvents);
        }
        sqlx::query!("DELETE FROM calendar_group WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        Ok(())
    }
}
