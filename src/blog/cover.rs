use std::sync::LazyLock;

use axum::body::Bytes;
use takumi::prelude::Node;

use super::Blog;
use crate::{
    error::{AppError, Result},
    painter::{self, KOREAN, style},
    time::Timestamp,
};

const WIDTH: u32 = 1200;
const HEIGHT: u32 = 630;
const ROWS: u8 = 13;
const COLUMNS: u8 = 25;
const AUTHOR: &str = "HYUNSEOK";

/// What the picture of a post shows. Posts that show the same share one picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cover {
    title: String,
    category: Option<String>,
    tag: Option<String>,
}

fn container(declarations: &str, children: impl Into<Vec<Node>>) -> Node {
    Node::container(children).with_style(style(declarations))
}

/// Squares that get brighter towards the lower right corner.
static BACKGROUND: LazyLock<Node> = LazyLock::new(|| {
    let square = |row: u8, column: u8| {
        let opacity = (f32::from(row + column) * 0.015 + f32::from(row) * 0.02).min(0.6);
        container(&format!("flex: 1; background: rgba(255, 255, 255, {opacity})"), [])
    };
    let row = |row| {
        let squares: Vec<_> = (0..COLUMNS).map(|column| square(row, column)).collect();
        container("display: flex; flex: 1", squares)
    };
    let rows: Vec<_> = (0..ROWS).map(row).collect();
    container(
        "position: absolute; top: 0; left: 0; width: 100%; height: 100%; display: flex; flex-direction: column",
        rows,
    )
});

impl Cover {
    fn node(&self) -> Node {
        let label = |text: &String| {
            let declarations = format!(
                "font-family: '{KOREAN}'; color: #ffffff; letter-spacing: 1.5px; font-size: 42px; padding: 12px 32px; \
                 border: 2px solid rgba(255, 255, 255, 0.35); background: rgba(255, 255, 255, 0.15)"
            );
            Node::text(text).with_style(style(&declarations))
        };
        let labels: Vec<_> = [&self.category, &self.tag].into_iter().flatten().map(label).collect();
        let title = Node::text(&self.title).with_style(style(&format!(
            "font-family: '{KOREAN}'; color: #ffffff; letter-spacing: -2px; font-size: 80px; font-weight: 900; line-height: 1.05; \
             max-width: 95%; text-transform: uppercase"
        )));
        let author = Node::text(AUTHOR).with_style(style(&format!(
            "font-family: '{KOREAN}'; color: #ffffff; letter-spacing: 1.5px; font-size: 42px; transform: translateY(-2px)"
        )));
        let signature = container(
            "display: flex; justify-content: flex-end; align-items: center; gap: 16px",
            [container("width: 4px; height: 32px; background: #ffffff", []), author],
        );
        let content = container(
            "width: 100%; height: 100%; display: flex; flex-direction: column; justify-content: space-between; padding: 60px 80px; \
             box-sizing: border-box; position: relative",
            [container("display: flex; gap: 16px", labels), title, signature],
        );
        container(
            "width: 100%; height: 100%; position: relative; background: #0a0a0a; display: flex",
            [BACKGROUND.clone(), content],
        )
    }
}

impl Blog {
    /// Draws the picture that other sites show next to a link to a post.
    pub async fn cover(&self, post_id: i32) -> Result<Bytes> {
        let cover = sqlx::query_as!(
            Cover,
            r#"
            SELECT posts.title AS "title!", categories.category AS "category?",
                   (SELECT tags.tag FROM post_tags JOIN tags ON tags.tagId = post_tags.tagId
                    WHERE post_tags.postId = posts.postId ORDER BY post_tags.tagId LIMIT 1) AS tag
            FROM posts
            LEFT JOIN categories ON categories.categoryId = posts.categoryId
            WHERE posts.postId = ? AND posts.isPublished = TRUE AND posts.isHide = FALSE AND posts.published_at <= ?
            "#,
            post_id,
            Timestamp::now()
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::BlogPostNotFound)?;
        if let Some(picture) = self.covers.get(&cover).await {
            return Ok(picture);
        }
        let picture = painter::draw(cover.node(), WIDTH, HEIGHT, painter::cover_fonts()).await?;
        self.covers.insert(cover, picture.clone()).await;
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn draws_every_kind_of_post() {
        for (category, tag) in [(Some("개발"), Some("rust")), (Some("일상"), None), (None, None)] {
            let cover = Cover {
                title: "아주 긴 제목 ".repeat(20),
                category: category.map(str::to_owned),
                tag: tag.map(str::to_owned),
            };
            let png = painter::draw(cover.node(), WIDTH, HEIGHT, painter::cover_fonts()).await.unwrap();
            let picture = image::load_from_memory(&png).unwrap();
            assert_eq!((picture.width(), picture.height()), (WIDTH, HEIGHT));
        }
    }
}
