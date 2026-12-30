//! The posts and comments of the site.

mod comment;
mod content;
mod post;

use chrono::TimeDelta;

use super::error::{IidxError, Result};
use crate::javascript::is_uuid;

pub use comment::{Comment, CommentList, NewComment};
pub use post::{Activity, Edit, ListedPost, NewPost, Post, PostList};

/// As much as the original reads of a post, which is a little more than its text may have.
pub const MAX_POST_BYTES: usize = content::MAX_BYTES + 4 * 1024;
/// How far back the limits look at what somebody wrote.
const LIMIT_WINDOW: TimeDelta = TimeDelta::minutes(10);

/// Refuses what cannot be the identifier of a post or a comment.
pub fn check_id(id: &str) -> Result<&str> {
    if is_uuid(id) { Ok(id) } else { Err(IidxError::InvalidPost) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn knows_the_identifiers_of_the_original() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/board-id.json")) {
            assert_eq!(output, check_id(input.as_str().unwrap()).is_ok(), "{input}");
        }
    }
}
