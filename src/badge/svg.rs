//! Reads SVG files of other servers before the painter does. Because their parts can refer to each other, a small file can
//! stand for millions of shapes, and the painter only stops after it has used gigabytes.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    rc::Rc,
    sync::LazyLock,
};

use base64::prelude::*;
use data_url::DataUrl;
use maud::html;
use regex::{Captures, Regex};
use roxmltree::{Document, NS_XML_URI, Node, NodeId, ParsingOptions};

use crate::picture;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// Elements, texts and comments.
const MAX_NODES: u32 = 20_000;
const MAX_DEPTH: usize = 256;
/// How often entities may be used. Drawing programs shorten a few addresses with them.
const MAX_ENTITIES: usize = 1_000;
/// How long it may take to check a file here and to find the style of its elements in the painter, roughly.
/// These are nanoseconds on a fast computer.
const MAX_TIME: usize = 300_000_000;
/// The attributes of an element are compared with each other whenever the file is read.
const TIME_OF_COMPARISON: usize = 20;
const TIME_OF_CONDITION: usize = 50;
const TIME_OF_DECLARATION: usize = 500;
/// For everything else that an element has.
const TIME_OF_PART: usize = 20;
/// These compare an element with all others around it.
const SLOW_SELECTORS: [&str; 2] = ["~", ":has("];
/// Nothing in these is drawn, and the painter reads them by other rules.
const NOT_DRAWN: [&str; 5] = ["desc", "foreignobject", "metadata", "script", "title"];

/// How much memory the painter may need for what a file describes, roughly.
const MAX_BYTES: usize = 32 * 1024 * 1024;
const BYTES_OF_ELEMENT: usize = 1_600;
/// A gradient is only a list of colors.
const BYTES_OF_COLOR: usize = 400;
/// For every byte that describes a path and the like.
const BYTES_OF_ATTRIBUTES: usize = 40;
/// For every byte of a text.
const BYTES_OF_TEXT: usize = 1_500;
const BYTES_OF_CONDITION: usize = 1_000;
const BYTES_OF_DECLARATION: usize = 200;

/// Returns the text of an SVG, and nothing for other files.
pub fn text(file: &[u8]) -> Option<&str> {
    std::str::from_utf8(file).ok().filter(|text| text.contains("<svg"))
}

/// Returns an SVG the way the painter is going to understand it, unless it is not well-formed or takes too much time or
/// memory. Browsers show nothing for files that are not well-formed either.
pub fn readable(svg: &str) -> Option<String> {
    if !is_soon_parsed(svg) {
        return None;
    }
    let document = parsed(svg)?;
    let root = document.root_element();
    if root.tag_name().name() != "svg" || !matches!(root.tag_name().namespace(), None | Some(NAMESPACE)) {
        return None;
    }
    let mut rewritten = String::with_capacity(svg.len());
    write(root, 0, &mut rewritten)?;
    is_modest(&rewritten).then_some(rewritten)
}

/// Whether nothing in a file would keep the parser busy.
fn is_soon_parsed(svg: &str) -> bool {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<!ENTITY\s+[\w.:-]+\s+(?:"[^"<&%]{0,200}"|'[^'<&%]{0,200}')\s*>"#).expect("the pattern is valid"));

    let entities = svg.matches("<!ENTITY").count();
    let is_short = entities == ENTITY.find_iter(svg).count() && svg.matches('&').count() <= MAX_ENTITIES;
    let attributes = svg.split('<').map(|tag| tag.matches('=').count());
    let comparisons: usize = attributes.map(|count| count * count).sum();
    (entities == 0 || is_short) && comparisons * TIME_OF_COMPARISON <= MAX_TIME
}

fn parsed(svg: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(svg, options).ok()
}

/// Writes an element with everything in it that can be drawn. The painter reads files like web pages, where comments end
/// elsewhere, entities have other meanings and the case of names does not matter. In the original it could find
/// elements that are not there.
fn write(element: Node, depth: usize, file: &mut String) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    let escaped = |text: &str| html! { (text) }.into_string();
    let name = element.tag_name().name().to_ascii_lowercase();
    write!(file, "<{name}").ok()?;
    if depth == 0 {
        write!(file, r#" xmlns="{NAMESPACE}" xmlns:xlink="{XLINK}""#).ok()?;
    }
    for attribute in element.attributes() {
        let prefix = match attribute.namespace() {
            None => "",
            Some(XLINK) => "xlink:",
            Some(NS_XML_URI) => "xml:",
            Some(_) => continue,
        };
        let name = attribute.name().to_ascii_lowercase();
        let value = attribute.value().replace(['\t', '\n', '\r'], " ");
        let value = if name == "href" { without_extras(value)? } else { value };
        write!(file, r#" {prefix}{name}="{}""#, escaped(&value)).ok()?;
    }
    file.push('>');
    if !NOT_DRAWN.contains(&name.as_str()) {
        let namespace = element.document().root_element().tag_name().namespace();
        for child in element.children() {
            if child.is_text() {
                file.push_str(&escaped(child.text()?));
            } else if child.is_element() && child.tag_name().namespace() == namespace && name != "style" {
                write(child, depth + 1, file)?;
            }
        }
    }
    write!(file, "</{name}>").ok()
}

/// Writes a picture that is part of an address again, with only what is drawn of it. Refuses other files, because an SVG
/// would need all of these checks again.
fn without_extras(address: String) -> Option<String> {
    let Ok(data) = DataUrl::process(&address) else {
        return Some(address);
    };
    let (kind, format) = (&data.mime_type().type_, &data.mime_type().subtype);
    if kind != "image" || format.contains("svg") {
        return None;
    }
    // Nothing is drawn for a file that is damaged.
    let file = data.decode_to_vec().ok().and_then(|(file, _)| picture::without_extras(file.into()));
    let file = BASE64_STANDARD.encode(file.unwrap_or_default());
    Some(format!("data:{kind}/{format};base64,{file}"))
}

fn is_modest(svg: &str) -> bool {
    let read = || {
        let document = parsed(svg)?;
        let sheets = document.descendants().filter(|element| element.has_tag_name((NAMESPACE, "style")));
        let sheets: Vec<_> = sheets
            .map(|sheet| without_comments(sheet.text().unwrap_or_default()))
            .collect::<Option<_>>()?;
        Copies::new(&document, &Rules::new(&sheets)?)?.visit(document.root_element(), &Rc::default(), 0)
    };
    read().is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "kebab-case")]
enum Property {
    Fill,
    Stroke,
    Marker,
    MarkerStart,
    MarkerMid,
    MarkerEnd,
    /// Not a property of a style, but the address of an element or a link.
    #[strum(disabled)]
    Address,
    #[strum(disabled)]
    Other,
}

impl Property {
    /// Markers are drawn again at every point of a path.
    fn is_marker(self) -> bool {
        matches!(self, Self::Marker | Self::MarkerStart | Self::MarkerMid | Self::MarkerEnd)
    }

    /// Whether it applies to the elements inside as well.
    fn is_inherited(self) -> bool {
        matches!(self, Self::Fill | Self::Stroke) || self.is_marker()
    }
}

/// A part of the file that an element uses, such as a gradient, and the property that names it.
#[derive(Clone, Copy, Debug)]
struct Reference<'a> {
    property: Property,
    id: &'a str,
}

/// Finds the parts that the declarations of a style name. Finds nothing at all in a style that hides them.
fn styled(declarations: &str) -> Option<Vec<Reference<'_>>> {
    let mut found = Vec::new();
    for declaration in declarations.split(';') {
        let (property, value) = declaration.split_once(':').unwrap_or(("?", declaration));
        found.extend(declared(property, value)?);
    }
    Some(found)
}

fn declared<'a>(property: &str, value: &'a str) -> Option<Vec<Reference<'a>>> {
    static ADDRESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r##"(?i)url\(\s*(?:"#([^"\s]+)"|'#([^'\s]+)'|#([^"'()\s]+))\s*\)"##).expect("the pattern is valid"));

    if value.contains('\\') {
        return None;
    }
    let references: Vec<_> = ADDRESS
        .captures_iter(value)
        .filter_map(|address| address.iter().skip(1).flatten().next())
        .map(|id| Reference {
            property: property.trim().to_ascii_lowercase().parse().unwrap_or(Property::Other),
            id: id.as_str(),
        })
        .collect();
    if references.len() != named_parts(value) {
        return None;
    }
    let property = property.trim().to_ascii_lowercase();
    let is_clear = property.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-') && !property.starts_with("--");
    let inherits = value.to_ascii_lowercase().contains("inherit");
    let is_shared = inherits && ["all", "clip", "filter", "mask"].iter().any(|start| property.starts_with(start));
    (!is_shared && (is_clear || references.is_empty() && !inherits)).then_some(references)
}

/// Counts everything that looks like the address of a part, or like an SVG inside the file.
fn named_parts(style: &str) -> usize {
    static ADDRESS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)url\(\s*["']?\s*(?:#|data:\s*image/svg)"#).expect("the pattern is valid"));

    ADDRESS.find_iter(style).count()
}

/// Takes the comments out of a style sheet. Returns nothing when it is not certain where they end, or which braces count.
fn without_comments(sheet: &str) -> Option<String> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)"[^"{}\n\r\f]*"|'[^'{}\n\r\f]*'|/\*.*?\*/"#).expect("the pattern is valid"));
    static BARE_ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)url\(\s*[^"'\s)][^)]*"#).expect("the pattern is valid"));

    let shown = |token: &Captures| {
        let token = &token[0];
        if token.starts_with('/') { " ".to_owned() } else { token.to_owned() }
    };
    let clean = TOKEN.replace_all(sheet, shown).into_owned();
    let is_clear = |text: &str| !text.contains(['"', '\'']) && !text.contains("/*");
    let is_certain = TOKEN.split(sheet).all(is_clear) && BARE_ADDRESS.find_iter(sheet).all(|address| is_clear(address.as_str()));
    (is_certain && !clean.contains('\\')).then_some(clean)
}

/// A rule of a style sheet.
struct Rule<'a> {
    references: Vec<Reference<'a>>,
    /// How much an element has to have for the selectors, such as classes.
    conditions: usize,
    declarations: usize,
}

/// The rules of all style sheets, by the names in their selectors.
#[derive(Default)]
struct Rules<'a> {
    rules: Vec<Rule<'a>>,
    by_name: HashMap<String, Vec<usize>>,
    /// Those that could apply to every element.
    others: Vec<usize>,
}

impl Rule<'_> {
    fn bytes(&self) -> usize {
        self.conditions * BYTES_OF_CONDITION + self.declarations * BYTES_OF_DECLARATION
    }
}

impl<'a> Rules<'a> {
    /// Finds nothing in style sheets that hide what they refer to, and in slow ones.
    fn new(sheets: &'a [String]) -> Option<Self> {
        let mut rules = Self::default();
        for sheet in sheets {
            let lowercase = sheet.to_ascii_lowercase();
            if SLOW_SELECTORS.iter().any(|slow| lowercase.contains(slow)) {
                return None;
            }
            // The selectors around the current place.
            let mut open: Vec<&str> = Vec::new();
            for part in sheet.split_inclusive(['{', '}']) {
                let (declarations, selector) = match part.strip_suffix('{') {
                    Some(start) => start.rsplit_once(';').unwrap_or(("", start)),
                    None => (part.trim_end_matches('}'), ""),
                };
                rules.add(&open, declarations)?;
                if part.ends_with('{') {
                    let is_nested = !is_at_rule(selector) && open.iter().any(|around| !is_at_rule(around));
                    if is_nested || named_parts(selector) > 0 {
                        return None;
                    }
                    open.push(selector);
                } else {
                    open.pop();
                }
            }
        }
        Some(rules)
    }

    fn add(&mut self, selectors: &[&str], declarations: &'a str) -> Option<()> {
        let is_plain = |selector: &str| {
            let is_name = |char: char| char.is_alphanumeric() || char.is_whitespace() || ".#>+,-_".contains(char);
            !selector.trim().is_empty() && selector.chars().all(is_name)
        };
        let references = styled(declarations)?;
        let selector = selectors.last().copied().unwrap_or_default();
        if selector.is_empty() && references.is_empty() {
            return Some(());
        }
        let steps = selector.split(|char: char| char.is_whitespace() || ">+,".contains(char));
        let steps = steps.filter(|step| !step.is_empty());
        let conditions = steps.map(|step| 1 + step.matches(['.', '#', '[', ':', '&', '*', '(']).count());
        let index = self.rules.len();
        self.rules.push(Rule {
            declarations: 1 + declarations.matches(';').count() + references.len(),
            conditions: conditions.sum(),
            references,
        });
        if selectors.iter().all(|selector| is_plain(selector)) && !selectors.is_empty() {
            let names = selector.split(|char: char| char.is_whitespace() || ".#>+,".contains(char));
            let names: HashSet<_> = names.filter(|name| !name.is_empty()).map(str::to_ascii_lowercase).collect();
            for name in names {
                self.by_name.entry(name).or_default().push(index);
            }
        } else {
            self.others.push(index);
        }
        Some(())
    }

    /// The rules that could apply to an element with these names. Their selectors may ask for more.
    fn matching(&self, names: &HashSet<String>) -> impl Iterator<Item = &Rule<'a>> {
        let named = names.iter().filter_map(|name| self.by_name.get(name)).flatten();
        let found: HashSet<_> = named.chain(&self.others).collect();
        found.into_iter().map(|index| &self.rules[*index])
    }
}

/// Whether this is a condition for rules, such as `@media`, instead of a selector.
fn is_at_rule(selector: &str) -> bool {
    selector.trim_start().starts_with('@')
}

/// What an element refers to where it is written.
struct Place<'a> {
    own: Rc<[Reference<'a>]>,
    /// What the elements inside inherit.
    style: Rc<[Reference<'a>]>,
    /// How many names a selector may have to compare, together with those of the elements around it.
    names: usize,
}

/// Follows every reference in a file, as the painter does when it puts copies in their place, and adds up what they take.
struct Copies<'a> {
    parts: HashMap<&'a str, Vec<Node<'a, 'a>>>,
    places: HashMap<NodeId, Place<'a>>,
    bytes: usize,
    time: usize,
}

fn is_named(element: Node, name: &str) -> bool {
    element.tag_name().name() == name
}

fn is_color(element: Node) -> bool {
    ["lineargradient", "radialgradient", "stop"]
        .iter()
        .any(|name| is_named(element, name))
}

/// What the elements inside inherit when an element refers to `own`, and inherits something itself.
fn passed_on<'a>(own: &[Reference<'a>], inherited: &Rc<[Reference<'a>]>) -> Rc<[Reference<'a>]> {
    let changed: Vec<_> = own.iter().filter(|reference| reference.property.is_inherited()).collect();
    if changed.is_empty() {
        return Rc::clone(inherited);
    }
    let is_kept = |former: &&Reference| changed.iter().all(|reference| reference.property != former.property);
    changed.iter().copied().chain(inherited.iter().filter(is_kept)).copied().collect()
}

impl<'a> Copies<'a> {
    /// Finds nothing in files that hide what they refer to.
    fn new(document: &'a Document<'a>, rules: &Rules<'a>) -> Option<Self> {
        let mut copies = Self {
            parts: HashMap::new(),
            places: HashMap::new(),
            bytes: rules.rules.iter().map(Rule::bytes).sum(),
            time: 0,
        };
        for element in document.descendants().filter(Node::is_element) {
            let around = element.parent().and_then(|parent| copies.places.get(&parent.id()));
            let (inherited, names_around) = around.map_or_else(Default::default, |place| (Rc::clone(&place.style), place.names));
            let classes = element.attribute("class").unwrap_or_default().split_whitespace();
            let own_count = 2 + classes.clone().count();
            let names = names_around + own_count;
            let own_names = classes.chain(element.attribute("id")).chain([element.tag_name().name()]);
            let mut own = Vec::new();
            for rule in rules.matching(&own_names.map(str::to_ascii_lowercase).collect()) {
                copies.spend(rule.conditions * (TIME_OF_CONDITION + names) + rule.declarations * TIME_OF_DECLARATION)?;
                own.extend(&rule.references);
            }
            if let Some(id) = element.attribute("id") {
                copies.parts.entry(id).or_default().push(element);
            }
            for attribute in element.attributes() {
                let value = attribute.value().trim();
                match attribute.name() {
                    "style" => own.extend(styled(value)?),
                    // Other pictures are checked by their size later, but an SVG would need all of this again.
                    "href" if value.starts_with("data:") => {
                        let kind = value.split(',').next().unwrap_or_default().to_ascii_lowercase();
                        if !kind.starts_with("data:image/") || kind.contains("svg") {
                            return None;
                        }
                    }
                    "href" if !is_named(element, "a") => own.extend(value.strip_prefix('#').map(|id| Reference {
                        property: Property::Address,
                        id,
                    })),
                    name @ ("fill" | "stroke" | "mask" | "clip-path" | "filter" | "marker" | "marker-start" | "marker-mid"
                    | "marker-end") => {
                        own.extend(declared(name, value)?);
                    }
                    _ => {}
                }
            }
            copies.spend((own_count + own.len() * (1 + inherited.len())) * TIME_OF_PART)?;
            let place = Place {
                style: passed_on(&own, &inherited),
                own: own.into(),
                names,
            };
            copies.places.insert(element.id(), place);
        }
        Some(copies)
    }

    /// Stops when all of this takes too long.
    fn spend(&mut self, time: usize) -> Option<()> {
        self.time += time;
        (self.time <= MAX_TIME).then_some(())
    }

    /// Adds an element with everything in it, and stops when that is too much. Without a style of its own, it is drawn
    /// with the `inherited` one.
    fn visit(&mut self, element: Node<'a, 'a>, inherited: &Rc<[Reference<'a>]>, depth: usize) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let attributes = element.attributes().filter(|attribute| !attribute.value().starts_with("data:"));
        let attributes: usize = attributes.map(|attribute| 1 + attribute.value().len()).sum();
        let is_shown = ["text", "tspan", "textpath", "a"].iter().any(|name| is_named(element, name));
        let texts = element.children().filter(|child| child.is_text() && is_shown);
        let texts: usize = texts.filter_map(|text| text.text()).map(str::len).sum();
        let own = if is_color(element) { BYTES_OF_COLOR } else { BYTES_OF_ELEMENT };
        self.bytes += own + attributes * BYTES_OF_ATTRIBUTES + texts * BYTES_OF_TEXT;
        if self.bytes > MAX_BYTES {
            return None;
        }

        let own = Rc::clone(&self.places[&element.id()].own);
        let parts = element.attributes().len() + element.children().count() + (1 + own.len()) * (1 + inherited.len());
        self.spend(parts * TIME_OF_PART)?;
        let style = passed_on(&own, inherited);
        for reference in own.iter().filter(|reference| !reference.property.is_inherited()) {
            // Only copies take over the style of the place where they are put.
            let taken_over = (reference.property == Property::Address).then_some(&style);
            self.visit_part(reference.id, taken_over, depth)?;
        }
        if !is_color(element) && !is_named(element, "g") && !is_named(element, "svg") {
            let points = ["d", "points"].iter().filter_map(|name| element.attribute(*name));
            let points = 1 + points.map(str::len).sum::<usize>();
            for reference in style.iter() {
                for _ in 0..if reference.property.is_marker() { points } else { 1 } {
                    self.visit_part(reference.id, None, depth)?;
                }
            }
        }
        for child in element.children().filter(Node::is_element) {
            self.visit(child, &style, depth + 1)?;
        }
        Some(())
    }

    /// Adds a part of the file again. Browsers ignore references to parts that do not exist, and draw the rest.
    fn visit_part(&mut self, id: &str, style: Option<&Rc<[Reference<'a>]>>, depth: usize) -> Option<()> {
        self.spend(TIME_OF_PART)?;
        for part in self.parts.get(id).cloned().unwrap_or_default() {
            let around = part.parent().and_then(|parent| self.places.get(&parent.id()));
            let around = around.map_or_default(|place| Rc::clone(&place.style));
            self.visit(part, style.unwrap_or(&around), depth + 1)?;
        }
        Some(())
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::badge::icon;

    pub fn svg(inside: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9">{inside}</svg>"#)
    }

    /// Draws a square again and again, although the file is small.
    pub fn copied_square(levels: usize) -> String {
        let mut inside = r#"<g id="a0"><rect width="9" height="9"/></g>"#.to_owned();
        for level in 1..=levels {
            let copies = format!(r##"<use href="#a{}"/>"##, level - 1).repeat(8);
            write!(inside, r#"<g id="a{level}">{copies}</g>"#).unwrap();
        }
        svg(&inside)
    }

    fn joined(count: usize, part: impl Fn(usize) -> String) -> String {
        (0..count).map(part).collect::<Vec<_>>().concat()
    }

    /// Uses a thousand shapes a hundred times.
    fn used_shapes(user: &str) -> String {
        format!(r#"<g id="a">{}</g>{}"#, "<rect/>".repeat(1_000), user.repeat(100))
    }

    #[test]
    fn recognizes_an_svg() {
        assert!(text(b"<?xml version=\"1.0\"?><svg/>").is_some());
        for file in [&b""[..], b"<html>", b"\x89PNG", b"<svg \xff>"] {
            assert!(text(file).is_none());
        }
    }

    #[test]
    fn accepts_what_icons_contain() {
        for inside in [
            String::new(),
            r##"<path d="M0,0L9,9" fill="url(#g)"/><linearGradient id="g" href="#h"/><linearGradient id="h"/>"##.to_owned(),
            r#"<style>.a{fill:url(#g)}.b,.c{fill:red}</style><linearGradient id="g"/>"#.to_owned() + &r#"<path class="a"/>"#.repeat(1_000),
            r##"<style>/* 'Red' */ @import url(//fonts.test/a?b=c);.a{fill:url("#g");font:9px 'A'} @media all{.b{fill:red}}</style>"##
                .to_owned(),
            // Only style sheets have selectors.
            format!(r#"<g data-name="C:\~a"/><path d="{}"/>"#, "M0,0".repeat(50_000)),
            r#"<marker id="m"><path d="M0 0"/></marker><path marker-end="url(#m)" d="M0 0L9 9"/>"#.to_owned(),
            r#"<style>.a{clip-path:url(#c)}</style><clipPath id="c"><rect class="b"/></clipPath>"#.to_owned()
                + &r#"<g class="a"><path/></g>"#.repeat(1_000),
            r##"<rect id="r"/><clipPath id="c"><use href="#r"/></clipPath>"##.to_owned()
                + &r#"<g style="clip-path:url(#c);fill:red"><path/></g>"#.repeat(500),
            r#"<image href="data:image/png;base64,svg="/><text>Icon</text>"#.to_owned(),
            r##"<g id="a" style="fill:inherit"><a href="#a"><title>Icon</title></a></g>"##.to_owned(),
            // There are no parts with these names.
            r##"<rect fill="url(#gone) red" filter="url(#gone)"/><g clip-path="url(#gone)" mask="url(#gone)"/><use href="#gone"/>"##
                .to_owned(),
            format!(r#"<path marker-mid="url(#gone)" d="{}"/>"#, "h1".repeat(50_000)),
        ] {
            assert!(readable(&svg(&inside)).is_some(), "{inside:.200}");
        }
        assert!(readable(&copied_square(3)).is_some());
    }

    #[test]
    fn writes_only_what_can_be_drawn() {
        let original = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY ns "http://www.w3.org/2000/svg">]>
            <s:svg xmlns:s="&ns;" xmlns:x="http://www.w3.org/1999/xlink" xmlns:i="https://i.test" viewBox="0 0 9 9"><!-- a --><?a b?>
            <s:style><![CDATA[a>b{}]]></s:style><s:title>A<s:g/></s:title><i:g/><s:use i:a="b" x:href="&#35;a&amp;b"/></s:svg>"#;
        let expected = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewbox="0 0 9 9"><style>a&gt;b{}</style><title></title><use xlink:href="#a&amp;b"></use></svg>"##;
        let written = readable(original).unwrap();
        assert_eq!(written.replace("\n            ", ""), expected);
        assert_eq!(readable(&written).as_ref(), Some(&written));
        // Read like a web page, these files have other elements.
        for inside in ["<!--><g/>-->", "<?a ><g/>?>", "<title><![CDATA[><g/>]]></title>"] {
            assert!(!readable(&svg(inside)).unwrap().contains("<g"), "{inside}");
        }
        assert!(readable("<html><svg/></html>").is_none());
        assert!(readable(r#"<svg xmlns="https://i.test"/>"#).is_none());
    }

    #[test]
    fn writes_only_what_is_drawn_of_a_picture() {
        let inside = |kind: &str, file: &[u8]| {
            let file = BASE64_STANDARD.encode(file);
            let picture = |name: &str| format!(r#"<image {name}="{kind};base64,{file}"/>"#);
            readable(&svg(
                &(picture("href") + &picture("xlink:href").replace("<image", &format!(r#"<image xmlns:xlink="{XLINK}""#)))
            ))
        };
        let png = icon::tests::encoded(image::ImageFormat::Png, 9, 9);
        let expected = inside("data:image/png", &png);
        assert_eq!(expected.as_ref().unwrap().matches(&BASE64_STANDARD.encode(&png)).count(), 2);
        assert_eq!(inside("data:image/png", &picture::tests::with_extras(&png)), expected);
        assert_eq!(inside(" DATA:IMAGE/png", &picture::tests::with_extras(&png)), expected);
        let nothing = inside("data:image/gif", b"");
        assert!(nothing.is_some());
        assert_eq!(inside("data:image/gif", &picture::tests::with_large_frame(2_000, 1_000)), nothing);
        for kind in [
            "DATA:image/svg+xml",
            "data:image/",
            "data:image/ ",
            "data:image",
            "Data:text/plain",
            "data:",
        ] {
            assert_eq!(inside(kind, b"<svg/>"), None, "{kind}");
        }
    }

    #[test]
    fn refuses_what_grows_too_much() {
        for inside in [
            "<rect/>".repeat(30_000),
            format!("{}{}", "<g>".repeat(300), "</g>".repeat(300)),
            used_shapes(r##"<use href="#a"/>"##),
            used_shapes(r#"<rect mask="url( '#a' )"/>"#),
            used_shapes(r#"<rect style="fill:URL(#a)"/>"#),
            used_shapes("") + r#"<g fill="url(#a)">"# + &"<path/>".repeat(100) + "</g>",
            // Each of these patterns is filled with the next one.
            joined(12, |n| {
                format!(
                    r#"<pattern id="p{n}"><g fill="url(#p{})">{}</g></pattern>"#,
                    n + 1,
                    "<path/>".repeat(4)
                )
            }) + r#"<g id="p12"/><rect fill="url(#p0)"/>"#,
            format!(r#"<g id="a"><rect/></g><path marker-mid="url(#a)" d="{}"/>"#, "h1".repeat(50_000)),
            format!("<text>{}</text>", "a".repeat(50_000)),
            r#"<image href="data:image/svg+xml;base64,AAAA"/>"#.to_owned(),
            r#"<image href="data:,<svg/>"/>"#.replace("<svg/>", "&lt;svg/&gt;"),
            r#"<g filter="url('data:image/svg+xml,&lt;filter/&gt;')"/>"#.to_owned(),
            "<g>".to_owned(),
        ] {
            assert!(readable(&svg(&inside)).is_none(), "{inside:.200}");
        }
        assert!(readable(&copied_square(6)).is_none());
        assert!(readable(&copied_square(200)).is_none());
    }

    #[test]
    fn refuses_styles_that_hide_something() {
        for style in [
            "--a:url(#a)",
            "mask/**/:url(#a)",
            r"mask:\75rl(#a)",
            "mask:url('#a;b')",
            "mask:url(' #a')",
            "mask:url(#a",
            "mask:inherit",
        ] {
            assert!(readable(&svg(&format!(r#"<g style="{style}"/>"#))).is_none(), "{style}");
        }
        for sheet in [
            ".b{mask:url(#a)}",
            ".b.c , .C rect{mask:url(#a)}",
            "@media all{* , .d{mask:url(#a)}}",
            "@media all{.b{mask:url(#a)}}",
            "@keyframes k{from{mask:url(#a)}}",
            ".b{mask:url(#a);.d{fill:red}}",
            ".b{.d{fill:red}@media all{mask:url(#a)}}",
            ".b{fill:red/*}*/;mask:url(#a)}",
            r#".b{content:"}d{";mask:url(#a)}"#,
            ".b{background:url(/*);mask:url(#a);color:url(*/)}",
            r#".b{x:"\"}d{";mask:url(#a);y:""}"#,
            ".b{mask:url(#a)",
            ".d{}{mask:url(#a)}",
            ":has(rect){fill:red}",
            "rect~rect{fill:red}",
        ] {
            let inside = format!("<style>{sheet}</style>{}", used_shapes(r#"<rect class="B b c"/>"#));
            assert!(readable(&svg(&inside)).is_none(), "{sheet}");
        }
    }

    /// Nothing can stop the check or the painter, so files on which they would spend much time are refused before that.
    #[test]
    fn stops_soon() {
        let rules = |count, rule: &str| format!("<style>{}</style>", rule.repeat(count));
        for (what, is_accepted, file) in [
            (
                "names",
                false,
                svg(&format!(
                    r#"<style>{}{{fill:url(#g)}}</style><path class="{}"/>"#,
                    "a ".repeat(90_000),
                    "x ".repeat(90_000)
                )),
            ),
            (
                // None of them exists, so nothing inherits them.
                "properties",
                true,
                svg(&format!(
                    r#"<style>.r{{{}}}</style><g class="r">{}</g>"#,
                    joined(1_000, |n| format!("marker-{}:url(#g);", "a".repeat(n))),
                    "<g/>".repeat(15_000)
                )),
            ),
            (
                "references",
                false,
                svg(&format!(
                    r#"<style>.r{{{}}}</style><g class="r">{}</g>"#,
                    "fill:url(#g);".repeat(10_000),
                    "<g/>".repeat(15_000)
                )),
            ),
            (
                "places",
                false,
                svg(&format!(
                    r#"<path style="{}" d="{}"/>"#,
                    "marker:url(#g);".repeat(10_000),
                    "h1".repeat(100_000)
                )),
            ),
            ("rules", false, svg(&(rules(100, "g,rect{fill:red}") + &"<rect/>".repeat(15_000)))),
            ("unused rules", false, svg(&rules(100_000, "g{r:1}"))),
            (
                "depth",
                false,
                svg(&format!(
                    "{}{}{}{}",
                    rules(9, &("g > ".repeat(90) + "rect{fill:red}")),
                    "<g>".repeat(200),
                    "<rect/>".repeat(9_000),
                    "</g>".repeat(200)
                )),
            ),
            (
                "attributes",
                false,
                svg(&format!("<g {}/>", joined(5_000, |n| format!(r#"a{n}="" "#)))),
            ),
            (
                "entities",
                false,
                format!(r#"<!DOCTYPE svg [<!ENTITY a "{}">]>{}"#, "a".repeat(100), svg(&"&a;".repeat(5_000))),
            ),
            (
                "long entities",
                false,
                format!(r#"<!DOCTYPE svg [<!ENTITY a "{}">]>{}"#, "a".repeat(1_000), svg("&a;")),
            ),
            (
                "elements in entities",
                false,
                format!(r#"<!DOCTYPE svg [<!ENTITY a "<g/>">]>{}"#, svg("&a;")),
            ),
        ] {
            let started = Instant::now();
            assert_eq!(readable(&file).is_some(), is_accepted, "{what}");
            assert!(started.elapsed() < Duration::from_secs(5), "{what} {:?}", started.elapsed());
        }
    }

    #[test]
    fn refuses_circles() {
        let circle = r##"<g id="a"><use href="#b"/></g><g id="b"><use href="#a"/></g>"##;
        assert!(readable(&svg(circle)).is_none());
    }
}
