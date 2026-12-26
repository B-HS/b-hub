//! Checks the formatted text of posts. The editor describes it as a tree, and the original used the editor itself to check that tree.
//! These are the same rules, written down.

use std::str::FromStr;

use serde_json::{Map, Number, Value, json};
use strum::{Display, EnumString};

use crate::javascript::{json as js_json, number, text};

const MAX_DEPTH: usize = 100;
const HEADING_LEVELS: [i64; 2] = [2, 3];
const LIST_STYLES: [&str; 5] = ["1", "a", "A", "i", "I"];
const LIST_START: i64 = 1;
const VIDEO_HOSTS: [&str; 3] = ["youtube.com/", "youtu.be/", "youtube-nocookie.com/"];
const VIDEO_SUBDOMAINS: [&str; 3] = ["www.", "m.", "music."];
const VIDEO_START: i64 = 0;
const VIDEO_WIDTH: i64 = 640;
const VIDEO_HEIGHT: i64 = 360;

/// What a text consists of, by the names that the editor gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString)]
#[strum(serialize_all = "camelCase")]
pub enum NodeKind {
    Doc,
    Paragraph,
    Heading,
    Blockquote,
    BulletList,
    OrderedList,
    ListItem,
    CodeBlock,
    HorizontalRule,
    Image,
    Youtube,
    HardBreak,
    Text,
}

/// How letters are marked, in the order in which marks are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Display, EnumString)]
#[strum(serialize_all = "camelCase")]
pub enum MarkKind {
    Link,
    Bold,
    Code,
    Italic,
    Strike,
    Underline,
}

/// What a site lets its visitors write.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// These are allowed besides `doc`, `paragraph` and `text`, which every text needs.
    pub nodes: &'static [NodeKind],
    pub marks: &'static [MarkKind],
    /// Decides whether an image may come from an address.
    pub is_image_source: fn(&str) -> bool,
    /// Limits the text as it arrives and as it is stored.
    pub max_bytes: usize,
    pub max_images: Option<usize>,
    /// Limits how long the description of an image is, as JavaScript counts.
    pub max_image_description: Option<usize>,
}

/// Why a text is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, thiserror::Error)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum RichTextError {
    TooDeep,
    TooLarge,
    InvalidStructure,
    InvalidAttribute,
    TooManyImages,
    LongImageDescription,
    /// There are neither letters nor pictures.
    Empty,
}

struct Node<'a> {
    kind: NodeKind,
    attributes: Attributes<'a>,
    marks: Vec<Mark<'a>>,
    children: Vec<Self>,
    text: String,
}

struct Mark<'a> {
    kind: MarkKind,
    attributes: Attributes<'a>,
}

/// What a text says about a node or a mark. Everything that the editor does not know is left out later.
#[derive(Clone, Copy)]
struct Attributes<'a>(Option<&'a Map<String, Value>>);

/// Checks the text that a visitor sent, and returns it in the form that is stored. [`js_json::to_string`] writes it like the original.
pub fn parse(input: &Value, rules: &Rules) -> Result<Value, RichTextError> {
    if !is_shallow(input, MAX_DEPTH) {
        return Err(RichTextError::TooDeep);
    }
    if js_json::to_string(input).len() > rules.max_bytes {
        return Err(RichTextError::TooLarge);
    }
    let root = Node::read(input, rules)
        .filter(|node| node.kind == NodeKind::Doc)
        .ok_or(RichTextError::InvalidStructure)?;
    let document = root.write(rules).ok_or(RichTextError::InvalidAttribute)?;
    if js_json::to_string(&document).len() > rules.max_bytes {
        return Err(RichTextError::TooLarge);
    }
    if rules.max_images.is_some_and(|max| root.count_images() > max) {
        return Err(RichTextError::TooManyImages);
    }
    if root.is_blank() {
        return Err(RichTextError::Empty);
    }
    if rules.max_image_description.is_some_and(|max| root.has_longer_description(max)) {
        return Err(RichTextError::LongImageDescription);
    }
    Ok(document)
}

/// Whether an address begins with `http://` or `https://`.
pub fn is_http_url(url: &str) -> bool {
    ["http://", "https://"]
        .iter()
        .any(|scheme| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)))
}

fn is_shallow(value: &Value, levels: usize) -> bool {
    levels > 0
        && match value {
            Value::Array(items) => items.iter().all(|item| is_shallow(item, levels - 1)),
            Value::Object(fields) => fields.values().all(|field| is_shallow(field, levels - 1)),
            _ => true,
        }
}

/// Reads a field that JavaScript would take for missing when it is empty.
fn filled<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    fields.get(name).filter(|value| match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    })
}

/// Reads a list that may be missing.
fn list<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a [Value]> {
    filled(fields, name).map_or(Some(&[]), |value| value.as_array().map(Vec::as_slice))
}

fn kind<T: FromStr>(fields: &Map<String, Value>) -> Option<T> {
    fields.get("type")?.as_str()?.parse().ok()
}

impl<'a> Node<'a> {
    /// Reads a node with everything in it. There is none when something is unknown or in the wrong place.
    fn read(value: &'a Value, rules: &Rules) -> Option<Self> {
        let fields = value.as_object()?;
        let kind = kind(fields).filter(|kind| is_allowed(*kind, rules))?;
        let marks = Mark::read_all(list(fields, "marks")?, rules)?;
        let attributes = Attributes::read(fields);
        if kind == NodeKind::Text {
            let text = fields.get("text")?.as_str().filter(|text| !text.is_empty())?.to_owned();
            return Some(Self {
                kind,
                attributes,
                marks,
                children: Vec::new(),
                text,
            });
        }
        let mut children: Vec<Self> = Vec::new();
        for child in list(fields, "content")? {
            let child = Self::read(child, rules)?;
            match children.last_mut() {
                Some(last) if last.continues_with(&child) => last.text.push_str(&child.text),
                _ => children.push(child),
            }
        }
        let node = Self {
            kind,
            attributes,
            marks,
            children,
            text: String::new(),
        };
        node.has_valid_children().then_some(node)
    }

    /// Whether another node is a text that is marked the same.
    fn continues_with(&self, next: &Self) -> bool {
        self.kind == NodeKind::Text
            && next.kind == NodeKind::Text
            && self.marks.len() == next.marks.len()
            && self.marks.iter().zip(&next.marks).all(|(mark, next)| mark.is_same(next))
    }

    fn has_valid_children(&self) -> bool {
        let children = &self.children;
        let has_only = |is_expected: fn(NodeKind) -> bool| children.iter().all(|child| is_expected(child.kind));
        match self.kind {
            NodeKind::Paragraph | NodeKind::Heading => has_only(is_inline),
            _ if children.iter().any(|child| !child.marks.is_empty()) => false,
            NodeKind::Doc | NodeKind::Blockquote => !children.is_empty() && has_only(is_block),
            NodeKind::BulletList | NodeKind::OrderedList => !children.is_empty() && has_only(|kind| kind == NodeKind::ListItem),
            NodeKind::ListItem => children.first().is_some_and(|first| first.kind == NodeKind::Paragraph) && has_only(is_block),
            NodeKind::CodeBlock => has_only(|kind| kind == NodeKind::Text),
            NodeKind::HorizontalRule | NodeKind::Image | NodeKind::Youtube | NodeKind::HardBreak | NodeKind::Text => children.is_empty(),
        }
    }

    /// Writes the node with the attributes that are stored. There is nothing when one of them is not allowed.
    fn write(&self, rules: &Rules) -> Option<Value> {
        let mut fields = Map::new();
        fields.insert("type".to_owned(), self.kind.to_string().into());
        let attributes = self.write_attributes(rules)?;
        if !attributes.is_null() {
            fields.insert("attrs".to_owned(), attributes);
        }
        if !self.children.is_empty() {
            let children: Option<Vec<_>> = self.children.iter().map(|child| child.write(rules)).collect();
            fields.insert("content".to_owned(), children?.into());
        }
        if !self.marks.is_empty() {
            let marks: Option<Vec<_>> = self.marks.iter().map(Mark::write).collect();
            fields.insert("marks".to_owned(), marks?.into());
        }
        if self.kind == NodeKind::Text {
            fields.insert("text".to_owned(), self.text.as_str().into());
        }
        Some(fields.into())
    }

    /// Writes the attributes that a node of this kind is stored with, or `null` when there are none.
    fn write_attributes(&self, rules: &Rules) -> Option<Value> {
        let attributes = self.attributes;
        let written = match self.kind {
            NodeKind::Heading => {
                let level = attributes.integer("level").filter(|level| HEADING_LEVELS.contains(level))?;
                json!({ "level": level })
            }
            NodeKind::CodeBlock => json!({ "language": attributes.text("language").filter(|language| is_language(language)) }),
            NodeKind::OrderedList => json!({
                "start": attributes.integer("start").unwrap_or(LIST_START),
                "type": attributes.text("type").filter(|style| LIST_STYLES.contains(style)),
            }),
            NodeKind::Image => json!({
                "src": attributes.text("src").filter(|source| (rules.is_image_source)(source))?,
                "alt": attributes.text("alt"),
                "title": attributes.text("title"),
                "width": attributes.length("width"),
                "height": attributes.length("height"),
            }),
            NodeKind::Youtube => json!({
                "src": attributes.text("src").filter(|source| is_video_source(source))?,
                "start": attributes.integer("start").filter(|start| *start >= 0).unwrap_or(VIDEO_START),
                "width": attributes.length("width").unwrap_or_else(|| VIDEO_WIDTH.into()),
                "height": attributes.length("height").unwrap_or_else(|| VIDEO_HEIGHT.into()),
            }),
            _ => Value::Null,
        };
        Some(written)
    }

    fn count_images(&self) -> usize {
        usize::from(self.kind == NodeKind::Image) + self.children.iter().map(Self::count_images).sum::<usize>()
    }

    fn is_blank(&self) -> bool {
        !matches!(self.kind, NodeKind::Image | NodeKind::Youtube)
            && text::trim(&self.text).is_empty()
            && self.children.iter().all(Self::is_blank)
    }

    fn has_longer_description(&self, max: usize) -> bool {
        let is_long = |description| text::length(description) > max;
        (self.kind == NodeKind::Image && self.attributes.text("alt").is_some_and(is_long))
            || self.children.iter().any(|child| child.has_longer_description(max))
    }
}

impl<'a> Mark<'a> {
    /// Reads marks in the order in which they are stored. No mark may be there twice, and `code` stands alone.
    fn read_all(values: &'a [Value], rules: &Rules) -> Option<Vec<Self>> {
        let mut marks = values.iter().map(|value| Self::read(value, rules)).collect::<Option<Vec<_>>>()?;
        marks.sort_by_key(|mark| mark.kind);
        let has_doubles = marks.windows(2).any(|pair| pair[0].kind == pair[1].kind);
        let is_mixed = marks.len() > 1 && marks.iter().any(|mark| mark.kind == MarkKind::Code);
        (!has_doubles && !is_mixed).then_some(marks)
    }

    fn read(value: &'a Value, rules: &Rules) -> Option<Self> {
        let fields = value.as_object()?;
        let kind = kind(fields).filter(|kind| rules.marks.contains(kind))?;
        Some(Self {
            kind,
            attributes: Attributes::read(fields),
        })
    }

    /// Whether another mark says the same. Links are compared before the attributes that are always the same are written.
    fn is_same(&self, other: &Self) -> bool {
        self.kind == other.kind && (self.kind != MarkKind::Link || self.attributes.link() == other.attributes.link())
    }

    fn write(&self) -> Option<Value> {
        if self.kind != MarkKind::Link {
            return Some(json!({ "type": self.kind.to_string() }));
        }
        let attributes = json!({
            "href": self.attributes.text("href").filter(|url| is_http_url(url))?,
            "title": self.attributes.text("title"),
            "target": "_blank",
            "rel": "noopener noreferrer nofollow",
            "class": null,
        });
        Some(json!({ "type": self.kind.to_string(), "attrs": attributes }))
    }
}

impl<'a> Attributes<'a> {
    fn read(fields: &'a Map<String, Value>) -> Self {
        Self(fields.get("attrs").and_then(Value::as_object))
    }

    fn get(self, name: &str) -> Option<&'a Value> {
        self.0?.get(name)
    }

    fn text(self, name: &str) -> Option<&'a str> {
        self.get(name)?.as_str()
    }

    fn integer(self, name: &str) -> Option<i64> {
        number::integer(self.get(name)?.as_number()?)
    }

    /// Reads a width or a height.
    fn length(self, name: &str) -> Option<Number> {
        self.get(name)?
            .as_number()
            .filter(|number| number.as_f64().is_some_and(|length| length > 0.0))
            .cloned()
    }

    /// Lists what the editor compares when it decides whether two links are the same.
    fn link(self) -> [String; 5] {
        let defaults = [
            ("href", Value::Null),
            ("target", "_blank".into()),
            ("rel", "noopener noreferrer nofollow".into()),
            ("class", Value::Null),
            ("title", Value::Null),
        ];
        defaults.map(|(name, default)| js_json::to_sorted_string(self.get(name).unwrap_or(&default)))
    }
}

fn is_allowed(kind: NodeKind, rules: &Rules) -> bool {
    matches!(kind, NodeKind::Doc | NodeKind::Paragraph | NodeKind::Text) || rules.nodes.contains(&kind)
}

fn is_inline(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Text | NodeKind::HardBreak)
}

fn is_block(kind: NodeKind) -> bool {
    !is_inline(kind) && !matches!(kind, NodeKind::Doc | NodeKind::ListItem)
}

fn is_language(language: &str) -> bool {
    !language.is_empty()
        && language
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_+#.-".contains(&byte))
}

/// Whether an address belongs to `YouTube`. The scheme may be missing, and only the small letters count.
fn is_video_source(url: &str) -> bool {
    let without_scheme = ["https://", "http://", "//"]
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme))
        .unwrap_or(url);
    let host = VIDEO_SUBDOMAINS
        .iter()
        .find_map(|name| without_scheme.strip_prefix(name))
        .unwrap_or(without_scheme);
    VIDEO_HOSTS.iter().find_map(|name| host.strip_prefix(name)).is_some_and(|path| {
        path.starts_with(|char: char| char.is_ascii_alphanumeric() || matches!(char, '_' | '-')) && !path.contains(text::is_whitespace)
    })
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::*;
    use crate::golden;

    const TRIP: Rules = Rules {
        nodes: &[
            NodeKind::Heading,
            NodeKind::Blockquote,
            NodeKind::BulletList,
            NodeKind::OrderedList,
            NodeKind::ListItem,
            NodeKind::CodeBlock,
            NodeKind::Image,
            NodeKind::Youtube,
            NodeKind::HardBreak,
        ],
        marks: &[MarkKind::Link, MarkKind::Bold, MarkKind::Italic, MarkKind::Strike],
        is_image_source: is_http_url,
        max_bytes: 600_000,
        max_images: None,
        max_image_description: None,
    };
    const IIDX: Rules = Rules {
        nodes: &[
            NodeKind::Heading,
            NodeKind::Blockquote,
            NodeKind::BulletList,
            NodeKind::OrderedList,
            NodeKind::ListItem,
            NodeKind::CodeBlock,
            NodeKind::HorizontalRule,
            NodeKind::Image,
            NodeKind::HardBreak,
        ],
        marks: &[
            MarkKind::Link,
            MarkKind::Bold,
            MarkKind::Code,
            MarkKind::Italic,
            MarkKind::Strike,
            MarkKind::Underline,
        ],
        is_image_source: is_board_file,
        max_bytes: 200 * 1024,
        max_images: Some(20),
        max_image_description: Some(200),
    };

    fn is_board_file(source: &str) -> bool {
        let pattern = Regex::new(r"^/api/files/board/[0-9a-f-]{36}\.(jpg|png|webp|gif)$").unwrap();
        pattern.is_match(source)
    }

    fn compare(file: &str, rules: &Rules) {
        for (input, output) in golden::cases(file) {
            // The order of the names is part of what is stored.
            let result = parse(&input, rules).map_or_else(|error| error.to_string(), |document| js_json::to_string(&document));
            assert_eq!(output, result, "{input}");
        }
    }

    fn paragraph(text: &str) -> Value {
        json!({ "type": "paragraph", "content": [{ "type": "text", "text": text }] })
    }

    fn document(content: &[Value]) -> Value {
        json!({ "type": "doc", "content": content })
    }

    #[test]
    fn agrees_with_the_original_of_trip() {
        compare(include_str!("../tools/compare/golden/trip/rich-text.json"), &TRIP);
    }

    #[test]
    fn agrees_with_the_original_of_iidx() {
        compare(include_str!("../tools/compare/golden/iidx/rich-text.json"), &IIDX);
    }

    #[test]
    fn limits_the_bytes_that_arrive_and_those_that_are_stored() {
        let empty = js_json::to_string(&document(&[paragraph("")])).len();
        let longest = "가".repeat((IIDX.max_bytes - empty) / 3);
        assert!(parse(&document(&[paragraph(&longest)]), &IIDX).is_ok());
        assert_eq!(
            parse(&document(&[paragraph(&format!("{longest}가"))]), &IIDX),
            Err(RichTextError::TooLarge)
        );

        let link = json!({ "type": "link", "attrs": { "href": "https://example.com" } });
        let input = document(&[json!({ "type": "paragraph", "content": [{ "type": "text", "text": "a", "marks": [link] }] })]);
        let max_bytes = js_json::to_string(&input).len();
        assert_eq!(parse(&input, &Rules { max_bytes, ..IIDX }), Err(RichTextError::TooLarge));
    }

    #[test]
    fn limits_the_description_of_images() {
        let image = |alt: String| {
            let source = "/api/files/board/3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b.png";
            document(&[json!({ "type": "image", "attrs": { "src": source, "alt": alt } })])
        };
        assert!(parse(&image("가".repeat(200)), &IIDX).is_ok());
        assert_eq!(
            parse(&image("\u{1F600}".repeat(101)), &IIDX),
            Err(RichTextError::LongImageDescription)
        );
    }

    #[test]
    fn accepts_what_it_returned() {
        for (input, _) in golden::cases(include_str!("../tools/compare/golden/trip/rich-text.json")) {
            if let Ok(document) = parse(&input, &TRIP) {
                assert!(parse(&document, &TRIP).is_ok(), "{document}");
            }
        }
    }
}
