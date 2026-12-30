//! What of a document everybody may see.

use std::collections::HashMap;

use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    FILE_ADDRESS, PAGE_ADDRESS,
    block::{Titles, called_user, caption, target_of},
    node::{Mark, Node, TEXT},
};

/// Only names a mark that visitors may see. Others, such as those of comments, say something about the people who write.
const MARKS: [&str; 8] = ["link", "bold", "italic", "strike", "underline", "highlight", "textStyle", "code"];
/// What nobody but the editor understands. It may hold anything.
const UNKNOWN: &str = "unsupported";
/// What a date reminds of is only for the user.
const HIDDEN: [&str; 2] = ["reminder", "reminderId"];
const FILE: &str = "fileId";
const PICTURES: [&str; 2] = ["image", "drawing"];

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

/// The file that a link leads to. Texts that were written elsewhere have files only as links.
fn file_of(mark: &Mark) -> Option<Uuid> {
    Uuid::parse_str(mark.string("href")?.strip_prefix(FILE_ADDRESS)?).ok()
}

/// Takes away the files, and returns how many there were. They belong to the user who has sent them. The letters of links stay.
pub fn drop_files(nodes: &mut Vec<Node>) -> usize {
    let mut count = 0;
    nodes.retain_mut(|node| {
        let is_file = node.string(FILE).is_some();
        let links = node.marks.len();
        node.marks.retain(|mark| file_of(mark).is_none());
        count += usize::from(is_file) + links - node.marks.len() + drop_files(&mut node.children);
        !is_file
    });
    count
}

/// What everybody can open instead of a file of the user.
pub struct PublicFile {
    pub address: String,
    pub name: String,
    pub is_picture: bool,
}

/// The files that a document shows, in order.
pub fn shown_files(nodes: &[Node]) -> Vec<Uuid> {
    let mut found = Vec::new();
    for node in nodes {
        found.extend(node.string(FILE).and_then(|id| Uuid::parse_str(id).ok()));
        found.extend(node.marks.iter().filter_map(file_of));
        found.extend(shown_files(&node.children));
    }
    found
}

/// Lets blocks and links lead to what everybody can open instead of their files. Those without such a thing are left to [`drop_files`].
pub fn replace_files(nodes: &mut [Node], files: &HashMap<Uuid, PublicFile>) {
    for node in nodes {
        replace_files(&mut node.children, files);
        for mark in &mut node.marks {
            if let Some(file) = file_of(mark).and_then(|id| files.get(&id)) {
                mark.attributes.insert("href".to_owned(), json!(file.address));
            }
        }
        let id = node.string(FILE).and_then(|id| Uuid::parse_str(id).ok());
        let Some(file) = id.and_then(|id| files.get(&id)) else { continue };
        node.attributes.remove(FILE);
        node.attributes.insert("url".to_owned(), json!(file.address));
        // Only pictures can be shown as such. Everything else is a link, which needs a name.
        if !(file.is_picture && PICTURES.contains(&&*node.kind)) {
            let name = match caption(node) {
                "" => file.name.clone(),
                name => name.to_owned(),
            };
            node.kind = "file".into();
            node.attributes.insert("name".to_owned(), json!(name));
        }
    }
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
