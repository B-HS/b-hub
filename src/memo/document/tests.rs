//! Reads the document that `contract/memo` has, which the editor has made. The application reads the same files.

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Map, Value, json};
use yrs::{
    Doc, ReadTxn, StateVector, Text, Transact, WriteTxn, Xml, XmlElementPrelim, XmlElementRef, XmlFragment, XmlFragmentRef, XmlTextPrelim,
};

use super::{
    MAX_BLOCKS, ROOT, SCHEMA_VERSION,
    block::{Outline, Titles},
    content::{Document, Refusal, check_update, decode_state_vector},
    markdown,
    node::{Node, TEXT},
};

const SAMPLE: &str = include_str!("../../../contract/memo/document.yjs.txt");
const SCHEMA: &str = include_str!("../../../contract/memo/schema.json");
const EMPTY: [u8; 2] = [0, 0];

fn sample() -> Vec<Node> {
    let state = BASE64_STANDARD.decode(SAMPLE.trim()).unwrap();
    Document::load(&state, &[]).unwrap().nodes()
}

fn titles() -> Titles {
    [
        ("11111111-1111-4111-8111-111111111111", "여권 [가족]"),
        ("22222222-2222-4222-8222-222222222222", ""),
    ]
    .map(|(id, title)| (id.to_owned(), title.to_owned()))
    .into()
}

/// The form in which the editor itself shows a document.
fn to_json(node: &Node) -> Value {
    let mut object = Map::from_iter([("type".to_owned(), json!(&*node.kind))]);
    if &*node.kind == TEXT {
        object.insert("text".to_owned(), json!(node.text));
    }
    if !node.attributes.is_empty() {
        object.insert("attrs".to_owned(), json!(node.attributes));
    }
    if !node.children.is_empty() {
        object.insert("content".to_owned(), node.children.iter().map(to_json).collect());
    }
    let marks: Vec<_> = node
        .marks
        .iter()
        .map(|mark| {
            if mark.attributes.is_empty() {
                json!({ "type": mark.kind })
            } else {
                json!({ "type": mark.kind, "attrs": mark.attributes })
            }
        })
        .collect();
    if !marks.is_empty() {
        object.insert("marks".to_owned(), json!(marks));
    }
    object.into()
}

#[test]
fn reads_what_the_editor_has_written() {
    let expected: Value = serde_json::from_str(include_str!("../../../contract/memo/document.json")).unwrap();
    let nodes: Vec<_> = sample().iter().map(to_json).collect();
    assert_eq!(json!({ "type": "doc", "content": nodes }), expected);
}

#[test]
fn lists_the_blocks_of_the_sample() {
    let outline = Outline::read(&sample(), &titles());
    let blocks = serde_json::to_string_pretty(&outline.blocks).unwrap();
    let expected: Value = serde_json::from_str(include_str!("../../../contract/memo/document.blocks.json")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&blocks).unwrap(), expected, "{blocks}");
    assert_eq!(outline.links.len(), 5);
    assert_eq!(outline.links.iter().filter(|link| link.is_synced).count(), 1);
    assert_eq!(outline.snippet(17), "오사카 여행 준비 11월에 가족");
    assert_eq!(outline.snippet(2), "오사");
}

#[test]
fn writes_the_sample_as_markdown() {
    let text = markdown::write(&sample(), &titles());
    assert_eq!(text, include_str!("../../../contract/memo/document.md"), "{text}");
}

#[test]
fn knows_the_version_of_the_contract() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    assert_eq!(schema["version"], SCHEMA_VERSION);
    assert_eq!(schema["root"], ROOT);
}

/// Somebody who writes. Each has a document of their own.
struct Writer {
    doc: Doc,
    body: XmlFragmentRef,
}

impl Writer {
    fn new() -> Self {
        let doc = Doc::new();
        let body = doc.transact_mut().get_or_insert_xml_fragment(ROOT);
        Self { doc, body }
    }

    /// Does something, and tells what others need to know of it.
    fn write(&self, change: impl FnOnce(&mut yrs::TransactionMut<'_>, &XmlFragmentRef)) -> Vec<u8> {
        let before = self.doc.transact().state_vector();
        change(&mut self.doc.transact_mut(), &self.body);
        self.doc.transact().encode_state_as_update_v1(&before)
    }

    fn paragraph(&self, id: &str, text: &str) -> Vec<u8> {
        self.write(|transaction, body| {
            let paragraph = body.push_back(transaction, XmlElementPrelim::empty("paragraph"));
            paragraph.insert_attribute(transaction, "id", id);
            paragraph.push_back(transaction, XmlTextPrelim::new(text));
        })
    }

    /// Puts elements into each other, and returns the last one.
    fn nest(&self, depth: usize) -> Vec<u8> {
        self.write(|transaction, body| {
            let mut element: XmlElementRef = body.push_back(transaction, XmlElementPrelim::empty("blockquote"));
            for _ in 1..depth {
                element = element.push_back(transaction, XmlElementPrelim::empty("blockquote"));
            }
        })
    }
}

fn texts(state: &[u8], updates: &[Vec<u8>]) -> Vec<String> {
    let nodes = Document::load(state, updates).unwrap().nodes();
    Outline::read(&nodes, &Titles::new())
        .blocks
        .into_iter()
        .map(|block| block.text)
        .collect()
}

#[test]
fn puts_together_what_two_devices_have_written() {
    let phone = Writer::new();
    let first = phone.paragraph("a", "여권");
    let laptop = Writer::new();
    let second = laptop.paragraph("b", "환전");
    for updates in [[first.clone(), second.clone()], [second, first.clone()]] {
        assert_eq!(check_update(&EMPTY, &updates[..1], &updates[1]), Ok(true));
        let mut texts = texts(&EMPTY, &updates);
        texts.sort();
        assert_eq!(texts, ["여권", "환전"]);
        // Somebody who has the first already only gets the second.
        let known = decode_state_vector(&yrs::updates::encoder::Encode::encode_v1(&phone.doc.transact().state_vector())).unwrap();
        let missing = Document::load(&EMPTY, &updates).unwrap().encode_since(&known);
        assert_eq!(self::texts(&first, &[missing]).len(), 2);
    }
}

#[test]
fn refuses_what_builds_on_something_missing() {
    let writer = Writer::new();
    let first = writer.paragraph("a", "하나");
    let second = writer.paragraph("b", "둘");
    assert_eq!(check_update(&EMPTY, &[], &second), Err(Refusal::Behind));
    assert_eq!(check_update(&EMPTY, &[first], &second), Ok(true));
    // Deletes something that nobody has written.
    assert_eq!(check_update(&EMPTY, &[], &[0, 1, 7, 1, 0, 3]), Err(Refusal::Behind));
}

#[test]
fn notices_what_it_has_already() {
    let writer = Writer::new();
    let first = writer.paragraph("a", "하나");
    let deleted = writer.write(|transaction, body| body.remove_range(transaction, 0, 1));
    let both = [first.clone(), deleted.clone()];
    let state = Document::load(&EMPTY, &both).unwrap().encode();
    for update in [&first, &deleted] {
        assert_eq!(check_update(&EMPTY, &both, update), Ok(false));
        assert_eq!(check_update(&state, &[], update), Ok(false), "after everything was put together");
    }
    assert_eq!(check_update(&EMPTY, &[first], &deleted), Ok(true));
}

#[test]
fn refuses_what_nobody_could_read() {
    for update in [&b"abc"[..], &[], &[1]] {
        assert_eq!(check_update(&EMPTY, &[], update), Err(Refusal::Invalid));
    }
    let whole = Writer::new().paragraph("a", "글");
    for end in 0..whole.len() {
        assert!(check_update(&EMPTY, &[], &whole[..end]).is_err(), "{end}");
    }
}

#[test]
fn survives_documents_that_are_too_deep() {
    assert_eq!(check_update(&EMPTY, &[], &Writer::new().nest(200)), Ok(true));
    // As many as fit into one update.
    let writer = Writer::new();
    let deep = writer.nest(60_000);
    assert_eq!(check_update(&EMPTY, &[], &deep), Err(Refusal::TooLarge));

    let shallow = Writer::new();
    let first = shallow.nest(200);
    let deeper = shallow.write(|transaction, body| {
        let mut element: XmlElementRef = body.get(transaction, 0).and_then(yrs::XmlOut::into_xml_element).unwrap();
        while let Some(child) = element.get(transaction, 0).and_then(yrs::XmlOut::into_xml_element) {
            element = child;
        }
        element.push_back(transaction, XmlElementPrelim::empty("paragraph"));
    });
    assert_eq!(check_update(&EMPTY, &[first], &deeper), Err(Refusal::TooLarge));
}

#[test]
fn lets_somebody_with_too_many_blocks_delete_some() {
    let writer = Writer::new();
    let full = writer.write(|transaction, body| {
        for index in 0..=MAX_BLOCKS {
            let paragraph = body.push_back(transaction, XmlElementPrelim::empty("paragraph"));
            paragraph.insert_attribute(transaction, "id", index.to_string());
        }
    });
    assert_eq!(check_update(&EMPTY, &[], &full), Err(Refusal::TooLarge));
    let stored = [full];
    assert_eq!(check_update(&EMPTY, &stored, &writer.paragraph("more", "")), Err(Refusal::TooLarge));

    let writer = Writer::new();
    writer
        .doc
        .transact_mut()
        .apply_update(yrs::updates::decoder::Decode::decode_v1(&stored[0]).unwrap())
        .unwrap();
    let fewer = writer.write(|transaction, body| body.remove_range(transaction, 0, 1));
    assert_eq!(check_update(&EMPTY, &stored, &fewer), Ok(true));
}

#[test]
fn gives_every_block_its_own_name() {
    let writer = Writer::new();
    let updates = ["a", "a", &"길".repeat(40)].map(|id| writer.paragraph(id, "글"));
    let read = || Outline::read(&Document::load(&EMPTY, &updates).unwrap().nodes(), &Titles::new());
    let names: Vec<_> = read().blocks.into_iter().map(|block| block.id).collect();
    assert_eq!(names[0], "a");
    assert_ne!(names[1], "a");
    assert!(names.iter().all(|name| name.len() <= 36));
    assert_eq!(names, read().blocks.into_iter().map(|block| block.id).collect::<Vec<_>>());
}

#[test]
fn does_not_believe_every_state_vector() {
    assert_eq!(decode_state_vector(&[0]), Some(StateVector::default()));
    assert!(decode_state_vector(&[0xff, 0xff, 0xff, 0xff, 0x0f, 1, 1]).is_none());
    assert!(decode_state_vector(&[]).is_none());
}

#[test]
fn keeps_what_only_looks_like_markdown() {
    let write = |text: &str| {
        let update = Writer::new().paragraph("a", text);
        markdown::write(&Document::load(&EMPTY, &[update]).unwrap().nodes(), &Titles::new())
            .trim_end()
            .to_owned()
    };
    for (text, expected) in [
        ("# 제목 아님", "\\# 제목 아님"),
        ("#1 목표", "#1 목표"),
        ("- 줄표", "\\- 줄표"),
        ("-3도", "-3도"),
        ("1. 번호", "1\\. 번호"),
        ("2026. 12. 29", "2026\\. 12. 29"),
        ("> 인용", "\\> 인용"),
        ("---", "\\---"),
        ("a_b _c_", "a_b \\_c\\_"),
        ("~~취소~~ 1~2", "\\~\\~취소\\~\\~ 1~2"),
    ] {
        assert_eq!(write(text), expected);
    }
}

#[test]
fn closes_marks_before_spaces() {
    let writer = Writer::new();
    let update = writer.write(|transaction, body| {
        let paragraph = body.push_back(transaction, XmlElementPrelim::empty("paragraph"));
        paragraph.insert_attribute(transaction, "id", "a");
        let text = paragraph.push_back(transaction, XmlTextPrelim::new("앞 굵게  뒤"));
        let bold = [("bold".into(), yrs::Any::Map(std::sync::Arc::default()))];
        // The document counts bytes unless it is told otherwise.
        let [start, length] = ["앞", " 굵게 "].map(|part| u32::try_from(part.len()).unwrap());
        text.format(transaction, start, length, bold.into());
    });
    let text = markdown::write(&Document::load(&EMPTY, &[update]).unwrap().nodes(), &Titles::new());
    assert_eq!(text, "앞 **굵게**  뒤\n");
}
