//! What of a document everybody may see.

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    PAGE_ADDRESS,
    block::{Titles, called_user, target_of},
    node::{Mark, Node, TEXT},
};

/// Only names a mark that visitors may see. Others, such as those of comments, say something about the people who write.
const MARKS: [&str; 8] = ["link", "bold", "italic", "strike", "underline", "highlight", "textStyle", "code"];
/// What nobody but the editor understands. It may hold anything.
const UNKNOWN: &str = "unsupported";
/// What a date reminds of is only for the user.
const HIDDEN: [&str; 2] = ["reminder", "reminderId"];

/// Takes away what leads to pages that are not public. Letters of a link stay, but the name of a page is gone.
pub fn keep_public(nodes: &mut Vec<Node>, public: &Titles) {
    nodes.retain_mut(|node| {
        if &*node.kind == TEXT {
            node.marks
                .retain(|mark| MARKS.contains(&&*mark.kind) && !calls(mark) && page_of(mark).is_none_or(|id| public.contains_key(&id)));
            return true;
        }
        if &*node.kind == UNKNOWN || target_of(node).is_some_and(|(id, _)| !public.contains_key(&id.to_string())) {
            return false;
        }
        for name in HIDDEN {
            node.attributes.remove(name);
        }
        keep_public(&mut node.children, public);
        true
    });
}

/// Whether a link calls somebody. Visitors see the name in the text, but not who that is.
fn calls(mark: &Mark) -> bool {
    mark.string("href").and_then(called_user).is_some()
}

/// The page that a link leads to. Addresses that nobody can read lead nowhere.
fn page_of(mark: &Mark) -> Option<String> {
    let place = mark.string("href")?.strip_prefix(PAGE_ADDRESS)?;
    let id = place.split(['#', '?', '/']).next().unwrap_or_default();
    Some(Uuid::parse_str(id).map_or_else(|_| id.to_owned(), |id| id.to_string()))
}

/// Takes away the files, and returns how many there were. They belong to the user who has sent them.
pub fn drop_files(nodes: &mut Vec<Node>) -> usize {
    let mut count = 0;
    nodes.retain_mut(|node| {
        let is_file = node.string("fileId").is_some();
        count += usize::from(is_file) + drop_files(&mut node.children);
        !is_file
    });
    count
}

/// Writes a document as the editor does. What leads to another page also has the title of that.
pub fn to_json(nodes: &[Node], titles: &Titles) -> Value {
    nodes.iter().map(|node| node_to_json(node, titles)).collect()
}

fn node_to_json(node: &Node, titles: &Titles) -> Value {
    let mut json = Map::from_iter([("type".to_owned(), json!(&*node.kind))]);
    if &*node.kind == TEXT {
        json.insert("text".to_owned(), json!(node.text));
        let marks: Vec<_> = node.marks.iter().map(mark_to_json).collect();
        if !marks.is_empty() {
            json.insert("marks".to_owned(), marks.into());
        }
        return json.into();
    }
    let mut attributes = node.attributes.clone();
    if let Some(title) = target_of(node).and_then(|(id, _)| titles.get(&id.to_string())) {
        attributes.insert("title".to_owned(), json!(title));
    }
    if !attributes.is_empty() {
        json.insert("attrs".to_owned(), attributes.into());
    }
    if !node.children.is_empty() {
        json.insert("content".to_owned(), to_json(&node.children, titles));
    }
    json.into()
}

fn mark_to_json(mark: &Mark) -> Value {
    if mark.attributes.is_empty() {
        json!({ "type": mark.kind })
    } else {
        json!({ "type": mark.kind, "attrs": mark.attributes })
    }
}
