//! Reads Markdown as the blocks of a document. It knows everything that [`super::markdown`] writes, and what others usually write.

use std::ops::{Range, RangeInclusive};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::json;
use uuid::Uuid;

use super::{
    FILE_ADDRESS,
    block::{Titles, target_of},
    markdown::{CARD, UNKNOWN_PAGE, is_tag_letter},
    node::{Mark, Node, TEXT, sort_marks},
};

/// How many blocks may be open at the same time. Nobody can read a list that is deeper.
const MAX_OPEN: usize = 64;
const COLUMNS: RangeInclusive<usize> = 2..=5;
/// The names of the blocks that Markdown has no signs for, and the tags that stand for them.
pub const TAGS: [(&str, &str); 6] = [
    ("columns", "columnList"),
    ("column", "column"),
    ("tabs", "tabList"),
    ("tab", "tab"),
    ("synced", "syncedBlock"),
    ("details", "details"),
];

/// Lists, quotes and the like lie too deep in each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooDeep;

/// What has begun a block, and has to end it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Markdown,
    Tag,
    /// Text without a paragraph around it, such as in a list without empty lines.
    Text,
}

struct Reader<'a> {
    source: &'a str,
    /// What has begun and not ended yet, from the outside to the inside. The first one is the document.
    open: Vec<(Node, Origin)>,
    marks: Vec<Mark>,
    /// The address of the picture that a line has begun with.
    picture: Option<String>,
    /// The address of the page that a quote has begun with.
    card: Option<String>,
}

/// Reads blocks, and gives each of them a new name.
pub fn parse(markdown: &str) -> Result<Vec<Node>, TooDeep> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_MATH;
    let mut reader = Reader {
        source: markdown,
        open: vec![(Node::default(), Origin::Markdown)],
        marks: Vec::new(),
        picture: None,
        card: None,
    };
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        reader.read(event, &range)?;
    }
    while reader.open.len() > 1 {
        reader.close();
    }
    Ok(reader.open.pop().map_or_default(|(root, _)| root.children))
}

/// Turns links that have the title of a page as their text into mentions, which follow when the title changes.
pub fn find_mentions(nodes: &mut [Node], titles: &Titles) {
    let mut open: Vec<_> = nodes.iter_mut().collect();
    while let Some(node) = open.pop() {
        if let (TEXT, [link]) = (&*node.kind, &node.marks[..])
            && let Some((page_id, block_id)) = target_of(node)
            && link.kind == "link"
        {
            let title = titles.get(&page_id.to_string()).map_or("", String::as_str);
            if node.text == title || (title.is_empty() && node.text == UNKNOWN_PAGE) {
                let mut mention = Node::new("pageMention").with("pageId", json!(page_id));
                if let Some(block_id) = block_id {
                    mention = mention.with("blockId", json!(block_id));
                }
                *node = mention;
            }
            continue;
        }
        open.extend(&mut node.children);
    }
}

impl Reader<'_> {
    fn read(&mut self, event: Event<'_>, range: &Range<usize>) -> Result<(), TooDeep> {
        match event {
            Event::Start(tag) => return self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) if self.is_in("codeBlock") => self.push_text(&text),
            Event::Text(text) => {
                let is_escaped = range.start > 0 && self.source.as_bytes()[range.start - 1] == b'\\';
                self.read_text(&text, is_escaped)?;
            }
            Event::Code(code) => {
                self.begin_line()?;
                self.marks.push(Mark::new("code"));
                self.push_text(&code);
                self.marks.pop();
            }
            Event::InlineMath(latex) => self.push_inline(Node::new("inlineMath").with("latex", json!(latex.trim())))?,
            // Becomes a block when there is nothing else in the paragraph.
            Event::DisplayMath(latex) => self.push_inline(Node::new("blockMath").with("latex", json!(latex.trim())))?,
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_inline(Node::new("hardBreak"))?,
            Event::Rule => {
                self.end_line();
                self.push(named(Node::new("horizontalRule")));
            }
            Event::TaskListMarker(is_checked) => {
                let item = self.open.iter_mut().rev().find(|(node, _)| &*node.kind == "listItem");
                if let Some((item, _)) = item {
                    item.kind = "taskItem".into();
                    item.attributes.insert("checked".to_owned(), json!(is_checked));
                }
            }
            Event::InlineHtml(html) => self.read_inline_html(&html)?,
            Event::Html(html) => self.read_html(&html)?,
            Event::FootnoteReference(name) => self.read_text(&name, true)?,
        }
        Ok(())
    }

    fn start(&mut self, tag: Tag<'_>) -> Result<(), TooDeep> {
        let node = match tag {
            Tag::Emphasis => return self.begin_mark(Mark::new("italic")),
            Tag::Strong => return self.begin_mark(Mark::new("bold")),
            Tag::Strikethrough => return self.begin_mark(Mark::new("strike")),
            Tag::Link { dest_url, title, .. } => {
                if &*title == CARD && self.is_at_beginning_of_quote() {
                    self.card = Some(dest_url.to_string());
                }
                return self.begin_mark(Mark::new("link").with("href", json!(&*dest_url)));
            }
            // Becomes a picture when there is nothing else in the paragraph, and stays a link otherwise.
            Tag::Image { dest_url, .. } => {
                self.begin_line()?;
                let is_alone = self.open.last().is_some_and(|(line, _)| line.children.is_empty());
                self.picture = is_alone.then(|| dest_url.to_string());
                return self.begin_mark(Mark::new("link").with("href", json!(&*dest_url)));
            }
            Tag::Heading { level, .. } => Node::new("heading").with("level", json!(level as u8)),
            Tag::BlockQuote(_) => Node::new("blockquote"),
            Tag::CodeBlock(kind) => {
                let node = Node::new("codeBlock");
                match kind {
                    CodeBlockKind::Fenced(info) if !info.is_empty() => {
                        node.with("language", json!(info.split_whitespace().next().unwrap_or_default()))
                    }
                    _ => node,
                }
            }
            Tag::List(None) => Node::new("bulletList"),
            Tag::List(Some(1)) => Node::new("orderedList"),
            Tag::List(Some(start)) => Node::new("orderedList").with("start", json!(start)),
            Tag::Item => Node::new("listItem"),
            Tag::Table(_) => Node::new("table").with("hasHeaderRow", json!(true)),
            Tag::TableHead | Tag::TableRow => Node::new("tableRow"),
            Tag::TableCell => {
                let is_head = self.open.iter().rev().nth(1).is_some_and(|(table, _)| table.children.is_empty());
                Node::new(if is_head { "tableHeader" } else { "tableCell" })
            }
            // The tags in it are read one after the other.
            Tag::HtmlBlock => {
                self.end_line();
                return Ok(());
            }
            _ => Node::new("paragraph"),
        };
        self.end_line();
        self.begin(node, Origin::Markdown)
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image => drop(self.marks.pop()),
            TagEnd::HtmlBlock => {}
            _ => {
                self.marks.clear();
                if let Some(address) = self.picture.take()
                    && let Some((line, _)) = self.open.last_mut()
                    && &*line.kind == "paragraph"
                {
                    show_picture(line, &address);
                }
                if let Some(address) = self.card.take()
                    && let Some((line, _)) = self.open.last_mut()
                    && &*line.kind == "paragraph"
                {
                    show_card(line, &address);
                }
                // Tags that have not ended where they began end here.
                while self.open.len() > 1 && self.close() != Origin::Markdown {}
            }
        }
    }

    fn begin(&mut self, node: Node, origin: Origin) -> Result<(), TooDeep> {
        if self.open.len() > MAX_OPEN {
            return Err(TooDeep);
        }
        self.open.push((node, origin));
        Ok(())
    }

    fn begin_mark(&mut self, mark: Mark) -> Result<(), TooDeep> {
        self.begin_line()?;
        self.marks.push(mark);
        Ok(())
    }

    /// Makes sure that there is a block that can have text.
    fn begin_line(&mut self) -> Result<(), TooDeep> {
        if ["paragraph", "heading", "codeBlock"].iter().any(|kind| self.is_in(kind)) {
            Ok(())
        } else {
            self.begin(Node::new("paragraph"), Origin::Text)
        }
    }

    /// Ends the paragraph that nobody has begun.
    fn end_line(&mut self) {
        if self.open.last().is_some_and(|(_, origin)| *origin == Origin::Text) {
            self.close();
        }
    }

    fn is_at_beginning_of_quote(&self) -> bool {
        matches!(&self.open[..], [.., (quote, _), (line, _)] if &*quote.kind == "blockquote" && quote.children.is_empty() && line.children.is_empty())
    }

    fn is_in(&self, kind: &str) -> bool {
        self.open.last().is_some_and(|(node, _)| &*node.kind == kind)
    }

    /// Ends the innermost block and puts it into the one around it.
    fn close(&mut self) -> Origin {
        let Some((node, origin)) = self.open.pop() else {
            return Origin::Markdown;
        };
        let parent = self.open.last().map_or("", |(parent, _)| &*parent.kind);
        let nodes = finish(node, parent);
        for node in nodes {
            self.push(node);
        }
        origin
    }

    fn push(&mut self, node: Node) {
        if let Some((parent, _)) = self.open.last_mut() {
            parent.children.push(node);
        }
    }

    fn push_inline(&mut self, node: Node) -> Result<(), TooDeep> {
        self.begin_line()?;
        self.push(node);
        Ok(())
    }

    /// Adds letters with the marks that are open.
    fn push_text(&mut self, text: &str) {
        let mut marks = self.marks.clone();
        sort_marks(&mut marks);
        marks.dedup_by(|one, other| one.kind == other.kind);
        let Some((parent, _)) = self.open.last_mut() else { return };
        match parent.children.last_mut() {
            Some(last) if &*last.kind == TEXT && last.marks == marks => last.text.push_str(text),
            _ if text.is_empty() => {}
            _ => parent.children.push(Node::letters(text, marks)),
        }
    }

    /// Adds letters, and finds the tags among them.
    fn read_text(&mut self, text: &str, is_escaped: bool) -> Result<(), TooDeep> {
        self.begin_line()?;
        let is_at_edge = match self.open.last().and_then(|(line, _)| line.children.last()) {
            Some(before) if &*before.kind == TEXT => before.text.ends_with(char::is_whitespace),
            Some(before) => &*before.kind == "hardBreak",
            None => true,
        };
        let mut can_begin = is_at_edge && !is_escaped;
        let mut rest = text;
        while let Some(place) = rest.find('#') {
            let (before, after) = rest.split_at(place);
            let is_free = if before.is_empty() {
                can_begin
            } else {
                before.ends_with(char::is_whitespace)
            };
            let name = &after[1..];
            let name = &name[..name.find(|letter| !is_tag_letter(letter)).unwrap_or(name.len())];
            can_begin = false;
            if is_free && is_tag(name) {
                self.push_text(before);
                self.push(Node::new("tag").with("name", json!(name)));
                rest = &after[1 + name.len()..];
            } else {
                self.push_text(&rest[..=place]);
                rest = &after[1..];
            }
        }
        self.push_text(rest);
        Ok(())
    }

    fn read_inline_html(&mut self, html: &str) -> Result<(), TooDeep> {
        let mark = match html {
            "<br>" | "<br/>" | "<br />" => return self.push_inline(Node::new("hardBreak")),
            "<u>" | "</u>" => "underline",
            "<mark>" | "</mark>" => "highlight",
            _ => return self.read_text(html, true),
        };
        if !html.starts_with("</") {
            return self.begin_mark(Mark::new(mark));
        }
        if let Some(place) = self.marks.iter().rposition(|open| open.kind == mark) {
            self.marks.remove(place);
        }
        Ok(())
    }

    /// Reads lines that begin with a tag. What is not known stays there as text.
    fn read_html(&mut self, html: &str) -> Result<(), TooDeep> {
        for line in html.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let tag = line.strip_prefix('<').and_then(|line| line.strip_suffix('>')).unwrap_or_default();
            let (name, attributes) = tag.split_once(' ').unwrap_or((tag, ""));
            let summary = tag.strip_prefix("summary>").and_then(|rest| rest.strip_suffix("</summary"));
            if let Some(summary) = summary.filter(|_| self.has_empty_summary()) {
                let line = parse(summary)?.into_iter().next().map_or_default(|line| line.children);
                let details = self.open.len() - 2;
                self.open[details].0.children = vec![Node::new("detailsSummary").containing(line)];
            } else if let Some(kind) = kind_of(name) {
                self.begin_tag(kind, attributes)?;
            } else if !name.strip_prefix('/').and_then(kind_of).is_some_and(|kind| self.end_tag(kind)) {
                self.read_text(line, true)?;
                self.end_line();
            }
        }
        Ok(())
    }

    fn has_empty_summary(&self) -> bool {
        matches!(&self.open[..], [.., (details, _), (content, _)] if &*details.kind == "details" && content.children.is_empty())
    }

    /// Ends everything up to a block that a tag has begun, unless something else is around it.
    fn end_tag(&mut self, kind: &str) -> bool {
        let mut inside = self.open.iter().rev().take_while(|(_, origin)| *origin != Origin::Markdown);
        let Some(place) = inside.position(|(node, _)| &*node.kind == kind) else {
            return false;
        };
        for _ in 0..=place {
            self.close();
        }
        true
    }

    fn begin_tag(&mut self, kind: &str, attributes: &str) -> Result<(), TooDeep> {
        self.end_line();
        let mut node = Node::new(kind);
        match kind {
            "tab" => {
                if let Some(title) = attribute(attributes, "title") {
                    node = node.with("title", json!(title));
                }
            }
            "column" => {
                if let Some(width) = attribute(attributes, "width").and_then(|width| width.parse::<f64>().ok()) {
                    node = node.with("width", json!(width));
                }
            }
            _ => {}
        }
        self.begin(node, Origin::Tag)?;
        if kind == "details" {
            self.push(Node::new("detailsSummary"));
            self.begin(Node::new("detailsContent"), Origin::Tag)?;
        }
        Ok(())
    }
}

fn kind_of(tag: &str) -> Option<&'static str> {
    TAGS.iter().find(|(name, _)| *name == tag).map(|(_, kind)| *kind)
}

/// Gives a block what the editor expects of it. What does not fit is taken apart, so that nothing that somebody wrote gets lost.
fn finish(mut node: Node, parent: &str) -> Vec<Node> {
    match &*node.kind {
        "paragraph" => {
            if let [math] = &node.children[..]
                && &*math.kind == "blockMath"
            {
                return vec![named(math.clone())];
            }
            keep_in_line(&mut node);
        }
        "heading" => keep_in_line(&mut node),
        "codeBlock" => {
            if let Some(last) = node.children.last_mut() {
                last.text.truncate(last.text.strip_suffix('\n').map_or(last.text.len(), str::len));
            }
            node.children.retain(|text| !text.text.is_empty());
        }
        "listItem" | "taskItem" if node.children.first().is_none_or(|first| &*first.kind != "paragraph") => {
            node.children.insert(0, paragraph());
        }
        "bulletList" | "orderedList" => return split_tasks(node),
        "blockquote" => {
            if let Some(card) = whole_card(&node) {
                return vec![card];
            }
            if node.children.is_empty() {
                node.children.push(paragraph());
            }
            make_callout(&mut node);
        }
        "detailsContent" | "tableCell" | "tableHeader" if node.children.is_empty() => node.children.push(paragraph()),
        "column" | "tab" => {
            if parent != if &*node.kind == "tab" { "tabList" } else { "columnList" } {
                return node.children;
            }
            if node.children.is_empty() {
                node.children.push(paragraph());
            }
        }
        "columnList" | "tabList" => {
            let part = if &*node.kind == "tabList" { "tab" } else { "column" };
            for child in &mut node.children {
                if &*child.kind != part {
                    let content = std::mem::take(child);
                    *child = named(Node::new(part).containing(vec![content]));
                }
            }
            let count = node.children.len();
            if count == 0 || (part == "column" && !COLUMNS.contains(&count)) {
                return node.children.into_iter().flat_map(|part| part.children).collect();
            }
        }
        _ => {}
    }
    vec![named(node)]
}

/// Turns a line into the picture that it consists of.
fn show_picture(line: &mut Node, address: &str) {
    let Some(caption) = only_link(line, address) else { return };
    let mut picture = match address.strip_prefix(FILE_ADDRESS) {
        Some(id) => Node::new("image").with("fileId", json!(id)),
        None => Node::new("image").with("url", json!(address)),
    };
    if !caption.is_empty() {
        picture = picture.with("caption", json!(caption));
    }
    *line = picture;
}

/// Turns the first line of a quote into the page that it leads to.
fn show_card(line: &mut Node, address: &str) {
    let Some(title) = only_link(line, address) else { return };
    let mut card = Node::new("bookmark").with("url", json!(address));
    if !title.is_empty() && title != address {
        card = card.with("title", json!(title));
    }
    *line = card;
}

/// What a line says when there is nothing but a link in it.
fn only_link(line: &Node, address: &str) -> Option<String> {
    match &line.children[..] {
        [] => Some(String::new()),
        [text] if &*text.kind == TEXT && matches!(&text.marks[..], [link] if link.string("href") == Some(address)) => {
            Some(text.text.clone())
        }
        _ => None,
    }
}

/// A quote that has a card and at most one line about it. With anything else in it, it stays a quote around the card.
fn whole_card(quote: &Node) -> Option<Node> {
    let (card, description) = match &quote.children[..] {
        [card] => (card, None),
        [card, line] if &*line.kind == "paragraph" => (card, Some(plain_text(line)?)),
        _ => return None,
    };
    if &*card.kind != "bookmark" {
        return None;
    }
    let card = card.clone();
    Some(match description {
        Some(description) => card.with("description", json!(description)),
        None => card,
    })
}

fn plain_text(line: &Node) -> Option<String> {
    let mut text = String::new();
    for node in &line.children {
        match &*node.kind {
            TEXT => text.push_str(&node.text),
            "hardBreak" => text.push(' '),
            "tag" => {
                text.push('#');
                text.push_str(node.string("name")?);
            }
            _ => return None,
        }
    }
    Some(text)
}

/// Math that stands in the middle of a line is not a block.
fn keep_in_line(line: &mut Node) {
    for node in &mut line.children {
        if &*node.kind == "blockMath" {
            node.kind = "inlineMath".into();
        }
    }
}

/// The editor has another list for tasks, while they may stand among other items here.
fn split_tasks(list: Node) -> Vec<Node> {
    let mut lists: Vec<Node> = Vec::new();
    for item in list.children {
        let is_task = &*item.kind == "taskItem";
        match lists.last_mut() {
            Some(last) if (&*last.kind == "taskList") == is_task => last.children.push(item),
            _ if is_task => lists.push(Node::new("taskList").containing(vec![item])),
            _ => lists.push(Node {
                children: vec![item],
                attributes: list.attributes.clone(),
                ..Node::new(&list.kind)
            }),
        }
    }
    lists
}

/// A quote that begins with a picture is a callout.
fn make_callout(quote: &mut Node) {
    let Some(first) = quote.children.first_mut().and_then(|line| line.children.first_mut()) else {
        return;
    };
    let Some((icon, rest)) = first.text.split_once(' ') else { return };
    if !is_emoji(icon) || !first.marks.is_empty() {
        return;
    }
    let icon = json!({ "type": "emoji", "value": icon });
    first.text = rest.to_owned();
    if first.text.is_empty()
        && let Some(line) = quote.children.first_mut()
    {
        line.children.remove(0);
    }
    quote.kind = "callout".into();
    quote.attributes.insert("icon".to_owned(), icon);
}

/// Whether a word is a picture. Digits and signs count as such for Unicode, but not for people.
pub fn is_emoji(word: &str) -> bool {
    let is_picture = |letter| matches!(letter, '\u{203c}'..='\u{3299}' | '\u{1f000}'..='\u{1faff}');
    let is_part = |letter| is_picture(letter) || matches!(letter, '\u{200d}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}');
    // Such as Korean, Japanese and Chinese signs.
    let is_script = |letter| matches!(letter, '\u{2e80}'..='\u{3296}' | '\u{3298}');
    word.chars().next().is_some_and(is_picture) && word.chars().all(|letter| is_part(letter) && !is_script(letter))
}

/// Whether a word can be the name of a tag. Numbers after `#` usually mean something else.
pub fn is_tag(name: &str) -> bool {
    name.chars().any(char::is_alphabetic) && name.chars().all(is_tag_letter)
}

/// Reads `name="value"`.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let (_, rest) = attributes.split_once(&format!("{name}=\""))?;
    let (value, _) = rest.split_once('"')?;
    Some(
        value
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&"),
    )
}

/// An empty one, for places that cannot be without a block.
pub fn paragraph() -> Node {
    named(Node::new("paragraph"))
}

/// Gives a block a name, if it is one of those that have one.
fn named(node: Node) -> Node {
    if node.has_name() {
        node.with("id", json!(Uuid::new_v4()))
    } else {
        node
    }
}

/// All blocks that were read, by their names.
pub fn names(nodes: &[Node]) -> Vec<String> {
    let mut names = Vec::new();
    for node in nodes {
        match node.string("id") {
            Some(id) => names.push(id.to_owned()),
            None => names.extend(self::names(&node.children)),
        }
    }
    names
}
