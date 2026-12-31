//! Writes documents as Markdown, for programs and for people who take their memos elsewhere.

use std::fmt::Write;

use url::Url;

use super::{
    FILE_ADDRESS, PAGE_ADDRESS,
    block::{Titles, caption, period, target_of, title_of},
    node::{Mark, Node, PLACE_ID, TEXT},
    parse::{TAGS, is_tag},
};
use crate::text::one_line;

/// What a mention says when nobody may see the title of the page, or it is gone.
pub const UNKNOWN_PAGE: &str = "페이지";
/// The title of a link that a quote begins with, when both of them stand for a card. Other applications show the quote.
pub const CARD: &str = "bookmark";
const MIN_FENCE: usize = 3;
const APPLE_MAPS: &str = "https://maps.apple.com/place";

pub fn write(nodes: &[Node], titles: &Titles) -> String {
    let mut text = Writer { titles }.blocks(nodes);
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// Writes parts of documents. Pages that are named get their titles.
pub struct Writer<'a> {
    pub titles: &'a Titles,
}

impl Writer<'_> {
    /// Writes blocks below each other, with an empty line between them.
    fn blocks(&self, nodes: &[Node]) -> String {
        let blocks = nodes.iter().map(|node| self.block(node));
        blocks.filter(|block| !block.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// What can be seen of something in a document, even if it is only a part of a block. Two that look the same are the same.
    pub fn part(&self, node: &Node) -> String {
        match &*node.kind {
            "taskItem" => format!("[{}] {}", if node.is("checked") { "x" } else { " " }, self.blocks(&node.children)),
            "listItem" => self.blocks(&node.children),
            "tableRow" => self.row(node).join("|"),
            _ if super::block::is_inline(node) => self.inline(std::slice::from_ref(node)),
            _ => self.block(node),
        }
    }

    fn block(&self, node: &Node) -> String {
        match &*node.kind {
            "heading" => {
                let level = node.number("level").unwrap_or(1).clamp(1, 6);
                format!("{} {}", "#".repeat(usize::try_from(level).unwrap_or(1)), self.line(&node.children))
            }
            "blockquote" => prefix(&self.blocks(&node.children), "> ", "> "),
            "callout" => {
                let icon = node.attributes.get("icon").and_then(|icon| icon["value"].as_str());
                let content = self.blocks(&node.children);
                prefix(
                    &icon.map_or_else(|| content.clone(), |icon| format!("{icon} {content}")),
                    "> ",
                    "> ",
                )
            }
            "horizontalRule" => "---".to_owned(),
            "codeBlock" => {
                let code: String = node.children.iter().map(|child| child.text.as_str()).collect();
                let fence = "`".repeat(MIN_FENCE.max(longest_run(&code, '`') + 1));
                format!("{fence}{}\n{code}\n{fence}", node.string("language").unwrap_or_default())
            }
            "blockMath" => format!("$$\n{}\n$$", node.string("latex").unwrap_or_default()),
            "bulletList" | "orderedList" | "taskList" => self.list(node),
            "details" => {
                let (summary, content) = node.children.split_at(node.children.len().min(1));
                let summary = summary.first().map_or_default(|summary| self.inline(&summary.children));
                let content: Vec<_> = content.iter().map(|content| self.blocks(&content.children)).collect();
                format!("<details>\n<summary>{summary}</summary>\n\n{}\n\n</details>", content.join("\n\n"))
            }
            "table" => self.table(node),
            "childPage" | "pageLink" => self.page_link(node),
            "bookmark" => card(node),
            "image" | "video" | "audio" | "file" | "drawing" | "embed" | "map" => media(node),
            "syncedBlock" if node.children.is_empty() => self.page_link(node),
            "columnList" | "column" | "tabList" | "tab" | "syncedBlock" => self.tagged(node),
            // Clients make these from the rest of the page.
            "tableOfContents" | "breadcrumb" | "unsupported" => String::new(),
            _ if node.children.iter().any(super::block::is_inline) => self.inline(&node.children),
            _ => self.blocks(&node.children),
        }
    }

    /// Writes a block that Markdown has no signs for between two tags, so that it can be read again. Others show what is in it.
    fn tagged(&self, node: &Node) -> String {
        let Some((tag, _)) = TAGS.iter().find(|(_, kind)| **kind == *node.kind) else {
            return self.blocks(&node.children);
        };
        let attribute = match &*node.kind {
            "tab" => node.string("title").map(|title| format!(" title=\"{}\"", quote(title))),
            "column" => node.attributes.get("width").map(|width| format!(" width=\"{width}\"")),
            _ => None,
        };
        let content = self.blocks(&node.children);
        format!("<{tag}{}>\n\n{content}\n\n</{tag}>", attribute.unwrap_or_default())
    }

    fn list(&self, list: &Node) -> String {
        let is_loose = list
            .children
            .iter()
            .any(|item| item.children.iter().filter(|child| &*child.kind == "paragraph").count() > 1);
        let start = list.number("start").unwrap_or(1);
        let items = list.children.iter().zip(start..).map(|(item, number)| {
            let marker = match &*list.kind {
                "orderedList" => format!("{number}. "),
                "taskList" if item.is("checked") => "- [x] ".to_owned(),
                "taskList" => "- [ ] ".to_owned(),
                _ => "- ".to_owned(),
            };
            // What belongs to an item begins below its text. The box of a task is a part of that text.
            let indent = if &*list.kind == "orderedList" { marker.len() } else { 2 };
            let (first, rest) = item.children.split_at(item.children.len().min(1));
            let mut content = self.blocks(first);
            let mut separator = if is_loose { "\n\n" } else { "\n" };
            for child in rest {
                if !matches!(&*child.kind, "bulletList" | "orderedList" | "taskList") {
                    separator = "\n\n";
                }
                content.push_str(separator);
                content.push_str(&self.block(child));
            }
            prefix(&content, &marker, &" ".repeat(indent))
        });
        items.collect::<Vec<_>>().join(if is_loose { "\n\n" } else { "\n" })
    }

    fn table(&self, table: &Node) -> String {
        let rows: Vec<Vec<String>> = table.children.iter().map(|row| self.row(row)).collect();
        let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
        if columns == 0 {
            return String::new();
        }
        let mut text = String::new();
        for (index, row) in rows.iter().enumerate() {
            let cells = (0..columns).map(|column| row.get(column).map_or("", String::as_str));
            for cell in cells {
                let _ = write!(text, "| {cell} ");
            }
            text.push('|');
            // The first row is always the head, even if the table has none.
            if index == 0 {
                let _ = write!(text, "\n{}|", "| --- ".repeat(columns));
            }
            text.push('\n');
        }
        text.trim_end().to_owned()
    }

    fn row(&self, row: &Node) -> Vec<String> {
        let mut cells = Vec::new();
        for cell in &row.children {
            let content = self
                .blocks(&cell.children)
                .replace("\\\n", "<br>")
                .replace("\n\n", "<br>")
                .replace('\n', "<br>");
            cells.push(content.replace('|', "\\|"));
            // Cells that take the place of others leave them empty.
            let width = usize::try_from(cell.number("colspan").unwrap_or(1)).unwrap_or(1);
            cells.extend((1..width.min(super::MAX_BLOCKS)).map(|_| String::new()));
        }
        cells
    }

    fn page_link(&self, node: &Node) -> String {
        let Some((page_id, block_id)) = target_of(node) else {
            return String::new();
        };
        let title = title_of(node, self.titles)
            .filter(|title| !title.is_empty())
            .unwrap_or(UNKNOWN_PAGE);
        let place = block_id.map_or_default(|id| format!("#{id}"));
        format!("[{}]({PAGE_ADDRESS}{page_id}{place})", escape(title))
    }

    /// Text that has to stay in one line.
    fn line(&self, nodes: &[Node]) -> String {
        self.inline(nodes).replace("\\\n", " ").replace('\n', " ")
    }

    pub fn inline(&self, nodes: &[Node]) -> String {
        let mut text = String::new();
        let mut open: Vec<&Mark> = Vec::new();
        for node in nodes {
            // Marks that go on stay open, because closing and opening them again in the middle of a word would not work.
            let shared = open.iter().zip(&node.marks).take_while(|(open, mark)| **open == *mark).count();
            close(&mut text, &mut open, shared);
            if &*node.kind != TEXT {
                text.push_str(&self.inline_node(node));
                continue;
            }
            let trimmed = node.text.trim_start();
            // A mark does not begin before a space.
            text.push_str(&node.text[..node.text.len() - trimmed.len()]);
            if trimmed.is_empty() {
                continue;
            }
            for mark in &node.marks[shared..] {
                text.push_str(&opening(mark));
                open.push(mark);
            }
            if node.marks.iter().any(|mark| mark.kind == "code") {
                text.push_str(&code(trimmed));
            } else {
                text.push_str(&escape(trimmed));
            }
        }
        close(&mut text, &mut open, 0);
        text
    }

    fn inline_node(&self, node: &Node) -> String {
        match &*node.kind {
            "hardBreak" => "\\\n".to_owned(),
            "inlineMath" => format!("${}$", node.string("latex").unwrap_or_default()),
            "tag" => format!("#{}", node.string("name").unwrap_or_default()),
            "dateMention" => period(node),
            "pageMention" => self.page_link(node),
            _ => String::new(),
        }
    }
}

/// Something that is not text. Only pictures have a sign of their own, and the others are links.
fn media(node: &Node) -> String {
    let file = node.string("fileId").map(|id| format!("{FILE_ADDRESS}{id}"));
    let place = file.or_else(|| node.string("url").map(str::to_owned)).or_else(|| point(node));
    let Some(place) = place.as_deref() else {
        return String::new();
    };
    let sign = if matches!(&*node.kind, "image" | "drawing") { "!" } else { "" };
    let text = one_line(caption(node));
    let text = if text.is_empty() && sign.is_empty() { place } else { &text };
    format!("{sign}[{}]({})", escape(text), address(place))
}

/// A page of the web with what it says about itself.
fn card(node: &Node) -> String {
    let Some(url) = node.string("url") else {
        return String::new();
    };
    let [title, description] = ["title", "description"].map(|name| one_line(node.string(name).unwrap_or_default()));
    let title = if title.is_empty() { url } else { &title };
    let link = format!("[{}]({} \"{CARD}\")", escape(title), address(url));
    let text = if description.is_empty() {
        link
    } else {
        format!("{link}\n\n{}", escape(&description))
    };
    prefix(&text, "> ", "> ")
}

/// Where a map shows something, as an address that applications for maps open.
fn point(node: &Node) -> Option<String> {
    if let Some(id) = node.string(PLACE_ID) {
        return Url::parse_with_params(APPLE_MAPS, [("place-id", id)]).map(String::from).ok();
    }
    let [latitude, longitude] = ["latitude", "longitude"].map(|name| node.attributes.get(name)?.as_f64());
    Some(format!("geo:{},{}", latitude?, longitude?))
}

fn opening(mark: &Mark) -> String {
    match mark.kind.as_str() {
        "link" => "[".to_owned(),
        "bold" => "**".to_owned(),
        "italic" => "*".to_owned(),
        "strike" => "~~".to_owned(),
        "underline" => "<u>".to_owned(),
        "highlight" => "<mark>".to_owned(),
        _ => String::new(),
    }
}

fn closing(mark: &Mark) -> String {
    match mark.kind.as_str() {
        "link" => format!("]({})", address(mark.string("href").unwrap_or_default())),
        "underline" => "</u>".to_owned(),
        "highlight" => "</mark>".to_owned(),
        _ => opening(mark),
    }
}

/// Closes marks from the inside, until only so many are left. Spaces at the end go behind them.
fn close(text: &mut String, open: &mut Vec<&Mark>, left: usize) {
    if open.len() <= left {
        return;
    }
    let end = text.trim_end_matches(' ').len();
    let spaces = text.split_off(end);
    while open.len() > left {
        if let Some(mark) = open.pop() {
            text.push_str(&closing(mark));
        }
    }
    text.push_str(&spaces);
}

/// A text from somewhere else as a quotation. Nothing in it means anything.
pub fn quoted(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let lines: Vec<_> = lines.map(|line| format!("> {}", escape(line))).collect();
    lines.join("\n>\n")
}

pub fn link(text: &str, target: &str) -> String {
    format!("[{}]({})", escape(text), address(target))
}

/// An address with spaces or brackets needs brackets of its own.
fn address(address: &str) -> String {
    if address.contains([' ', '(', ')', '<', '>', '\n']) {
        format!("<{}>", address.replace('<', "%3C").replace('>', "%3E").replace('\n', ""))
    } else {
        address.to_owned()
    }
}

/// Text between the quotation marks of a tag.
fn quote(text: &str) -> String {
    let text = text
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    text.replace('\n', " ")
}

fn code(text: &str) -> String {
    let fence = "`".repeat(longest_run(text, '`') + 1);
    let space = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
    format!("{fence}{space}{text}{space}{fence}")
}

/// Puts a backslash before letters that would mean something else otherwise.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let mut before = ' ';
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        let after = letters.peek().copied().unwrap_or(' ');
        let is_special = match letter {
            '\\' | '`' | '*' | '[' | ']' | '<' | '$' => true,
            // These only mean something at the edge of a word.
            '_' => !(before.is_alphanumeric() && after.is_alphanumeric()),
            '~' => !(before.is_alphanumeric() && after.is_alphanumeric() || before == ' ' && after == ' '),
            '#' => before.is_whitespace() && is_tag(&letters.clone().take_while(|letter| is_tag_letter(*letter)).collect::<String>()),
            _ => false,
        };
        if is_special {
            escaped.push('\\');
        }
        escaped.push(letter);
        before = letter;
    }
    escape_beginning(escaped)
}

/// A line that begins like a heading or a list would become one.
fn escape_beginning(text: String) -> String {
    let word = text.split(' ').next().unwrap_or_default();
    let is_number = word
        .strip_suffix(['.', ')'])
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()));
    let is_sign = matches!(word, "-" | "+") || word.starts_with('>') || (!word.is_empty() && word.bytes().all(|byte| byte == b'#'));
    let is_rule = word.len() >= MIN_FENCE && word.bytes().all(|byte| byte == b'-');
    let place = if is_number {
        word.len() - 1
    } else if is_sign || is_rule {
        0
    } else {
        return text;
    };
    let (before, after) = text.split_at(place);
    format!("{before}\\{after}")
}

/// Tags of tags, such as `#work/meeting`, belong to the name.
pub fn is_tag_letter(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '-' | '/')
}

fn longest_run(text: &str, letter: char) -> usize {
    text.split(|other| other != letter).map(str::len).max().unwrap_or_default()
}

/// Puts something before the first line and something else before the others. Lines without text stay without spaces.
fn prefix(text: &str, first: &str, rest: &str) -> String {
    let lines = text.lines().enumerate().map(|(index, line)| {
        let prefix = if index == 0 { first } else { rest };
        let prefix = if line.is_empty() { prefix.trim_end() } else { prefix };
        format!("{prefix}{line}")
    });
    let lines = lines.collect::<Vec<_>>().join("\n");
    if lines.is_empty() { first.trim_end().to_owned() } else { lines }
}
