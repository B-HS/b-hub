//! Changes documents the way an editor would: only where something is different, so that what others write at the same time stays.

use std::{collections::HashMap, sync::Arc};

use serde_json::Value;
use yrs::{
    Any, In, Text, TransactionMut, Xml, XmlElementPrelim, XmlElementRef, XmlFragment, XmlFragmentRef, XmlOut, XmlTextPrelim, XmlTextRef,
    types::{Attrs, Delta},
};

use super::{
    block::Titles,
    markdown::Writer,
    node::{self, Mark, Node, TEXT},
};

/// Comparing longer lists with each other takes too much memory. What is in the middle of them is replaced then.
const MAX_COMPARED: usize = 4_000_000;

/// Something that a document has right below an element. Letters that follow each other are one part.
enum Part {
    Element(XmlElementRef, Node),
    Letters(XmlTextRef, Vec<Node>),
}

/// The same for what should be there.
enum Piece<'a> {
    Element(&'a Node),
    Letters(&'a [Node]),
}

/// What happens to the parts, from the first to the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Keep,
    Update { known: usize, wanted: usize },
    Insert { wanted: usize },
    Delete { known: usize },
}

/// Changes documents in one step.
pub struct Editor<'a, 'doc> {
    pub transaction: &'a mut TransactionMut<'doc>,
    /// The titles of the pages that the text names.
    pub titles: &'a Titles,
    /// Takes over everything that a block has, and not only what Markdown shows.
    pub is_exact: bool,
}

impl Part {
    fn kind(&self) -> &str {
        match self {
            Self::Element(_, node) => &node.kind,
            Self::Letters(..) => TEXT,
        }
    }
}

impl Piece<'_> {
    fn kind(&self) -> &str {
        match self {
            Self::Element(node) => &node.kind,
            Self::Letters(_) => TEXT,
        }
    }
}

impl Editor<'_, '_> {
    /// Makes sure that there is what is wanted below an element, and changes as little as possible for that. What Markdown cannot show
    /// stays as it is, wherever the text around it is the same.
    pub fn rewrite(&mut self, parent: &XmlFragmentRef, wanted: &[Node]) {
        let known = self.parts(parent);
        let wanted = pieces(wanted);
        let writer = Writer { titles: self.titles };
        let known_texts: Vec<_> = known
            .iter()
            .map(|part| match part {
                Part::Element(_, node) if self.is_exact => format!("{node:?}"),
                Part::Letters(_, letters) if self.is_exact => format!("{letters:?}"),
                Part::Element(_, node) => writer.part(node),
                Part::Letters(_, letters) => writer.inline(letters),
            })
            .collect();
        let wanted_texts: Vec<_> = wanted
            .iter()
            .map(|piece| match piece {
                Piece::Element(node) if self.is_exact => format!("{node:?}"),
                Piece::Letters(letters) if self.is_exact => format!("{letters:?}"),
                Piece::Element(node) => writer.part(node),
                Piece::Letters(letters) => writer.inline(letters),
            })
            .collect();
        let steps = plan(&known, &known_texts, &wanted, &wanted_texts, self.is_exact);
        let mut index = 0;
        for step in steps {
            match step {
                Step::Keep => index += 1,
                Step::Update {
                    known: part,
                    wanted: piece,
                } => {
                    match (&known[part], &wanted[piece]) {
                        (Part::Element(element, node), Piece::Element(wanted)) => self.update(element, node, wanted),
                        (Part::Letters(text, letters), Piece::Letters(wanted)) => self.write(text, letters, wanted),
                        _ => {}
                    }
                    index += 1;
                }
                Step::Insert { wanted: piece } => {
                    self.insert_piece(parent, index, &wanted[piece]);
                    index += 1;
                }
                Step::Delete { .. } => parent.remove_range(self.transaction, index, 1),
            }
        }
    }

    /// Puts new blocks before the one that has this place now.
    pub fn insert(&mut self, parent: &XmlFragmentRef, index: u32, nodes: &[Node]) {
        for (piece, index) in pieces(nodes).iter().zip(index..) {
            self.insert_piece(parent, index, piece);
        }
    }

    fn insert_piece(&mut self, parent: &XmlFragmentRef, index: u32, piece: &Piece<'_>) {
        match piece {
            Piece::Letters(letters) => {
                let text = parent.insert(self.transaction, index, XmlTextPrelim::new(""));
                self.write(&text, &[], letters);
            }
            Piece::Element(node) => {
                let element = parent.insert(self.transaction, index, XmlElementPrelim::empty(&*node.kind));
                for (name, value) in &node.attributes {
                    self.set(&element, name, value);
                }
                self.insert(element.as_ref(), 0, &node.children);
            }
        }
    }

    pub fn set(&mut self, element: &XmlElementRef, name: &str, value: &Value) {
        if let Some(value) = to_any(value) {
            element.insert_attribute(self.transaction, name, value);
        }
    }

    fn parts(&self, parent: &XmlFragmentRef) -> Vec<Part> {
        let parts = parent.children(self.transaction).filter_map(|child| match child {
            XmlOut::Element(element) => {
                let node = Node::read(self.transaction, &element);
                Some(Part::Element(element, node))
            }
            XmlOut::Text(text) => {
                let mut letters = Vec::new();
                node::read_text(self.transaction, &text, &mut letters);
                Some(Part::Letters(text, letters))
            }
            // Nothing puts these into a document.
            XmlOut::Fragment(_) => None,
        });
        parts.collect()
    }

    /// Changes a block into another one of the same kind.
    pub fn update(&mut self, element: &XmlElementRef, known: &Node, wanted: &Node) {
        let names: Vec<&str> = if self.is_exact {
            let names = known.attributes.keys().chain(wanted.attributes.keys());
            names.map(String::as_str).filter(|name| *name != "id").collect()
        } else {
            shown_attributes(&known.kind).to_vec()
        };
        for name in names {
            match (known.attributes.get(name), wanted.attributes.get(name)) {
                (known, wanted) if known == wanted => {}
                (_, Some(value)) => self.set(element, name, value),
                (_, None) => element.remove_attribute(self.transaction, &name),
            }
        }
        if !self.is_exact && &*known.kind == "table" && !known.is("hasHeaderRow") {
            // Markdown has no tables without a head.
            let mut wanted = wanted.clone();
            for cell in wanted.children.iter_mut().flat_map(|row| &mut row.children) {
                cell.kind = "tableCell".into();
            }
            self.rewrite(element.as_ref(), &wanted.children);
        } else {
            self.rewrite(element.as_ref(), &wanted.children);
        }
    }

    /// Writes other letters into a line. Those that stay keep their marks, and the others get none.
    pub fn rewrite_text(&mut self, line: &XmlElementRef, text: &str, is_code: bool) {
        let parts = self.parts(line.as_ref());
        if let [Part::Letters(known_text, letters)] = &parts[..] {
            let known: String = letters.iter().map(|node| node.text.as_str()).collect();
            let same = known.chars().zip(text.chars()).take_while(|(one, other)| one == other).count();
            let left = known.chars().count().min(text.chars().count()) - same;
            let same_at_end = known.chars().rev().zip(text.chars().rev()).take(left);
            let same_at_end = same_at_end.take_while(|(one, other)| one == other).count();
            let bytes = |text: &str, letters: usize| text.chars().take(letters).map(char::len_utf8).sum::<usize>();
            let start = bytes(&known, same);
            let gone = bytes(&known, known.chars().count() - same_at_end) - start;
            let new = &text[start..bytes(text, text.chars().count() - same_at_end)];
            if is_code || !new.contains('\n') {
                self.exchange(known_text, start, gone, [(new.to_owned(), Attrs::new())]);
                return;
            }
        }
        let mut wanted = Vec::new();
        for (index, part) in text.split('\n').enumerate() {
            if index > 0 {
                wanted.push(if is_code {
                    Node::letters("\n", Vec::new())
                } else {
                    Node::new("hardBreak")
                });
            }
            if !part.is_empty() {
                wanted.push(Node::letters(part, Vec::new()));
            }
        }
        self.rewrite(line.as_ref(), &wanted);
    }

    /// Changes the letters between the first and the last one that are different.
    fn write(&mut self, text: &XmlTextRef, known: &[Node], wanted: &[Node]) {
        let mut marks = Vec::new();
        let known = letters_of(known, &mut marks);
        let wanted = letters_of(wanted, &mut marks);
        let same = known.iter().zip(&wanted).take_while(|(one, other)| one == other).count();
        let (known, new) = (&known[same..], &wanted[same..]);
        let same_at_end = known
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(one, other)| one == other)
            .count();
        let (gone, new) = (&known[..known.len() - same_at_end], &new[..new.len() - same_at_end]);
        let length = |letters: &[(char, usize)]| letters.iter().map(|(letter, _)| letter.len_utf8()).sum();
        let new = new.chunk_by(|(_, one), (_, other)| one == other).map(|run| {
            let letters: String = run.iter().map(|(letter, _)| letter).collect();
            (letters, to_attributes(&marks[run[0].1]))
        });
        self.exchange(text, length(&wanted[..same]), length(gone), new);
    }

    /// Takes bytes out of a text and puts something else there.
    fn exchange(&mut self, text: &XmlTextRef, start: usize, gone: usize, new: impl IntoIterator<Item = (String, Attrs)>) {
        let length = |bytes| u32::try_from(bytes).unwrap_or(u32::MAX);
        let mut changes: Vec<Delta<In>> = Vec::new();
        if start > 0 {
            changes.push(Delta::Retain(length(start), None));
        }
        if gone > 0 {
            changes.push(Delta::Deleted(length(gone)));
        }
        let new = new.into_iter().filter(|(letters, _)| !letters.is_empty());
        changes.extend(new.map(|(letters, marks)| Delta::Inserted(letters.into(), Some(Box::new(marks)))));
        text.apply_delta(self.transaction, changes);
    }
}

/// Decides what to keep, to change, to add and to delete.
fn plan(known: &[Part], known_texts: &[String], wanted: &[Piece<'_>], wanted_texts: &[String], is_exact: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    let (mut part, mut piece) = (0, 0);
    let same = align(known_texts, wanted_texts);
    for (next_part, next_piece) in same.into_iter().chain([(known.len(), wanted.len())]) {
        // What is between two parts that stay is changed into each other, as long as it is of the same kind.
        while piece < next_piece {
            let twin = (part..next_part).find(|index| {
                let kind = known[*index].kind();
                kind == wanted[piece].kind() && !known_texts[*index].is_empty() && !is_atom(kind)
            });
            if let Some(twin) = twin {
                steps.extend((part..twin).map(|known| Step::Delete { known }));
                steps.push(Step::Update {
                    known: twin,
                    wanted: piece,
                });
                part = twin + 1;
            } else {
                steps.push(Step::Insert { wanted: piece });
            }
            piece += 1;
        }
        steps.extend((part..next_part).map(|known| Step::Delete { known }));
        if next_part < known.len() {
            steps.push(Step::Keep);
        }
        (part, piece) = (next_part + 1, next_piece + 1);
    }
    if !is_exact {
        spare(&mut steps, known, known_texts);
    }
    steps
}

/// Keeps what Markdown does not show, because nobody could have meant to delete it. Empty paragraphs only stay between others that do.
fn spare(steps: &mut [Step], known: &[Part], texts: &[String]) {
    let is_empty = |step: &Step| matches!(step, Step::Delete { known } if texts[*known].is_empty());
    let is_everything_empty = texts.iter().all(String::is_empty);
    for index in 0..steps.len() {
        let Step::Delete { known: part } = steps[index] else { continue };
        if !texts[part].is_empty() || matches!(known[part], Part::Letters(..)) {
            continue;
        }
        let stays = |step: Option<&Step>| step.is_none_or(|step| matches!(step, Step::Keep | Step::Update { .. }));
        let is_between = !is_everything_empty
            && stays(steps[..index].iter().rev().find(|step| !is_empty(step)))
            && stays(steps[index + 1..].iter().find(|step| !is_empty(step)));
        if known[part].kind() != "paragraph" || is_between {
            steps[index] = Step::Keep;
        }
    }
}

/// Finds the longest list of texts that both have in the same order, as pairs of their places.
fn align(known: &[String], wanted: &[String]) -> Vec<(usize, usize)> {
    let start = known.iter().zip(wanted).take_while(|(one, other)| one == other).count();
    let end = known[start..]
        .iter()
        .rev()
        .zip(wanted[start..].iter().rev())
        .take_while(|(one, other)| one == other)
        .count();
    let (rows, columns) = (known.len() - start - end, wanted.len() - start - end);
    let mut pairs: Vec<_> = (0..start).map(|place| (place, place)).collect();
    if rows * columns <= MAX_COMPARED {
        // How many there are from two places on, row by row from the last.
        let width = columns + 1;
        let mut counts = vec![0_u16; (rows + 1) * width];
        for row in (0..rows).rev() {
            for column in (0..columns).rev() {
                counts[row * width + column] = if known[start + row] == wanted[start + column] {
                    counts[(row + 1) * width + column + 1] + 1
                } else {
                    counts[(row + 1) * width + column].max(counts[row * width + column + 1])
                };
            }
        }
        let (mut row, mut column) = (0, 0);
        while row < rows && column < columns {
            if known[start + row] == wanted[start + column] {
                pairs.push((start + row, start + column));
                row += 1;
                column += 1;
            } else if counts[(row + 1) * width + column] >= counts[row * width + column + 1] {
                row += 1;
            } else {
                column += 1;
            }
        }
    }
    pairs.extend((0..end).rev().map(|place| (known.len() - 1 - place, wanted.len() - 1 - place)));
    pairs
}

fn pieces(nodes: &[Node]) -> Vec<Piece<'_>> {
    let is_text = |node: &Node| &*node.kind == TEXT;
    let runs = nodes.chunk_by(move |one, other| is_text(one) && is_text(other));
    runs.map(|run| {
        if is_text(&run[0]) {
            Piece::Letters(run)
        } else {
            Piece::Element(&run[0])
        }
    })
    .collect()
}

/// The attributes that can be seen in Markdown. The others stay when a block changes.
fn shown_attributes(kind: &str) -> &'static [&'static str] {
    match kind {
        "heading" => &["level"],
        "taskItem" => &["checked"],
        "codeBlock" => &["language"],
        "orderedList" => &["start"],
        "blockMath" => &["latex"],
        "callout" => &["icon"],
        "tab" => &["title"],
        "column" => &["width"],
        "image" => &["fileId", "url", "caption"],
        _ => &[],
    }
}

/// Whether something has no text to change, but only points to something. What it points to makes it what it is, so another one takes its place.
fn is_atom(kind: &str) -> bool {
    matches!(
        kind,
        "childPage"
            | "pageLink"
            | "video"
            | "audio"
            | "file"
            | "drawing"
            | "bookmark"
            | "embed"
            | "map"
            | "inlineMath"
            | "pageMention"
            | "dateMention"
            | "tag"
    )
}

/// Every letter with the number of its marks. Colors and fonts are left out, because Markdown does not show them.
fn letters_of(nodes: &[Node], known: &mut Vec<Vec<Mark>>) -> Vec<(char, usize)> {
    let mut letters = Vec::new();
    for node in nodes {
        let shown = node
            .marks
            .iter()
            .filter(|mark| mark.kind != "textStyle")
            .map(|mark| match &*mark.kind {
                "highlight" => Mark::new("highlight"),
                _ => mark.clone(),
            });
        let shown: Vec<_> = shown.collect();
        let number = known.iter().position(|marks| *marks == shown).unwrap_or_else(|| {
            known.push(shown);
            known.len() - 1
        });
        letters.extend(node.text.chars().map(|letter| (letter, number)));
    }
    letters
}

fn to_attributes(marks: &[Mark]) -> Attrs {
    let attributes = marks.iter().map(|mark| {
        let values = mark
            .attributes
            .iter()
            .filter_map(|(name, value)| Some((name.clone(), to_any(value)?)));
        (Arc::from(&*mark.kind), Any::from(values.collect::<HashMap<_, _>>()))
    });
    attributes.collect()
}

fn to_any(value: &Value) -> Option<Any> {
    serde_json::from_value(value.clone()).ok()
}
