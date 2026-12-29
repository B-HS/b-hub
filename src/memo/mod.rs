mod activity;
mod ask;
mod backlink;
mod chunk;
mod courier;
mod document;
mod file;
mod filter;
mod formula;
mod history;
mod index;
mod link;
mod list;
mod live;
mod mutation;
mod page;
mod passage;
mod position;
mod publication;
mod purge;
mod quick_note;
mod search;
mod settings;
mod source;
mod space;
mod sync;
mod tag;
mod tree;
mod webhook;

use std::{ops::Deref, sync::Arc};

use sqlx::MySqlPool;

use crate::{background::Background, cipher::Cipher, drive::Drive, outbound::Outbound};

pub use activity::as_program;
pub use ask::{Ask, AskChanges, AskEvent, AskList, AskMessage, AskQuery, NewAnswer, NewAsk, NewQuestion, Prompt, PromptRequest};
pub use backlink::Backlink;
use courier::Courier;
use document::Projector;
pub use document::{
    Block, BlockChanges, BlockConversion, BlockMove, ConvertedBlock, NewBlocks, NewText, NewUpdate, NewWrittenPage, Receipt,
    StoredDocument, TakenPages, TextChanges, Written,
};
pub use file::{File, FileChanges, FileDetail, FileList, FileQuery, NewFile, PreparedFile};
pub use history::{History, HistoryQuery, Restoration, Version, VersionDetail, VersionName};
use index::Desk;
pub use index::{
    IndexChoice, IndexModels, IndexReceipt, IndexResults, IndexSettings, ModelChoice, PendingChunks, PendingQuery, Work, WorkRequest,
};
pub use link::LinkPreview;
pub use list::{Overview, PageDetail, PageList, PageQuery};
use live::Live;
#[cfg(test)]
pub use live::LiveEvent;
pub use live::{Heard, Presence};
pub use mutation::{Mutation, Operation, Outcomes};
pub use page::{Page, PageChanges};
pub use passage::{PassageQuery, Passages};
pub use publication::{ListedSite, NewPublication, Publication, PublishedPage, SlugCheck, SlugQuery};
pub use purge::Purged;
pub use quick_note::{FolderConversion, NewQuickNote, QuickNote, Visit};
pub use search::{Findings, Offset, Search, TextSearch};
pub use settings::{Settings, SettingsChanges};
pub use source::{
    Conversion, CsvImport, CsvReceipt, Database, FormulaCheck, FormulaDraft, NewOption, NewProperty, NewSource, NewType, NewView,
    OptionChanges, PropertyChanges, PublicRow, RelatedPages, RelationChange, Row, RowChanges, RowQuery, RowsFound, Source, SourceChanges,
    SourceMove, StructureChange, TaskList, ValueChanges, View, ViewChange, ViewChanges, ViewPreference, VisitorQuery,
};
pub use sync::Changes;
pub use tag::{DeletedTags, Tag, TagChanges, TagDeletion};
pub use tree::Destination;
pub use webhook::{Delivery, DeliveryList, DeliveryQuery, NewWebhook, Webhook, WebhookChanges, WebhookWithSecret};

/// How many pages the tree may have below each other.
const MAX_DEPTH: usize = 50;
/// How many pages a user may have, including those in the trash.
const MAX_PAGES: i64 = 50_000;

/// Stores the memos of users, as a tree of folders and pages.
///
/// Every request has a copy of it, so it only points to what it consists of.
#[derive(Clone)]
pub struct Memo(Arc<Parts>);

pub struct Parts {
    database: MySqlPool,
    projector: Projector,
    live: Live,
    courier: Courier,
    desk: Desk,
    background: Background,
    drive: Drive,
    outbound: Outbound,
}

impl Memo {
    pub fn new(database: MySqlPool, background: Background, drive: Drive, outbound: Outbound, secret: Option<&str>) -> Self {
        let courier = Courier::new(database.clone(), background.clone(), outbound.clone(), secret.map(Cipher::new));
        Self(Arc::new(Parts {
            database,
            projector: Projector::new(background.clone()),
            live: Live::new(courier.clone()),
            courier,
            desk: Desk::default(),
            background,
            drive,
            outbound,
        }))
    }
}

impl Deref for Memo {
    type Target = Parts;

    fn deref(&self) -> &Parts {
        &self.0
    }
}
