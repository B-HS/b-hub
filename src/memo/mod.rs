mod backlink;
mod document;
mod list;
mod mutation;
mod page;
mod position;
mod space;
mod sync;
mod tree;

use sqlx::MySqlPool;

use crate::background::Background;

pub use backlink::Backlink;
use document::Projector;
pub use document::{
    Block, BlockChanges, BlockMove, NewBlocks, NewText, NewUpdate, NewWrittenPage, Receipt, StoredDocument, TextChanges, Written,
};
pub use list::{Overview, PageDetail, PageList, PageQuery};
pub use mutation::{Mutation, Operation, Outcomes};
pub use page::{Page, PageChanges};
pub use sync::Changes;
pub use tree::Destination;

/// How many pages the tree may have below each other.
const MAX_DEPTH: usize = 50;
/// How many pages a user may have, including those in the trash.
const MAX_PAGES: i64 = 50_000;

/// Stores the memos of users, as a tree of folders and pages.
#[derive(Clone)]
pub struct Memo {
    database: MySqlPool,
    projector: Projector,
}

impl Memo {
    pub fn new(database: MySqlPool, background: Background) -> Self {
        Self {
            database,
            projector: Projector::new(background),
        }
    }
}
