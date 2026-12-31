use std::{collections::BTreeMap, sync::Arc};

use serde_json::{Map, Value};
use yrs::{Any, Out, ReadTxn, Text, Xml, XmlElementRef, XmlFragment, XmlOut, XmlTextRef, types::Attrs, types::text::YChange};

use super::{BASIC_VERSION, SCHEMA_VERSION};

/// The name of letters among the names of nodes.
pub const TEXT: &str = "text";

/// The marks from the outside to the inside. The document stores them without an order.
const MARKS: [&str; 8] = ["link", "bold", "italic", "strike", "underline", "highlight", "textStyle", "code"];

/// A part of a document, as the editor knows it. `contract/memo/schema.json` has all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub kind: Arc<str>,
    pub attributes: Map<String, Value>,
    pub children: Vec<Self>,
    /// Only letters have a text and marks.
    pub text: String,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: String,
    pub attributes: Map<String, Value>,
}

/// What only editors from the third version on know. A map is a block, and any text may have a direction.
const MAP: &str = "map";
const DIRECTION: &str = "dir";
const MAP_VERSION: u16 = 3;
/// What only editors from the fourth version on know. A map shows a place by the number that Apple has for it.
pub const PLACE_ID: &str = "placeId";

/// The blocks that have a name of their own. The others only hold them together.
const NAMED: [&str; 27] = [
    "paragraph",
    "heading",
    "blockquote",
    "callout",
    "horizontalRule",
    "codeBlock",
    "blockMath",
    "listItem",
    "taskItem",
    "details",
    "tabList",
    "tab",
    "table",
    "tableOfContents",
    "breadcrumb",
    "childPage",
    "pageLink",
    "syncedBlock",
    "image",
    "video",
    "audio",
    "file",
    "drawing",
    "bookmark",
    "embed",
    "map",
    "unsupported",
];

impl Node {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            ..Self::default()
        }
    }

    pub fn letters(text: &str, marks: Vec<Mark>) -> Self {
        Self {
            text: text.to_owned(),
            marks,
            ..Self::new(TEXT)
        }
    }

    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.attributes.insert(name.to_owned(), value);
        self
    }

    pub fn containing(mut self, children: Vec<Self>) -> Self {
        self.children = children;
        self
    }

    /// Whether this can be found by a name, as `contract/memo/schema.json` has it.
    pub fn has_name(&self) -> bool {
        NAMED.contains(&&*self.kind)
    }

    /// Reads everything below a place. Documents that lie deeper than this server can handle were refused when they were stored.
    pub fn read_all<T: ReadTxn>(transaction: &T, parent: &impl XmlFragment) -> Vec<Self> {
        let mut nodes = Vec::new();
        for child in parent.children(transaction) {
            match child {
                XmlOut::Element(element) => nodes.push(Self::read(transaction, &element)),
                XmlOut::Text(text) => read_text(transaction, &text, &mut nodes),
                XmlOut::Fragment(_) => {}
            }
        }
        nodes
    }

    pub fn read<T: ReadTxn>(transaction: &T, element: &XmlElementRef) -> Self {
        let attributes = element.attributes(transaction).filter_map(|(name, value)| match value {
            Out::Any(value) => Some((name.to_owned(), to_json(&value)?)),
            _ => None,
        });
        Self {
            kind: element.try_tag().cloned().unwrap_or_default(),
            // The document has them in no order.
            attributes: attributes.collect::<BTreeMap<_, _>>().into_iter().collect(),
            children: Self::read_all(transaction, element),
            ..Self::default()
        }
    }

    pub fn string(&self, name: &str) -> Option<&str> {
        self.attributes.get(name)?.as_str()
    }

    pub fn number(&self, name: &str) -> Option<u64> {
        self.attributes.get(name)?.as_u64()
    }

    pub fn is(&self, name: &str) -> bool {
        self.attributes.get(name).and_then(Value::as_bool).unwrap_or_default()
    }
}

/// Which version of the contract an editor has to know for some nodes. The hub itself asks for no more than that, so that editors of
/// the versions before go on working with whatever they can read.
pub fn version_for(nodes: &[Node]) -> u16 {
    let versions = nodes.iter().map(|node| {
        let own = if &*node.kind == MAP && node.attributes.contains_key(PLACE_ID) {
            SCHEMA_VERSION
        } else if &*node.kind == MAP || node.attributes.contains_key(DIRECTION) {
            MAP_VERSION
        } else {
            BASIC_VERSION
        };
        own.max(version_for(&node.children))
    });
    versions.max().unwrap_or(BASIC_VERSION)
}

impl Mark {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            attributes: Map::new(),
        }
    }

    pub fn with(mut self, name: &str, value: Value) -> Self {
        self.attributes.insert(name.to_owned(), value);
        self
    }

    pub fn string(&self, name: &str) -> Option<&str> {
        self.attributes.get(name)?.as_str()
    }
}

pub fn read_text<T: ReadTxn>(transaction: &T, text: &XmlTextRef, nodes: &mut Vec<Node>) {
    for part in text.diff(transaction, YChange::identity) {
        if let Out::Any(Any::String(letters)) = part.insert {
            nodes.push(Node {
                kind: TEXT.into(),
                text: letters.as_ref().to_owned(),
                marks: part.attributes.map_or_default(|attributes| read_marks(&attributes)),
                ..Node::default()
            });
        }
    }
}

fn read_marks(attributes: &Attrs) -> Vec<Mark> {
    let mut marks: Vec<_> = attributes
        .iter()
        .filter(|(_, value)| !matches!(value, Any::Null | Any::Undefined))
        .map(|(name, value)| Mark {
            // Marks that may cover the same letters twice have a number after their name.
            kind: name.split_once("--").map_or(&**name, |(kind, _)| kind).to_owned(),
            attributes: match to_json(value) {
                Some(Value::Object(attributes)) => attributes,
                _ => Map::new(),
            },
        })
        .collect();
    sort_marks(&mut marks);
    marks
}

/// Puts marks into the order in which they are written. Those that are not known come last.
pub fn sort_marks(marks: &mut [Mark]) {
    let place = |mark: &Mark| MARKS.iter().position(|known| *known == mark.kind).unwrap_or(MARKS.len());
    marks.sort_by(|one, other| place(one).cmp(&place(other)).then_with(|| one.kind.cmp(&other.kind)));
}

/// What is `null` for the editor is the same as what is not there.
fn to_json(value: &Any) -> Option<Value> {
    if matches!(value, Any::Null | Any::Undefined) {
        return None;
    }
    serde_json::to_value(value).ok()
}
