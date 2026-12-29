//! The parts of pages in the database. They are made with the other tables whenever somebody has written, and serve to answer questions.

use std::collections::{HashMap, VecDeque};

use sha2::{Digest, Sha256};
use sqlx::{MySqlConnection, QueryBuilder};

use super::document::Chunk;

/// How many rows are written with one statement.
const ROWS_AT_ONCE: usize = 100;

/// A part as it is in the table.
struct Row {
    id: u64,
    position: u32,
    block_id: Option<String>,
}

/// What a part is compared by. Its title belongs to it, because the vector is made from both.
fn hash_of(title: &str, content: &str) -> Vec<u8> {
    Sha256::new()
        .chain_update(title)
        .chain_update("\n")
        .chain_update(content)
        .finalize()
        .to_vec()
}

/// Writes the parts of a page as they are now. Those with the same text stay, wherever they have moved, and keep their vectors.
/// Returns whether there are new ones.
pub(super) async fn write_chunks(connection: &mut MySqlConnection, page_id: &str, chunks: &[Chunk]) -> sqlx::Result<bool> {
    let title = sqlx::query_scalar!("SELECT title FROM memo_page WHERE id = ?", page_id)
        .fetch_one(&mut *connection)
        .await?;
    let rows = sqlx::query!(
        "SELECT id, position, block_id, content FROM memo_chunk WHERE page_id = ? ORDER BY position",
        page_id
    );
    let mut known: HashMap<String, VecDeque<Row>> = HashMap::new();
    for row in rows.fetch_all(&mut *connection).await? {
        known.entry(row.content).or_default().push_back(Row {
            id: row.id,
            position: row.position,
            block_id: row.block_id,
        });
    }
    let mut added = Vec::new();
    for (position, chunk) in (0..).zip(chunks) {
        match known.get_mut(&chunk.content).and_then(VecDeque::pop_front) {
            Some(row) if row.position == position && row.block_id.as_ref() == Some(&chunk.block_id) => {}
            Some(row) => {
                sqlx::query!(
                    "UPDATE memo_chunk SET position = ?, block_id = ? WHERE id = ?",
                    position,
                    chunk.block_id,
                    row.id
                )
                .execute(&mut *connection)
                .await?;
            }
            None => added.push((position, chunk)),
        }
    }
    for id in known.into_values().flatten().map(|row| row.id) {
        sqlx::query!("DELETE FROM memo_chunk WHERE id = ?", id)
            .execute(&mut *connection)
            .await?;
    }
    for rows in added.chunks(ROWS_AT_ONCE) {
        let mut query = QueryBuilder::new("INSERT INTO memo_chunk (page_id, position, block_id, content, content_hash) ");
        query.push_values(rows, |mut values, (position, chunk)| {
            values
                .push_bind(page_id)
                .push_bind(position)
                .push_bind(&chunk.block_id)
                .push_bind(&chunk.content)
                .push_bind(hash_of(&title, &chunk.content));
        });
        query.build().execute(&mut *connection).await?;
    }
    Ok(!added.is_empty())
}

/// Notes that a page is called something else. All of its parts need another vector then.
pub(super) async fn write_title(connection: &mut MySqlConnection, page_id: &str, title: &str) -> sqlx::Result<()> {
    sqlx::query!(
        r"UPDATE memo_chunk SET content_hash = UNHEX(SHA2(CONCAT(?, '\n', content), 256)) WHERE page_id = ?",
        title,
        page_id
    )
    .execute(connection)
    .await?;
    Ok(())
}
