use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    MAX_BLOCKS,
    node::{Node, TEXT},
};
use crate::{
    memo::{
        schedule::{Origin, Wanted},
        source::Moment,
    },
    text::truncated,
};

/// What the database takes as the name of a block. Clients use a UUID.
const MAX_ID_BYTES: usize = 36;
/// How long the id of a user can be.
const MAX_USER_BYTES: usize = 36;
const MAX_TAG_CHARS: usize = 100;
const MAX_REMINDERS: usize = 100;

/// The titles of pages that a text mentions. Without them, a mention is empty.
pub type Titles = HashMap<String, String>;

/// Something in a page that has a name, such as a paragraph or an item of a list.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub id: String,
    /// The block that this one is in, unless it is right on the page.
    pub parent_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    /// What is written in the block itself, without the blocks in it.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_checked: Option<bool>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub props: Map<String, Value>,
}

/// A page that a block points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The block that has the link, if it is in one.
    pub block_id: Option<String>,
    pub page_id: Uuid,
    /// The place on the page.
    pub target_block_id: Option<Uuid>,
    /// Shows what the other block has, instead of only leading there.
    pub is_synced: bool,
}

/// What a document has in it, in the order of reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    /// The files that it shows.
    pub files: HashSet<Uuid>,
    pub tags: BTreeSet<String>,
    /// Where the links to other sites lead.
    pub addresses: BTreeSet<String>,
    /// Dates that tell somebody when they are there.
    pub reminders: Vec<Wanted>,
    /// Whom the text calls, each with the block where it does.
    pub mentions: BTreeSet<(String, String)>,
}

/// Some numbers about a text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TextDigest {
    task_count: usize,
    done_count: usize,
    file_count: usize,
    /// The first picture.
    image_id: Option<Uuid>,
}

struct Reader<'a> {
    titles: &'a Titles,
    known: HashSet<String>,
    outline: Outline,
}

impl Outline {
    /// Lists the blocks of a document. Wrappers, such as the list around its items, are not among them.
    pub fn read(nodes: &[Node], titles: &Titles) -> Self {
        let mut reader = Reader {
            titles,
            known: HashSet::new(),
            outline: Self::default(),
        };
        reader.read_all(nodes, None, "");
        reader.outline
    }

    /// Everything that is written, for the search, with the addresses at the end.
    pub fn text(&self) -> String {
        let lines = self.blocks.iter().flat_map(|block| {
            let address = block.props.get("url").and_then(Value::as_str);
            [Some(&*block.text), address].into_iter().flatten().filter(|text| !text.is_empty())
        });
        let lines = lines.chain(self.addresses.iter().map(String::as_str));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// What lists say about the text besides its beginning.
    pub fn digest(&self) -> Option<TextDigest> {
        let tasks: Vec<_> = self.blocks.iter().filter_map(|block| block.is_checked).collect();
        let file_id = |block: &Block| Uuid::parse_str(block.props.get("fileId")?.as_str()?).ok();
        let mut pictures = self.blocks.iter().filter(|block| matches!(&*block.kind, "image" | "drawing"));
        let digest = TextDigest {
            task_count: tasks.len(),
            done_count: tasks.iter().filter(|is_checked| **is_checked).count(),
            file_count: self.blocks.iter().filter(|block| file_id(block).is_some()).count(),
            image_id: pictures.find_map(file_id),
        };
        (digest != TextDigest::default()).then_some(digest)
    }

    /// The beginning of the text, for lists of pages.
    pub fn snippet(&self, max_chars: usize) -> String {
        let words = self.blocks.iter().flat_map(|block| block.text.split_whitespace());
        let mut snippet = String::new();
        let mut left = max_chars;
        for word in words {
            let separator = if snippet.is_empty() { "" } else { " " };
            let length = separator.len() + word.chars().count();
            if length > left {
                // A word that is longer than everything else would leave nothing to see.
                if snippet.is_empty() {
                    snippet.extend(word.chars().take(left));
                }
                break;
            }
            snippet.push_str(separator);
            snippet.push_str(word);
            left -= length;
        }
        snippet
    }
}

impl Reader<'_> {
    fn read_all(&mut self, nodes: &[Node], parent_id: Option<&str>, list: &str) {
        for node in nodes {
            self.read(node, parent_id, list);
        }
    }

    fn read(&mut self, node: &Node, parent_id: Option<&str>, list: &str) {
        let Some(id) = node.string("id") else {
            // Letters that are not in any block cannot be written with the editor.
            self.read_all(&node.children, parent_id, &node.kind);
            return;
        };
        if self.outline.blocks.len() >= MAX_BLOCKS {
            return;
        }
        let id = self.name(id);
        // What an item begins with is the text of the item, and not another block.
        let (own, below) = match &*node.kind {
            "listItem" | "taskItem" | "details" => node.children.split_at(node.children.len().min(1)),
            "table" => (&node.children[..], &[][..]),
            _ if node.children.iter().any(is_inline) => (&node.children[..], &[][..]),
            _ => (&[][..], &node.children[..]),
        };
        let mut props = node.attributes.clone();
        for name in ["id", "checked"] {
            props.shift_remove(name);
        }
        let kind = match (&*node.kind, list) {
            ("listItem", "orderedList") => "orderedListItem",
            ("listItem", _) => "bulletListItem",
            (kind, _) => kind,
        };
        let text = if kind == "table" {
            let rows: Vec<Vec<_>> = own
                .iter()
                .map(|row| row.children.iter().map(|cell| self.lines(cell)).collect())
                .collect();
            let text = rows.iter().map(|row| row.join("\t")).collect::<Vec<_>>().join("\n");
            props.insert("rows".to_owned(), json!(rows));
            text
        } else {
            let mut text = String::new();
            for node in own {
                self.write(node, &mut text);
            }
            if own.is_empty() {
                text.push_str(caption(node));
            }
            text
        };
        self.find_links(node, own, &id);
        self.outline.files.extend(files_of(node));
        self.outline.blocks.push(Block {
            id: id.clone(),
            parent_id: parent_id.map(str::to_owned),
            kind: kind.to_owned(),
            text,
            is_checked: (kind == "taskItem").then(|| node.is("checked")),
            props,
        });
        self.read_all(below, Some(&id), &node.kind);
    }

    /// Two devices that split a block at the same time, or a program that copies one, can leave a name twice. The second gets one that is
    /// always the same for this place.
    fn name(&mut self, id: &str) -> String {
        let mut name = id.to_owned();
        let mut attempt = 0;
        while name.is_empty() || name.len() > MAX_ID_BYTES || self.known.contains(&name) {
            attempt += 1;
            let digest = Sha256::digest(format!("{id}#{attempt}"));
            name = uuid::Builder::from_custom_bytes(digest[..16].try_into().expect("a digest is longer"))
                .into_uuid()
                .to_string();
        }
        self.known.insert(name.clone());
        name
    }

    /// The text of something that may have several paragraphs, such as a cell of a table.
    fn lines(&self, node: &Node) -> String {
        if node.children.iter().any(is_inline) {
            let mut text = String::new();
            self.write(node, &mut text);
            return text;
        }
        let lines = node.children.iter().map(|child| self.lines(child));
        lines.filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
    }

    fn write(&self, node: &Node, text: &mut String) {
        match &*node.kind {
            TEXT => text.push_str(&node.text),
            "hardBreak" => text.push('\n'),
            "inlineMath" | "blockMath" => text.push_str(node.string("latex").unwrap_or_default()),
            "tag" => {
                text.push('#');
                text.push_str(node.string("name").unwrap_or_default());
            }
            "dateMention" => text.push_str(&period(node)),
            "pageMention" => text.push_str(title_of(node, self.titles).unwrap_or_default()),
            _ => node.children.iter().for_each(|child| self.write(child, text)),
        }
    }

    fn find_links(&mut self, block: &Node, own: &[Node], block_id: &str) {
        let mut open: Vec<_> = own.iter().rev().collect();
        self.add_link(block, block_id);
        while let Some(node) = open.pop() {
            self.add_link(node, block_id);
            let address = node
                .marks
                .iter()
                .find(|mark| mark.kind == "link")
                .and_then(|mark| mark.string("href"));
            if let Some(user) = address.and_then(called_user) {
                self.outline.mentions.insert((block_id.to_owned(), user.to_owned()));
            }
            if let Some(address) = address.filter(|address| address.starts_with("http")) {
                self.outline.addresses.insert(address.to_owned());
            }
            if &*node.kind == "tag"
                && let Some(name) = node.string("name").filter(|name| !name.is_empty())
            {
                self.outline.tags.insert(truncated(name, MAX_TAG_CHARS));
            }
            if &*node.kind == "dateMention" {
                self.add_reminder(node, block_id);
            }
            open.extend(node.children.iter().rev());
        }
    }

    fn add_reminder(&mut self, node: &Node, block_id: &str) {
        let reminder = node.attributes.get("reminder").filter(|reminder| !reminder.is_null());
        let reminder = reminder.and_then(|reminder| serde_json::from_value(reminder.clone()).ok());
        let from = node.string("from").and_then(|from| Moment::try_from(from.to_owned()).ok());
        let (Some(reminder), Some(from)) = (reminder, from) else { return };
        let reminders = &mut self.outline.reminders;
        if reminders.len() >= MAX_REMINDERS {
            return;
        }
        // Clients that copy a block may leave the name as it is.
        let is_free = |name: &str| {
            !reminders
                .iter()
                .any(|known| matches!(&known.origin, Origin::Block(_, other) if other == name))
        };
        let name = node
            .string("reminderId")
            .filter(|name| !name.is_empty() && is_free(name))
            .map_or_else(|| format!("{block_id}/{}", reminders.len()), str::to_owned);
        reminders.push(Wanted {
            origin: Origin::Block(block_id.to_owned(), name),
            from,
            time_zone: node.string("timeZone").map(str::to_owned),
            reminder,
        });
    }

    fn add_link(&mut self, node: &Node, block_id: &str) {
        let Some((page_id, target_block_id)) = target_of(node) else {
            return;
        };
        let link = Link {
            block_id: Some(block_id.to_owned()),
            page_id,
            target_block_id,
            is_synced: &*node.kind == "syncedBlock",
        };
        // A link whose letters look different comes in several parts.
        if self.outline.links.last() != Some(&link) {
            self.outline.links.push(link);
        }
    }
}

/// What stands below a picture, and what others are called.
pub fn caption(node: &Node) -> &str {
    let name = match &*node.kind {
        "image" | "video" | "audio" => "caption",
        "file" | "map" => "name",
        "bookmark" => "title",
        _ => return "",
    };
    node.string(name).unwrap_or_default()
}

/// The files that a block shows. A drawing also keeps what it was drawn with.
fn files_of(node: &Node) -> impl Iterator<Item = Uuid> {
    let names: &[&str] = match &*node.kind {
        "image" | "video" | "audio" | "file" => &["fileId"],
        "drawing" => &["fileId", "sourceFileId"],
        _ => &[],
    };
    names.iter().filter_map(|name| Uuid::parse_str(node.string(name)?).ok())
}

/// Gives tags another name, or takes them out of the text.
pub fn exchange_tags(nodes: &mut Vec<Node>, names: &[String], new: Option<&str>) {
    nodes.retain_mut(|node| {
        let is_meant = &*node.kind == "tag"
            && node
                .string("name")
                .is_some_and(|tag| names.iter().any(|name| name.to_lowercase() == tag.to_lowercase()));
        if let Some(new) = new.filter(|_| is_meant) {
            node.attributes.insert("name".to_owned(), json!(new));
        }
        exchange_tags(&mut node.children, names, new);
        !is_meant || new.is_some()
    });
}

/// The page that something points to, and the place on it.
pub fn target_of(node: &Node) -> Option<(Uuid, Option<Uuid>)> {
    let id = |name: &str| node.string(name).and_then(|id| Uuid::parse_str(id).ok());
    match &*node.kind {
        "pageMention" | "pageLink" | "childPage" => Some((id("pageId")?, id("blockId"))),
        "syncedBlock" => Some((id("sourcePageId")?, id("sourceBlockId"))),
        TEXT => node
            .marks
            .iter()
            .find(|mark| mark.kind == "link")
            .and_then(|mark| parse_address(mark.string("href")?)),
        _ => None,
    }
}

/// Whom a link calls. Names that could never be one of a user are left out.
pub fn called_user(address: &str) -> Option<&str> {
    let id = address.strip_prefix(super::USER_ADDRESS)?;
    (!id.is_empty() && id.len() <= MAX_USER_BYTES).then_some(id)
}

/// Reads the address of a page in the application. Clients leave out the site, so that it works on every one.
fn parse_address(address: &str) -> Option<(Uuid, Option<Uuid>)> {
    let place = address.strip_prefix(super::PAGE_ADDRESS)?;
    let (page_id, block_id) = place
        .split_once('#')
        .map_or((place, None), |(page_id, block_id)| (page_id, Some(block_id)));
    Some((Uuid::parse_str(page_id).ok()?, block_id.and_then(|id| Uuid::parse_str(id).ok())))
}

pub fn title_of<'a>(node: &Node, titles: &'a Titles) -> Option<&'a str> {
    let (page_id, _) = target_of(node)?;
    titles.get(&page_id.to_string()).map(String::as_str)
}

/// When something is, as it was written, such as `2027-02-03`.
pub fn period(node: &Node) -> String {
    let [from, to] = ["from", "to"].map(|name| node.string(name).unwrap_or_default());
    if to.is_empty() { from.to_owned() } else { format!("{from} ~ {to}") }
}

/// Whether something stands in a line of text.
pub fn is_inline(node: &Node) -> bool {
    matches!(
        &*node.kind,
        TEXT | "hardBreak" | "inlineMath" | "tag" | "dateMention" | "pageMention"
    )
}

/// All pages that a document names.
pub fn mentioned_pages(nodes: &[Node]) -> HashSet<Uuid> {
    let mut pages = HashSet::new();
    let mut open: Vec<_> = nodes.iter().collect();
    while let Some(node) = open.pop() {
        pages.extend(target_of(node).map(|(page_id, _)| page_id));
        open.extend(&node.children);
    }
    pages
}
