use serde::Serialize;
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Memo,
    access::{Role, roles},
    page::Icon,
};
use crate::error::Result;

/// How many places are listed that point to a page.
const MAX_BACKLINKS: u32 = 200;

/// A place that points to a page.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backlink {
    page_id: String,
    title: String,
    icon: Option<Json<Icon>>,
    block_id: Option<String>,
    /// What is written around the link.
    text: String,
}

impl Memo {
    /// Lists the places that point to a page, those on pages that were edited last first. Links in the trash do not count.
    pub async fn backlinks(&self, user_id: &str, page_id: Uuid) -> Result<Vec<Backlink>> {
        let opened = self.open(user_id, &page_id.to_string(), Role::Viewer).await?;
        let mut connection = self.database.acquire().await?;
        let links = sqlx::query_as!(
            Backlink,
            r#"
            SELECT page.id AS page_id, page.title, page.icon AS "icon: Json<Icon>", link.block_id, COALESCE(block.text, '') AS "text!"
            FROM memo_link AS link
            JOIN memo_page AS page ON page.id = link.page_id
            LEFT JOIN memo_block AS block ON block.page_id = link.page_id AND block.id = link.block_id
            WHERE link.target_page_id = ? AND page.space_id = ? AND page.trashed_at IS NULL AND page.id <> link.target_page_id
            ORDER BY page.updated_at DESC, page.id, block.position, link.id LIMIT ?
            "#,
            page_id.to_string(),
            opened.space.id,
            MAX_BACKLINKS
        );
        let mut links = links.fetch_all(&mut *connection).await?;
        if !opened.is_own() {
            let ids: Vec<_> = links.iter().map(|link| &*link.page_id).collect();
            let visible = roles(&mut connection, user_id, &ids).await?;
            links.retain(|link| visible.contains_key(&link.page_id));
        }
        Ok(links)
    }
}
