use serde::Serialize;
use sqlx::query_as;

/// Lets queries that are put together at run time read an enum. The type that sqlx derives is refused there, because the column also says
/// that it is never empty.
macro_rules! enum_column {
    ($($name:ty),+) => {
        $(impl sqlx::Type<sqlx::MySql> for $name {
            fn type_info() -> sqlx::mysql::MySqlTypeInfo {
                <str as sqlx::Type<sqlx::MySql>>::type_info()
            }

            fn compatible(column: &sqlx::mysql::MySqlTypeInfo) -> bool {
                <str as sqlx::Type<sqlx::MySql>>::compatible(column)
            }
        })+
    };
}

pub(super) use enum_column;

use super::{
    Result, Trip, TripError,
    post::{PostFilter, PostItem},
};
use crate::time::Timestamp;

/// What the posts of a board are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Encode, sqlx::Decode)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum BoardKind {
    Free,
    Qna,
    Review,
}

enum_column!(BoardKind);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub id: String,
    pub key: String,
    name: String,
    pub kind: BoardKind,
    description: Option<String>,
    sort_order: i32,
    pub created_at: Timestamp,
}

/// A board in the list of all boards.
#[derive(Debug, Serialize)]
pub struct ListedBoard {
    #[serde(flatten)]
    board: Board,
    /// The latest ones, if somebody asked for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    posts: Option<Vec<PostItem>>,
}

impl Trip {
    pub async fn boards(&self) -> Result<Vec<Board>> {
        let boards = query_as!(
            Board,
            r#"SELECT id, `key`, name, kind AS "kind: BoardKind", description, sort_order, created_at FROM trip_board
               ORDER BY sort_order, created_at"#
        );
        Ok(boards.fetch_all(self.database()).await?)
    }

    pub async fn board(&self, key: &str) -> Result<Board> {
        let board = query_as!(
            Board,
            r#"SELECT id, `key`, name, kind AS "kind: BoardKind", description, sort_order, created_at FROM trip_board WHERE `key` = ?"#,
            key
        );
        let board = board.fetch_optional(self.database()).await?;
        board.ok_or_else(|| TripError::not_found("error.boardNotFound"))
    }

    /// Lists the boards, each with so many of its latest posts.
    pub async fn listed_boards(&self, post_count: Option<u32>, viewer_id: Option<&str>) -> Result<Vec<ListedBoard>> {
        let mut listed = Vec::new();
        for board in self.boards().await? {
            let posts = match post_count {
                Some(count) => Some(self.latest_posts(count, PostFilter::of_board(&board.id), viewer_id).await?),
                None => None,
            };
            listed.push(ListedBoard { board, posts });
        }
        Ok(listed)
    }
}
