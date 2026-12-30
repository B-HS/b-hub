//! What programs change in the text of pages. They send Markdown and names of blocks, and the hub writes for them what an editor would.

use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    BASIC_VERSION, MAX_DOCUMENT_BYTES, MAX_UPDATE_BYTES,
    block::{Titles, exchange_tags, mentioned_pages},
    content::{Document, check_update},
    markdown,
    node::{Node, version_for},
    parse::{TooDeep, find_mentions, names, parse},
    place::{Missing, Place},
    store::{CheckedUpdate, Receipt, Stored},
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::Reason,
    memo::{Memo, access::Role, mutation::split, space::Space},
};

const MAX_NAME_BYTES: usize = 200;
const MAX_MOVED_BLOCKS: usize = 100;

/// Every request has a name, so that it only counts once however often it is sent. Without one, it always counts.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewBlocks {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(length(bytes, min = 1, max = MAX_UPDATE_BYTES))]
    markdown: String,
    #[serde(default)]
    position: Place,
}

/// What is left out stays as it is.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct BlockChanges {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    /// The text of the block alone, without any signs. The blocks in it stay.
    #[garde(inner(length(bytes, max = MAX_UPDATE_BYTES)))]
    text: Option<String>,
    /// Replaces the whole block, maybe with several.
    #[garde(inner(length(bytes, min = 1, max = MAX_UPDATE_BYTES)), custom(alone(self.text.is_none())))]
    markdown: Option<String>,
    is_checked: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct BlockMove {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(length(min = 1, max = MAX_MOVED_BLOCKS), inner(length(bytes, max = MAX_NAME_BYTES)))]
    block_ids: Vec<String>,
    /// Another page. Without one, the blocks stay on theirs.
    page_id: Option<Uuid>,
    #[serde(default)]
    position: Place,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewText {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(length(bytes, max = MAX_UPDATE_BYTES))]
    markdown: String,
    /// The number of the text that the program has read. If somebody has written since, nothing happens.
    revision: Option<u32>,
}

/// Either adds something at the end or replaces something.
#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct TextChanges {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(inner(length(bytes, min = 1, max = MAX_UPDATE_BYTES)), custom(either(self.replace.is_some())))]
    append: Option<String>,
    #[garde(dive)]
    replace: Option<Replacement>,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub(super) struct Replacement {
    /// As it stands in the Markdown of the page.
    #[garde(length(bytes, min = 1, max = MAX_UPDATE_BYTES))]
    find: String,
    #[garde(length(bytes, max = MAX_UPDATE_BYTES))]
    with: String,
    /// Otherwise the text has to be there exactly once, so that nobody changes another place by accident.
    #[serde(default)]
    all: bool,
}

/// What became of a request. Sending it again gets the same answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Written {
    /// The number of the text.
    revision: u32,
    /// The number of the last change in the space.
    seq: u64,
    /// The blocks that are new, from the first to the last.
    block_ids: Vec<String>,
}

impl Written {
    pub(super) fn new(revision: u32, seq: u64, block_ids: Vec<String>) -> Self {
        Self { revision, seq, block_ids }
    }
}

/// A change of one text.
pub(super) enum Change {
    Insert {
        nodes: Vec<Node>,
        place: Place,
    },
    Delete {
        id: String,
    },
    Edit {
        id: String,
        text: Option<String>,
        nodes: Option<Vec<Node>>,
        is_checked: Option<bool>,
    },
    Move {
        ids: Vec<String>,
        place: Place,
    },
    Rewrite {
        nodes: Vec<Node>,
    },
    Replace(Replacement),
    /// Lets the text be what it was before, or one block of it.
    Bring {
        nodes: Vec<Node>,
        block_id: Option<String>,
    },
    /// Gives tags another name, or takes them away.
    Retag {
        names: Vec<String>,
        new: Option<String>,
    },
}

/// Why a change cannot happen.
pub(super) enum Refusal {
    Missing,
    TooDeep,
    TextNotFound,
    TextAmbiguous,
}

/// A rule for something that must not come together with something else.
fn alone<T>(is_alone: bool) -> impl FnOnce(&Option<T>, &()) -> garde::Result {
    move |value, ()| {
        if value.is_none() || is_alone {
            Ok(())
        } else {
            Err(Reason::InvalidValue.into())
        }
    }
}

/// A rule for two things of which there has to be one.
pub(super) fn either<T>(has_other: bool) -> impl FnOnce(&Option<T>, &()) -> garde::Result {
    move |value, ()| match (value, has_other) {
        (None, false) => Err(Reason::Required.into()),
        (Some(_), true) => Err(Reason::InvalidValue.into()),
        _ => Ok(()),
    }
}

impl From<Missing> for Refusal {
    fn from(Missing: Missing) -> Self {
        Self::Missing
    }
}

impl From<TooDeep> for Refusal {
    fn from(TooDeep: TooDeep) -> Self {
        Self::TooDeep
    }
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Missing => Self::MemoBlockNotFound,
            Refusal::TooDeep => Self::MemoDocumentTooLarge,
            Refusal::TextNotFound => Self::MemoTextNotFound,
            Refusal::TextAmbiguous => Self::MemoTextAmbiguous,
        }
    }
}

impl Change {
    /// What has been written for this, before it is known what the pages in it are called.
    fn nodes(&self) -> &[Node] {
        match self {
            Self::Insert { nodes, .. } | Self::Rewrite { nodes } | Self::Edit { nodes: Some(nodes), .. } => nodes,
            _ => &[],
        }
    }

    /// What an editor has to know for what this brings.
    fn version(&self) -> u16 {
        match self {
            Self::Bring { nodes, .. } => version_for(nodes),
            _ => version_for(self.nodes()),
        }
    }

    /// Changes a document, and returns the names of what is new with the update.
    fn carry_out(mut self, document: &Document, titles: &Titles) -> Result<(Vec<String>, Vec<u8>), Refusal> {
        if let Self::Replace(replacement) = self {
            let text = markdown::write(&document.nodes(), titles);
            self = Self::Rewrite {
                nodes: parse(&replacement.apply(&text)?)?,
            };
        }
        if let Self::Retag { names, new } = &self {
            let mut nodes = document.nodes();
            exchange_tags(&mut nodes, names, new.as_deref());
            self = Self::Rewrite { nodes };
        } else if let Self::Insert { nodes, .. } | Self::Rewrite { nodes } | Self::Edit { nodes: Some(nodes), .. } = &mut self {
            find_mentions(nodes, titles);
        }
        let (names, update) = document.change(titles, |editor, body| -> Result<_, Missing> {
            match self {
                Self::Insert { nodes, place } => {
                    let names = names(&nodes);
                    editor.insert_at(body, &place, nodes)?;
                    return Ok(names);
                }
                Self::Delete { id } => drop(editor.delete(body, &id)?),
                Self::Edit {
                    id,
                    text,
                    nodes,
                    is_checked,
                } => {
                    if let Some(is_checked) = is_checked {
                        editor.check(body, &id, is_checked)?;
                    }
                    if let Some(text) = text {
                        editor.write_text(body, &id, &text)?;
                    }
                    if let Some(nodes) = nodes {
                        let names = names(&nodes);
                        return Ok(if editor.replace(body, &id, &nodes)? { names } else { Vec::new() });
                    }
                }
                Self::Move { ids, place } => {
                    let nodes = ids.iter().map(|id| editor.delete(body, id)).collect::<Result<_, _>>()?;
                    editor.insert_at(body, &place, nodes)?;
                }
                Self::Rewrite { nodes } => editor.rewrite(body, &nodes),
                Self::Bring { nodes, block_id: None } => {
                    editor.is_exact = true;
                    editor.rewrite(body, &nodes);
                }
                Self::Bring { nodes, block_id: Some(id) } => {
                    editor.is_exact = true;
                    let (node, list) = find_block(&nodes, &id, "").ok_or(Missing)?;
                    if editor.replace(body, &id, std::slice::from_ref(node)).is_err() {
                        let node = node.clone();
                        let node = if list.ends_with("List") {
                            Node::new(list).containing(vec![node])
                        } else {
                            node
                        };
                        editor.insert_at(body, &Place::End, vec![node])?;
                    }
                }
                Self::Replace(_) | Self::Retag { .. } => {}
            }
            Ok(Vec::new())
        });
        Ok((names?, update))
    }
}

impl Replacement {
    fn apply(&self, text: &str) -> Result<String, Refusal> {
        match text.matches(&self.find).count() {
            0 => Err(Refusal::TextNotFound),
            1 => Ok(text.replacen(&self.find, &self.with, 1)),
            _ if self.all => Ok(text.replace(&self.find, &self.with)),
            _ => Err(Refusal::TextAmbiguous),
        }
    }
}

/// Finds a block with what it is in.
fn find_block<'a>(nodes: &'a [Node], id: &str, around: &'a str) -> Option<(&'a Node, &'a str)> {
    nodes.iter().find_map(|node| {
        if node.string("id") == Some(id) {
            Some((node, around))
        } else {
            find_block(&node.children, id, &node.kind)
        }
    })
}

/// An update for one of the pages that a request changes.
pub(in crate::memo) struct PageUpdate {
    pub page_id: Uuid,
    /// What an editor has to know for what is new in it.
    pub schema_version: u16,
    pub content: Vec<u8>,
}

impl Memo {
    pub async fn insert_blocks(&self, user_id: &str, page_id: Uuid, new: NewBlocks) -> Result<Written> {
        let change = Change::Insert {
            nodes: parse(&new.markdown).map_err(Refusal::from)?,
            place: new.position,
        };
        self.edit(user_id, page_id, new.id, None, change).await
    }

    pub async fn change_block(&self, user_id: &str, page_id: Uuid, block_id: String, changes: BlockChanges) -> Result<Written> {
        let change = Change::Edit {
            id: block_id,
            text: changes.text,
            nodes: changes.markdown.map(|text| parse(&text)).transpose().map_err(Refusal::from)?,
            is_checked: changes.is_checked,
        };
        self.edit(user_id, page_id, changes.id, None, change).await
    }

    pub async fn delete_block(&self, user_id: &str, page_id: Uuid, id: String) -> Result<Written> {
        self.edit(user_id, page_id, Uuid::new_v4(), None, Change::Delete { id }).await
    }

    pub async fn replace_markdown(&self, user_id: &str, page_id: Uuid, new: NewText) -> Result<Written> {
        let nodes = parse(&new.markdown).map_err(Refusal::from)?;
        self.keep_version_before(user_id, page_id).await?;
        self.edit(user_id, page_id, new.id, new.revision, Change::Rewrite { nodes }).await
    }

    pub async fn change_markdown(&self, user_id: &str, page_id: Uuid, changes: TextChanges) -> Result<Written> {
        let change = match (changes.append, changes.replace) {
            (Some(text), _) => Change::Insert {
                nodes: parse(&text).map_err(Refusal::from)?,
                place: Place::End,
            },
            (None, Some(replacement)) => Change::Replace(replacement),
            (None, None) => return Err(AppError::MemoTextNotFound),
        };
        self.edit(user_id, page_id, changes.id, None, change).await
    }

    /// Lets a text be what it was in another state, or only one block of it.
    pub(in crate::memo) async fn write_version(
        &self,
        user_id: &str,
        page_id: Uuid,
        id: Uuid,
        state: Vec<u8>,
        block_id: Option<String>,
    ) -> Result<Written> {
        let nodes = Stored::from_state(state)
            .with(|state, updates| Ok(Document::load(state, updates)?.nodes()))
            .await?;
        self.edit(user_id, page_id, id, None, Change::Bring { nodes, block_id }).await
    }

    /// Gives tags in a text another name, or takes them away.
    pub(in crate::memo) async fn exchange_tags(
        &self,
        user_id: &str,
        page_id: Uuid,
        names: Vec<String>,
        new: Option<String>,
    ) -> Result<Written> {
        self.edit(user_id, page_id, Uuid::new_v4(), None, Change::Retag { names, new })
            .await
    }

    /// Adds something at the end of a text.
    pub(in crate::memo) async fn append(&self, user_id: &str, page_id: Uuid, id: Uuid, markdown: &str) -> Result<Written> {
        let change = Change::Insert {
            nodes: parse(markdown).map_err(Refusal::from)?,
            place: Place::End,
        };
        self.edit(user_id, page_id, id, None, change).await
    }

    /// Moves blocks within a page or to another one, where they keep their names.
    pub async fn move_blocks(&self, user_id: &str, page_id: Uuid, moved: BlockMove) -> Result<Written> {
        let target_id = moved.page_id.unwrap_or(page_id);
        if target_id == page_id {
            let change = Change::Move {
                ids: moved.block_ids,
                place: moved.position,
            };
            return self.edit(user_id, page_id, moved.id, None, change).await;
        }
        if let Some(known) = self.known_writing(user_id, moved.id).await? {
            return Ok(known);
        }
        let space = self.open(user_id, &page_id.to_string(), Role::Editor).await?.space;
        let source = self.stored(user_id, page_id).await?;
        let taken = source.with(move |state, updates| {
            let (nodes, content) = Document::load(state, updates)?.change(&Titles::new(), |editor, body| {
                let nodes = moved.block_ids.iter().map(|id| editor.delete(body, id));
                nodes.collect::<Result<Vec<_>, _>>()
            });
            Ok((nodes.map_err(Refusal::from)?, content))
        });
        let (nodes, taken) = taken.await?;
        // Files stay in the space that they are in, and so do the blocks.
        if self.open(user_id, &target_id.to_string(), Role::Editor).await?.space.id != space.id {
            return Err(AppError::MemoOtherSpace);
        }
        let target = self.stored(user_id, target_id).await?;
        let place = moved.position;
        let schema_version = version_for(&nodes);
        let added = target.with(move |state, updates| {
            let (result, content) =
                Document::load(state, updates)?.change(&Titles::new(), |editor, body| editor.insert_at(body, &place, nodes));
            result.map_err(Refusal::from)?;
            check_update(state, updates, &content)?;
            Ok(content)
        });
        let updates = [
            PageUpdate {
                page_id,
                schema_version: BASIC_VERSION,
                content: taken,
            },
            PageUpdate {
                page_id: target_id,
                schema_version,
                content: added.await?,
            },
        ];
        self.store(user_id, &space.user_id, moved.id, &updates, Vec::new()).await
    }

    pub(super) async fn edit(&self, user_id: &str, page_id: Uuid, id: Uuid, revision: Option<u32>, change: Change) -> Result<Written> {
        if let Some(known) = self.known_writing(user_id, id).await? {
            return Ok(known);
        }
        let space = self.open(user_id, &page_id.to_string(), Role::Editor).await?.space;
        let stored = self.stored(user_id, page_id).await?;
        if revision.is_some_and(|revision| revision != stored.revision) {
            return Err(AppError::MemoConflict);
        }
        let mut pages = mentioned_pages(change.nodes());
        pages.extend(self.pages_in(&stored).await?);
        let titles = self.titles(user_id, &pages).await?;
        let room = MAX_DOCUMENT_BYTES.saturating_sub(stored.size as usize);
        let schema_version = change.version();
        let written = stored.clone().with(move |state, updates| {
            let (names, content) = change.carry_out(&Document::load(state, updates)?, &titles)?;
            if content.len() > room {
                return Err(AppError::MemoDocumentTooLarge);
            }
            Ok((check_update(state, updates, &content)?, names, content))
        });
        let (is_different, block_ids, content) = written.await?;
        if !is_different {
            return Ok(Written {
                revision: stored.revision,
                seq: space.seq,
                block_ids: Vec::new(),
            });
        }
        let update = PageUpdate {
            page_id,
            schema_version,
            content,
        };
        self.store(user_id, &space.user_id, id, &[update], block_ids).await
    }

    pub(in crate::memo) async fn pages_in(&self, stored: &Stored) -> Result<HashSet<Uuid>> {
        let pages = stored
            .clone()
            .with(|state, updates| Ok(mentioned_pages(&Document::load(state, updates)?.nodes())));
        pages.await
    }

    pub(in crate::memo) async fn known_writing(&self, user_id: &str, id: Uuid) -> Result<Option<Written>> {
        let known = sqlx::query_scalar!(
            r#"SELECT response AS "response: Json<Written>" FROM memo_mutation WHERE user_id = ? AND id = ?"#,
            user_id,
            id.to_string()
        );
        Ok(known.fetch_optional(&self.database).await?.map(|Json(written)| written))
    }

    /// Writes all updates of a request, or none of them.
    async fn store(&self, user_id: &str, owner_id: &str, id: Uuid, updates: &[PageUpdate], block_ids: Vec<String>) -> Result<Written> {
        let written = retry_locked(|| self.try_store_writing(user_id, owner_id, id, updates, &block_ids)).await??;
        for update in updates {
            self.projector.schedule(self.clone(), update.page_id);
        }
        Ok(written)
    }

    async fn try_store_writing(
        &self,
        user_id: &str,
        owner_id: &str,
        id: Uuid,
        updates: &[PageUpdate],
        block_ids: &[String],
    ) -> sqlx::Result<Result<Written>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let mut receipts = Vec::with_capacity(updates.len());
        for update in updates {
            match split(update.write(&mut transaction, &mut space, user_id, id).await)? {
                Ok(receipt) => receipts.push(receipt),
                Err(refusal) => return Ok(Err(refusal)),
            }
        }
        let written = Written {
            revision: receipts.last().map_or(0, |receipt| receipt.revision),
            seq: space.seq,
            block_ids: block_ids.to_vec(),
        };
        let response = with_status(&written);
        sqlx::query!(
            "INSERT INTO memo_mutation (user_id, id, response) VALUES (?, ?, ?) ON DUPLICATE KEY UPDATE id = memo_mutation.id",
            user_id,
            id.to_string(),
            Json(response)
        )
        .execute(&mut *transaction)
        .await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        for (update, receipt) in updates.iter().zip(receipts) {
            self.live
                .written(update.page_id, (receipt.revision, receipt.schema_version), &update.content);
        }
        self.tell(&space);
        Ok(Ok(written))
    }
}

/// The table also has what clients have sent as mutations, which all have a status.
pub(super) fn with_status(written: &Written) -> Value {
    let mut response = json!(written);
    response["status"] = json!("applied");
    response
}

impl PageUpdate {
    /// Adds this to its page.
    pub async fn write(&self, connection: &mut MySqlConnection, space: &mut Space, user_id: &str, id: Uuid) -> Result<Receipt> {
        let update = CheckedUpdate {
            id: id.to_string(),
            schema_version: self.schema_version,
            is_from_editor: false,
            content: self.content.clone(),
        };
        update.write(connection, space, user_id, &self.page_id.to_string()).await
    }
}
