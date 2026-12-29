//! Finds blocks in a document by their names, and changes them one by one.

use serde::{Deserialize, Serialize};
use yrs::{XmlElementRef, XmlFragment, XmlFragmentRef, XmlOut};

use super::{
    edit::Editor,
    node::{Node, TEXT},
};

/// Where new blocks go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Start,
    #[default]
    End,
    /// Behind the block with this name. What does not fit into the list of an item goes behind the list.
    After(String),
    /// At the end of what is below the first heading with this text.
    Heading(String),
}

/// There is no such block, or it does not have what should be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing;

/// A block, and everything around it.
struct Found {
    element: XmlElementRef,
    node: Node,
    /// What the block is in, from the outside to the inside, with its place there. The first one is the document.
    around: Vec<Around>,
}

struct Around {
    parent: XmlFragmentRef,
    /// The name of the kind. The document has none.
    kind: String,
    index: u32,
}

impl Editor<'_, '_> {
    /// Goes through the document from the beginning until it meets the block.
    fn find(&self, body: &XmlFragmentRef, id: &str) -> Result<Found, Missing> {
        let transaction = &*self.transaction;
        let mut around = vec![Around {
            parent: body.clone(),
            kind: String::new(),
            index: 0,
        }];
        while let Some(place) = around.last_mut() {
            let Some(child) = place.parent.get(transaction, place.index) else {
                around.pop();
                if let Some(place) = around.last_mut() {
                    place.index += 1;
                }
                continue;
            };
            let XmlOut::Element(element) = child else {
                place.index += 1;
                continue;
            };
            if yrs::Xml::get_attribute(&element, transaction, "id").is_some_and(|name| name == yrs::Out::Any(id.into())) {
                let node = Node::read(transaction, &element);
                return Ok(Found { element, node, around });
            }
            around.push(Around {
                parent: AsRef::<XmlFragmentRef>::as_ref(&element).clone(),
                kind: element.try_tag().map_or_default(|kind| kind.as_ref().to_owned()),
                index: 0,
            });
        }
        Err(Missing)
    }

    /// Puts new blocks somewhere. Items of lists join a list of the same kind, if there is one right there.
    pub fn insert_at(&mut self, body: &XmlFragmentRef, place: &Place, nodes: Vec<Node>) -> Result<(), Missing> {
        let nodes = in_lists(nodes);
        let (parent, index) = match place {
            Place::Start => (body.clone(), 0),
            Place::End => (body.clone(), body.len(self.transaction)),
            Place::Heading(title) => (body.clone(), self.end_of_section(body, title)?),
            Place::After(id) => {
                let mut around = self.find(body, id)?.around;
                // Only lists have items, and only tables have rows, so what is not one of them goes behind the whole.
                while let Some(place) = around.pop_if(|place| !holds_blocks(&place.kind)) {
                    if let [list] = &nodes[..]
                        && *list.kind == place.kind
                        && place.kind.ends_with("List")
                    {
                        self.insert(&place.parent, place.index + 1, &list.children);
                        return Ok(());
                    }
                }
                let place = around.pop().ok_or(Missing)?;
                (place.parent, place.index + 1)
            }
        };
        self.join(&parent, index, nodes);
        Ok(())
    }

    /// Puts blocks between others. A list that comes right behind another one of its kind goes on with it.
    fn join(&mut self, parent: &XmlFragmentRef, index: u32, mut nodes: Vec<Node>) {
        let before = index.checked_sub(1).and_then(|index| parent.get(self.transaction, index));
        if let (Some(XmlOut::Element(before)), Some(first)) = (before, nodes.first())
            && first.kind.ends_with("List")
            && before.try_tag() == Some(&first.kind)
            && ["bulletList", "orderedList", "taskList"].contains(&&*first.kind)
        {
            let list = nodes.remove(0);
            let end = before.len(self.transaction);
            self.insert(before.as_ref(), end, &list.children);
        }
        self.insert(parent, index, &nodes);
    }

    /// The place behind everything that belongs to a heading.
    fn end_of_section(&self, body: &XmlFragmentRef, title: &str) -> Result<u32, Missing> {
        let mut level = None;
        let mut end = 0;
        for (index, child) in body.children(self.transaction).enumerate() {
            if let XmlOut::Element(element) = child
                && element.try_tag().is_some_and(|kind| &**kind == "heading")
            {
                let heading = Node::read(self.transaction, &element);
                let next = heading.number("level").unwrap_or(1);
                match level {
                    Some(level) if next <= level => break,
                    None if text_of(&heading).trim() == title.trim() => level = Some(next),
                    _ => {}
                }
            }
            end = index + 1;
        }
        level.ok_or(Missing)?;
        u32::try_from(end).map_err(|_| Missing)
    }

    /// Takes a block out, and returns it. What cannot be without content goes as well, or gets an empty paragraph.
    pub fn delete(&mut self, body: &XmlFragmentRef, id: &str) -> Result<Node, Missing> {
        let Found { node, mut around, .. } = self.find(body, id)?;
        let kind = around.last().map_or_else(String::new, |place| place.kind.clone());
        while let Some(place) = around.pop() {
            place.parent.remove_range(self.transaction, place.index, 1);
            if place.parent.len(self.transaction) > 0 || place.kind.is_empty() || place.kind == "syncedBlock" {
                break;
            }
            if !matches!(
                &*place.kind,
                "bulletList" | "orderedList" | "taskList" | "blockquote" | "callout" | "tabList" | "table"
            ) {
                self.insert(&place.parent, 0, &[super::parse::paragraph()]);
                break;
            }
        }
        Ok(match &*node.kind {
            "listItem" => Node::new(if kind == "orderedList" { "orderedList" } else { "bulletList" }).containing(vec![node]),
            _ => node,
        })
    }

    /// Replaces the text of a block, and leaves the blocks in it as they are.
    pub fn write_text(&mut self, body: &XmlFragmentRef, id: &str, text: &str) -> Result<(), Missing> {
        let Found { element, node, .. } = self.find(body, id)?;
        let line = match &*node.kind {
            "paragraph" | "heading" | "codeBlock" => element,
            "listItem" | "taskItem" | "details" => match element.get(self.transaction, 0) {
                Some(XmlOut::Element(line)) => line,
                _ => return Err(Missing),
            },
            _ => return Err(Missing),
        };
        self.rewrite_text(&line, text, &*node.kind == "codeBlock");
        Ok(())
    }

    pub fn check(&mut self, body: &XmlFragmentRef, id: &str, is_checked: bool) -> Result<(), Missing> {
        let Found { element, node, .. } = self.find(body, id)?;
        if &*node.kind != "taskItem" {
            return Err(Missing);
        }
        if node.is("checked") != is_checked {
            self.set(&element, "checked", &is_checked.into());
        }
        Ok(())
    }

    /// Puts other blocks into the place of one. If it stays one of the same kind, it only changes and keeps its name. Tells whether the
    /// blocks are new.
    pub fn replace(&mut self, body: &XmlFragmentRef, id: &str, nodes: &[Node]) -> Result<bool, Missing> {
        let Found { element, node, around } = self.find(body, id)?;
        if let [only] = nodes {
            // An item stands in a list of its own when somebody writes it.
            let only = match &only.children[..] {
                [item] if only.kind.ends_with("List") && item.kind.ends_with("Item") => item,
                _ => only,
            };
            if only.kind == node.kind {
                self.update(&element, &node, only);
                return Ok(false);
            }
        }
        if nodes.is_empty() || !around.last().is_some_and(|place| holds_blocks(&place.kind)) {
            return Err(Missing);
        }
        let place = around.last().ok_or(Missing)?;
        place.parent.remove_range(self.transaction, place.index, 1);
        self.insert(&place.parent, place.index, nodes);
        Ok(true)
    }
}

/// Whether any block can stand in a block of this kind.
fn holds_blocks(kind: &str) -> bool {
    matches!(
        kind,
        "" | "blockquote"
            | "callout"
            | "detailsContent"
            | "column"
            | "tab"
            | "tableCell"
            | "tableHeader"
            | "listItem"
            | "taskItem"
            | "syncedBlock"
    )
}

/// Items that were taken out of a list get another one around them.
fn in_lists(nodes: Vec<Node>) -> Vec<Node> {
    let mut lists: Vec<Node> = Vec::new();
    for mut node in nodes {
        match &*node.kind {
            "taskItem" => node = Node::new("taskList").containing(vec![node]),
            "tab" => {
                lists.extend(node.children);
                continue;
            }
            _ => {}
        }
        match lists.last_mut() {
            Some(last)
                if last.kind == node.kind && last.kind.ends_with("List") && &*last.kind != "tabList" && &*last.kind != "columnList" =>
            {
                last.children.extend(node.children);
            }
            _ => lists.push(node),
        }
    }
    lists
}

fn text_of(node: &Node) -> String {
    if &*node.kind == TEXT {
        return node.text.clone();
    }
    node.children.iter().map(text_of).collect()
}
