use std::thread;

use yrs::{
    Doc, ReadTxn, StateVector, Transact, Update, WriteTxn, XmlFragment, XmlFragmentRef, XmlOut,
    updates::{decoder::Decode, encoder::Encode},
};

use super::{MAX_BLOCKS, ROOT, block::Titles, edit::Editor, node::Node, scan};
use crate::error::AppError;

/// How deep the parts of a document may lie in each other. A list in a list takes two of them.
const MAX_DEPTH: usize = 200;
/// Deleting parts that lie in each other takes stack for each of them. A whole update can consist of nothing else, and this is enough for
/// that. Only what is used takes memory.
const STACK_BYTES: usize = 256 * 1024 * 1024;

/// Something that is stored cannot be read anymore.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the document cannot be read")]
pub struct Unreadable;

/// Why an update cannot be stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Invalid,
    /// It builds on others that never arrived.
    Behind,
    TooLarge,
}

/// The text of a page, put together from what was stored.
pub struct Document {
    doc: Doc,
    body: XmlFragmentRef,
}

/// How large a document is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Extent {
    blocks: usize,
    depth: usize,
}

impl From<Unreadable> for AppError {
    fn from(error: Unreadable) -> Self {
        Self::InternalError(error.into())
    }
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Invalid => Self::MemoInvalidUpdate,
            Refusal::Behind => Self::MemoDocumentBehind,
            Refusal::TooLarge => Self::MemoDocumentTooLarge,
        }
    }
}

/// Finds out whether an update can become a part of a document, and whether that changes anything. One that was sent before does not.
/// Everything that is stored has passed this.
pub fn check_update(state: &[u8], updates: &[Vec<u8>], update: &[u8]) -> Result<bool, Refusal> {
    if !scan::is_harmless(update) {
        return Err(Refusal::Invalid);
    }
    let check = || {
        let document = Document::load(state, updates).map_err(|Unreadable| Refusal::Invalid)?;
        let before = (document.extent(), document.doc.transact().snapshot());
        document.apply(update).map_err(|Unreadable| Refusal::Invalid)?;
        if document.doc.transact().has_missing_updates() {
            return Err(Refusal::Behind);
        }
        if document.doc.transact().snapshot() == before.1 {
            return Ok(false);
        }
        let (before, after) = (before.0, document.extent());
        // Whoever has too much already has to be able to delete some of it.
        let is_too_large =
            (after.blocks > MAX_BLOCKS && after.blocks > before.blocks) || (after.depth > MAX_DEPTH && after.depth > before.depth);
        if is_too_large { Err(Refusal::TooLarge) } else { Ok(true) }
    };
    thread::scope(|scope| {
        let thread = thread::Builder::new().stack_size(STACK_BYTES).spawn_scoped(scope, check);
        // It ends in a panic when the update contradicts itself or the document.
        thread.map_err(|_| Refusal::Invalid)?.join().unwrap_or(Err(Refusal::Invalid))
    })
}

impl Document {
    pub fn load(state: &[u8], updates: &[Vec<u8>]) -> Result<Self, Unreadable> {
        let doc = Doc::new();
        let body = doc.transact_mut().get_or_insert_xml_fragment(ROOT);
        let document = Self { doc, body };
        for update in [state].into_iter().chain(updates.iter().map(Vec::as_slice)) {
            document.apply(update)?;
        }
        Ok(document)
    }

    fn apply(&self, update: &[u8]) -> Result<(), Unreadable> {
        let update = Update::decode_v1(update).map_err(|_| Unreadable)?;
        self.doc.transact_mut().apply_update(update).map_err(|_| Unreadable)
    }

    /// Changes something, and tells what others need to know of it.
    pub fn change<T>(&self, titles: &Titles, change: impl FnOnce(&mut Editor<'_, '_>, &XmlFragmentRef) -> T) -> (T, Vec<u8>) {
        let mut transaction = self.doc.transact_mut();
        let mut editor = Editor {
            transaction: &mut transaction,
            titles,
            is_exact: false,
        };
        let result = change(&mut editor, &self.body);
        (result, transaction.encode_update_v1())
    }

    /// Everything as one update.
    pub fn encode(&self) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(&StateVector::default())
    }

    /// What somebody does not have yet, who has told what they have.
    pub fn encode_since(&self, state_vector: &StateVector) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(state_vector)
    }

    /// How much there is from everybody who has written something.
    pub fn state_vector(&self) -> Vec<u8> {
        self.doc.transact().state_vector().encode_v1()
    }

    pub fn nodes(&self) -> Vec<Node> {
        Node::read_all(&self.doc.transact(), &self.body)
    }

    /// Goes through everything without calling itself, because the depth is not known yet.
    fn extent(&self) -> Extent {
        let transaction = self.doc.transact();
        let mut extent = Extent::default();
        let mut open: Vec<_> = self.body.children(&transaction).map(|child| (child, 1)).collect();
        while let Some((node, depth)) = open.pop() {
            extent.depth = extent.depth.max(depth);
            if let XmlOut::Element(element) = node {
                extent.blocks += usize::from(yrs::Xml::get_attribute(&element, &transaction, "id").is_some());
                open.extend(element.children(&transaction).map(|child| (child, depth + 1)));
            }
        }
        extent
    }
}

/// Reads what a client says that it has. It may claim to know billions of others, so only as many as fit are taken.
pub fn decode_state_vector(bytes: &[u8]) -> Option<StateVector> {
    // Each entry takes two bytes at least. The number of them comes first, seven bits in every byte.
    let mut count = 0;
    for (index, byte) in bytes.iter().take(5).enumerate() {
        count |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            break;
        }
    }
    (count <= bytes.len() / 2).then(|| StateVector::decode_v1(bytes).ok())?
}
