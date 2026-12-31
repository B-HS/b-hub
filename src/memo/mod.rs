mod access;
mod activity;
mod alert;
mod app_build;
mod ask;
mod automation;
mod backlink;
mod blog_file;
mod chunk;
mod comment;
mod connection;
mod courier;
mod device;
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
mod notification;
mod nudge;
mod origin;
mod page;
mod passage;
mod position;
mod publication;
mod purge;
mod quick_note;
mod received;
mod schedule;
mod search;
mod settings;
mod sharing;
mod source;
mod space;
mod sync;
mod tag;
mod tree;
mod vault;
mod view_count;
mod weather;
mod webhook;

use std::{ops::Deref, sync::Arc};

use sqlx::MySqlPool;
use tokio::sync::Notify;

use crate::{
    apns,
    background::Background,
    blog::Blog,
    calendar::Calendar,
    cipher::Cipher,
    config::AppleKey,
    drive::Drive,
    error::{AppError, Result},
    logs::Logs,
    mail::Mail,
    outbound::Outbound,
    trender::Trender,
    web_push,
};

pub use activity::as_program;
pub use app_build::{AppBuild, AppBuilds, AppLink, AppUpload, NewAppBuild, Platform};
pub use ask::{Ask, AskChanges, AskEvent, AskList, AskMessage, AskQuery, NewAnswer, NewAsk, NewQuestion, Prompt, PromptRequest};
use automation::Watch;
pub use automation::{Automation, AutomationChanges, NewAutomation, Press, Ran};
pub use backlink::Backlink;
pub use comment::{CommentText, NewComment, NewThread, Thread, ThreadChange, ThreadList, ThreadQuery};
pub use connection::{
    BlogDraft, CalendarUse, Clip, ConnectedPage, Connection, ConnectionQuery, NewBlogDraft, NewClip, NewConnection, follow_events,
};
use courier::Courier;
pub use device::{DeviceList, DeviceState, Trial};
use document::Projector;
pub use document::{
    Block, BlockChanges, BlockConversion, BlockMove, ConvertedBlock, ExportSelection, Exported, Imported, LockedContent, NewBlocks,
    NewImport, NewLock, NewText, NewUpdate, NewWrittenPage, Receipt, StoredDocument, TakenPages, TextChanges, Unlock, Written,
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
pub use notification::{NotificationList, NotificationQuery, NotificationSelection};
use nudge::Nudges;
pub use origin::MapToken;
pub use page::{Page, PageChanges};
pub use passage::{PassageQuery, Passages};
pub use publication::{ListedSite, NewPublication, Publication, PublishedPage, SlugCheck, SlugQuery};
pub use purge::Purged;
pub use quick_note::{FolderConversion, NewQuickNote, QuickNote, Visit};
pub use schedule::{Schedule, TemplateRecurrence};
pub use search::{Findings, Offset, Search, TextSearch};
pub use settings::{Settings, SettingsChanges};
pub use sharing::{
    Acceptance, Accepted, Access, Decision, Inheritance, InviteWithToken, NewAccessRequest, NewInvite, ReceivedInvite, RoleChange,
};
pub use source::{
    Conversion, CsvImport, CsvReceipt, Database, FormulaCheck, FormulaDraft, NewAnswers, NewOption, NewProperty, NewSource, NewType,
    NewView, OpenForm, OptionChanges, PropertyChanges, PublicRow, RelatedPages, RelationChange, Row, RowChanges, RowQuery, RowsFound,
    Source, SourceChanges, SourceMove, StructureChange, TaskList, Thanks, ValueChanges, View, ViewChange, ViewChanges, ViewPreference,
    VisitorQuery,
};
pub use sync::Changes;
pub use tag::{DeletedTags, Tag, TagChanges, TagDeletion};
pub use tree::Destination;
pub use vault::{NewPassword, NewVault, Vault};
use view_count::Tally;
pub use view_count::{Opening, ViewCounts, ViewQuery};
pub use weather::{Weather, WeatherQuery};
pub use webhook::{Delivery, DeliveryList, DeliveryQuery, NewWebhook, Webhook, WebhookChanges, WebhookWithSecret};

/// Whom push services can ask.
const CONTACT: &str = "https://gumyo.net";
/// How many pages the tree may have below each other.
const MAX_DEPTH: usize = 50;
/// How many pages a user may have, including those in the trash.
const MAX_PAGES: i64 = 50_000;

/// What requests mean when they say nothing about it.
const fn yes() -> bool {
    true
}

/// The other parts of the hub that pages can be connected to.
#[derive(Clone)]
pub struct Neighbors {
    pub blog: Blog,
    pub calendar: Calendar,
    pub mail: Mail,
    pub trender: Trender,
}

/// What the hub has been given to keep secrets and to prove who it is. It goes on without what is missing.
#[derive(Clone, Copy)]
pub struct Credentials<'a> {
    pub secret: Option<&'a str>,
    pub apple: Option<&'a AppleKey>,
}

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
    watch: Watch,
    desk: Desk,
    tally: Tally,
    background: Background,
    drive: Drive,
    neighbors: Neighbors,
    outbound: Outbound,
    /// Wakes whoever looks after the time, because something may come earlier now.
    bell: Notify,
    /// Missing when no secret is configured. Then nobody hears of anything while everything is closed.
    push_sender: Option<web_push::Sender>,
    /// The same for applications on devices from Apple. Missing when nobody has given the hub a key.
    app_sender: Option<apns::Sender>,
    nudges: Nudges,
}

impl Memo {
    pub fn new(
        database: MySqlPool,
        background: Background,
        drive: Drive,
        neighbors: Neighbors,
        outbound: Outbound,
        logs: Logs,
        Credentials { secret, apple }: Credentials<'_>,
    ) -> Self {
        let courier = Courier::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            logs,
            secret.map(Cipher::new),
        );
        Self(Arc::new(Parts {
            database,
            projector: Projector::new(background.clone()),
            live: Live::new(courier.clone()),
            courier,
            watch: Watch::new(background.clone()),
            desk: Desk::default(),
            tally: Tally::new(background.clone()),
            nudges: Nudges::new(background.clone()),
            background,
            drive,
            neighbors,
            outbound,
            bell: Notify::new(),
            push_sender: secret.map(|secret| web_push::Sender::new(secret, CONTACT)),
            app_sender: apple.cloned().and_then(apns::Sender::new),
        }))
    }
}

impl Memo {
    fn push_sender(&self) -> Result<&web_push::Sender> {
        self.push_sender.as_ref().ok_or(AppError::ServiceNotConfigured)
    }
}

impl Deref for Memo {
    type Target = Parts;

    fn deref(&self) -> &Parts {
        &self.0
    }
}
