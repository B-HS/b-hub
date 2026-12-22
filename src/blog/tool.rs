use sqlx::types::Json;

use super::{
    Blog,
    site::{ICONS, Section},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// The distance between the positions of neighbors, which leaves room to insert something by hand.
const STEP: i32 = 10;
const MAX_SLUG_LENGTH: usize = 50;
const MAX_LABEL_CHARS: usize = 100;
const MAX_ADDRESS_CHARS: usize = 500;

/// A link on the blog as administrators see it.
pub struct ToolRow {
    pub id: i32,
    pub slug: String,
    pub section: String,
    pub label: String,
    pub href: String,
    pub icon: String,
    pub sort_order: i32,
    pub is_hide: bool,
}

pub struct ToolContent {
    slug: String,
    section: Section,
    label: String,
    href: String,
    icon: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

impl ToolContent {
    pub const ICONS: &'static [&'static str] = &ICONS;
    pub const SECTIONS: [&'static str; 2] = ["about", "tools"];

    /// Checks what an administrator has entered.
    pub fn new(slug: &str, section: &str, label: &str, href: &str, icon: &str) -> Option<Self> {
        let section: Section = section.parse().ok()?;
        let is_slug = |char: char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '-';
        let is_valid = (1..=MAX_SLUG_LENGTH).contains(&slug.len())
            && slug.chars().all(is_slug)
            && (1..=MAX_LABEL_CHARS).contains(&label.chars().count())
            && href.chars().count() <= MAX_ADDRESS_CHARS
            && section.accepts(href)
            && ICONS.contains(&icon);
        is_valid.then(|| Self {
            slug: slug.to_owned(),
            section,
            label: label.to_owned(),
            href: href.to_owned(),
            icon: icon.to_owned(),
        })
    }
}

fn conflict(error: sqlx::Error) -> AppError {
    match &error {
        sqlx::Error::Database(cause) if cause.is_unique_violation() => AppError::BlogSiteLinkConflict,
        _ => error.into(),
    }
}

impl Blog {
    pub async fn tool_rows(&self) -> sqlx::Result<Vec<ToolRow>> {
        sqlx::query_as!(
            ToolRow,
            r#"
            SELECT id, slug, section, label, href, icon, sort_order, is_hide AS "is_hide: bool"
            FROM site_tools
            ORDER BY section, sort_order, id
            "#
        )
        .fetch_all(&self.database)
        .await
    }

    pub async fn tool_row(&self, id: i32) -> Result<ToolRow> {
        sqlx::query_as!(
            ToolRow,
            r#"
            SELECT id, slug, section, label, href, icon, sort_order, is_hide AS "is_hide: bool"
            FROM site_tools
            WHERE id = ?
            "#,
            id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::NotFound)
    }

    /// Adds a link to the end of its section.
    pub async fn create_tool(&self, tool: &ToolContent) -> Result<()> {
        let now = Timestamp::now();
        sqlx::query!(
            "
            INSERT INTO site_tools (slug, section, label, href, icon, sort_order, created_at, updated_at)
            SELECT ?, ?, ?, ?, ?, COALESCE(MAX(sort_order), 0) + ?, ?, ? FROM site_tools WHERE section = ?
            ",
            tool.slug,
            tool.section.name(),
            tool.label,
            tool.href,
            tool.icon,
            STEP,
            now,
            now,
            tool.section.name()
        )
        .execute(&self.database)
        .await
        .map_err(conflict)?;
        Ok(())
    }

    pub async fn update_tool(&self, id: i32, tool: &ToolContent) -> Result<()> {
        let updated = sqlx::query!(
            "UPDATE site_tools SET slug = ?, section = ?, label = ?, href = ?, icon = ?, updated_at = ? WHERE id = ?",
            tool.slug,
            tool.section.name(),
            tool.label,
            tool.href,
            tool.icon,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await
        .map_err(conflict)?;
        if updated.rows_affected() == 0 {
            return Err(AppError::NotFound);
        }
        Ok(())
    }

    pub async fn toggle_tool(&self, id: i32) -> Result<()> {
        sqlx::query!(
            "UPDATE site_tools SET is_hide = NOT is_hide, updated_at = ? WHERE id = ?",
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    pub async fn delete_tool(&self, id: i32) -> Result<()> {
        sqlx::query!("DELETE FROM site_tools WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Swaps a link with its neighbor and numbers the section anew.
    pub async fn move_tool(&self, id: i32, direction: Direction) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        let mut ids = sqlx::query_scalar!(
            "
            SELECT id FROM site_tools
            WHERE section = (SELECT section FROM (SELECT section FROM site_tools WHERE id = ?) AS moved)
            ORDER BY sort_order, id
            FOR UPDATE
            ",
            id
        )
        .fetch_all(&mut *transaction)
        .await?;
        let Some(position) = ids.iter().position(|other| *other == id) else {
            return Ok(());
        };
        let neighbor = match direction {
            Direction::Up => position.checked_sub(1),
            Direction::Down => Some(position + 1).filter(|next| *next < ids.len()),
        };
        let Some(neighbor) = neighbor else {
            return Ok(());
        };
        ids.swap(position, neighbor);
        sqlx::query!(
            "
            UPDATE site_tools tool
            JOIN JSON_TABLE(?, '$[*]' COLUMNS (position FOR ORDINALITY, id INT PATH '$')) wanted ON wanted.id = tool.id
            SET tool.sort_order = wanted.position * ?, tool.updated_at = ?
            WHERE tool.sort_order <> wanted.position * ?
            ",
            Json(ids) as _,
            STEP,
            Timestamp::now(),
            STEP
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_what_was_entered() {
        let is_valid = |slug, section, href| ToolContent::new(slug, section, "메일", href, "mail").is_some();
        assert!(is_valid("my-tool", "tools", "https://example.test"));
        assert!(is_valid("me", "about", "mailto:me@example.test"));
        assert!(!is_valid("me", "tools", "mailto:me@example.test"));
        assert!(!is_valid("Me", "tools", "https://example.test"));
        assert!(!is_valid("", "tools", "https://example.test"));
        assert!(!is_valid("me", "other", "https://example.test"));
        assert!(ToolContent::new("me", "tools", "메일", "https://example.test", "nothing").is_none());
    }
}
