//! The text of pages. The editor keeps it as a document of Yjs, which puts together what several devices have written without asking
//! anybody. The hub stores what they send, and reads it for everything that is not the editor.

mod block;
mod chunk;
mod content;
mod convert;
mod copy;
mod edit;
mod lock;
mod markdown;
mod node;
mod parse;
mod place;
mod projection;
mod public;
mod scan;
mod store;
mod suggestion;
#[cfg(test)]
mod tests;
mod transfer;
mod writing;

pub use block::{Block, TextDigest, Titles};
pub use chunk::Chunk;
pub use content::Document;
pub use convert::{BlockConversion, ConvertedBlock};
pub use copy::{NewWrittenPage, TakenPages};
pub use lock::{Encryption, LockedContent, NewLock, Unlock};
pub use markdown::{link, quoted, write as to_markdown};
pub use node::Node;
pub use parse::is_tag;
pub use projection::Projector;
pub use public::{PublicFile, drop_files, keep_public, replace_files, shown_files, to_json};
pub use store::{NewUpdate, Receipt, Stored, StoredDocument};
pub use suggestion::{Proposal, Suggestion};
pub use transfer::{ExportSelection, Exported, Imported, NewImport};
pub use writing::{BlockChanges, BlockMove, NewBlocks, NewText, TextChanges, Written};

/// Which blocks there are, and what they have. `contract/memo/schema.json` has them. An editor that does not know some of them would
/// delete them, so it must not write to a document that a newer one has written to.
const SCHEMA_VERSION: u16 = 4;
/// What every editor knows that is still in use. A page that nobody has written on asks for no more.
const BASIC_VERSION: u16 = 2;
/// Where the text is in a document. There is nothing else in it.
const ROOT: &str = "body";
/// Where the application shows a page.
const PAGE_ADDRESS: &str = "/app/p/";
/// The same for a file.
pub const FILE_ADDRESS: &str = "/app/f/";
/// Where a link leads that calls somebody.
pub const USER_ADDRESS: &str = "/app/u/";
const MAX_BLOCKS: usize = 10_000;
const MAX_UPDATE_BYTES: usize = 1024 * 1024;
const MAX_DOCUMENT_BYTES: usize = 5 * 1024 * 1024;
