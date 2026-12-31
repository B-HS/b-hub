//! Reads the document that `contract/memo` has, which the editor has made. The application reads the same files.

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use yrs::{
    Doc, ReadTxn, StateVector, Text, Transact, WriteTxn, Xml, XmlElementPrelim, XmlElementRef, XmlFragment, XmlFragmentRef, XmlTextPrelim,
};

use super::{
    MAX_BLOCKS, PAGE_ADDRESS, ROOT, SCHEMA_VERSION,
    block::{Outline, Titles},
    content::{Document, Refusal, check_update, decode_state_vector},
    edit::Editor,
    markdown,
    node::{Mark, Node},
    parse::{find_mentions, parse},
    place::{Missing, Place},
    public::{keep_public, to_json},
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

#[test]
fn reads_what_the_editor_has_written() {
    let document: Value = serde_json::from_str(include_str!("../../../contract/memo/document.json")).unwrap();
    assert_eq!(to_json(&sample(), &Titles::new()), document["content"]);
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
fn shows_visitors_only_what_is_public() {
    let (public, hidden) = ("11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222");
    let titles = Titles::from([(public.to_owned(), "여권".to_owned())]);
    let mut nodes = sample();
    keep_public(&mut nodes, &titles);
    let json = to_json(&nodes, &titles);
    let text = json.to_string();
    assert!(text.contains(public) && text.contains(r#""title":"여권""#));
    for secret in [hidden, "unsupported", "hologram"] {
        assert!(!text.contains(secret), "{secret}");
    }

    let link = |id: &str| Mark::new("link").with("href", json!(format!("{PAGE_ADDRESS}{id}#a")));
    let mut letters = vec![
        Node::letters("하나", vec![link(public), Mark::new("comment")]),
        Node::letters("둘", vec![link(hidden), Mark::new("bold")]),
        Node::letters("셋", vec![Mark::new("link").with("href", json!("https://example.com"))]),
        Node::new("dateMention")
            .with("from", json!("2026-12-29"))
            .with("reminder", json!("PT1H")),
    ];
    keep_public(&mut letters, &titles);
    let kinds = |node: &Node| node.marks.iter().map(|mark| mark.kind.clone()).collect::<Vec<_>>();
    assert_eq!(
        letters.iter().map(kinds).collect::<Vec<_>>(),
        [vec!["link"], vec!["bold"], vec!["link"], vec![]]
    );
    assert_eq!(letters[3].attributes.keys().collect::<Vec<_>>(), ["from"]);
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

fn text_of(nodes: &[Node]) -> String {
    let blocks = Outline::read(nodes, &Titles::new()).blocks;
    blocks.into_iter().map(|block| block.text).collect::<Vec<_>>().join("/")
}

fn at(place: Value) -> Place {
    serde_json::from_value(place).unwrap()
}

/// What an update makes of the sample, or of another document.
struct Page(Vec<Vec<u8>>);

impl Page {
    fn sample() -> Self {
        Self(vec![BASE64_STANDARD.decode(SAMPLE.trim()).unwrap()])
    }

    fn of(markdown: &str) -> Self {
        let mut page = Self(Vec::new());
        page.put(markdown);
        page
    }

    fn document(&self) -> Document {
        Document::load(&EMPTY, &self.0).unwrap()
    }

    fn nodes(&self) -> Vec<Node> {
        self.document().nodes()
    }

    fn markdown(&self) -> String {
        markdown::write(&self.nodes(), &titles())
    }

    /// Replaces everything with something else, as an update.
    fn rewritten(&self, markdown: &str) -> Vec<u8> {
        let mut wanted = parse(markdown).unwrap();
        find_mentions(&mut wanted, &titles());
        self.document().change(&titles(), |editor, body| editor.rewrite(body, &wanted)).1
    }

    /// Returns whether that changes anything.
    fn put(&mut self, markdown: &str) -> bool {
        let update = self.rewritten(markdown);
        let is_different = check_update(&EMPTY, &self.0, &update).unwrap();
        self.0.push(update);
        is_different
    }
}

#[test]
fn changes_nothing_when_it_gets_back_what_it_has_written() {
    let mut sample = Page::sample();
    let markdown = sample.markdown();
    assert!(!sample.put(&markdown));
    // Somebody else begins with nothing.
    let mut copy = Page::of(&markdown);
    assert_eq!(copy.markdown(), markdown);
    assert!(!copy.put(&markdown));
}

#[test]
fn changes_only_what_is_different() {
    let mut sample = Page::sample();
    let before = sample.nodes();
    let markdown = sample.markdown();
    let changed = markdown
        .replace("짐 싸기", "큰 짐 싸기")
        .replace("- [ ] 충전기", "- [x] 충전기")
        .replace("30만원", "35만원");
    let update = sample.rewritten(&changed);
    assert!(update.len() < 300, "{}", update.len());
    assert!(sample.put(&changed));
    assert_eq!(sample.markdown(), changed);
    let after = sample.nodes();
    let names = |nodes: &[Node]| {
        Outline::read(nodes, &Titles::new())
            .blocks
            .into_iter()
            .map(|block| block.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&before), names(&after), "every block keeps its name");
    let kinds = |nodes: &[Node]| nodes.iter().map(|node| node.kind.to_string()).collect::<Vec<_>>();
    assert_eq!(kinds(&before), kinds(&after), "what Markdown does not show is still there");
}

#[test]
fn keeps_what_somebody_else_writes_meanwhile() {
    let mut page = Page::of("하나 둘 셋\n\n끝");
    let mine = page.rewritten("하나 둘 셋 넷\n\n끝");
    let theirs = page.rewritten("영 하나 둘 셋\n\n끝\n\n더");
    page.0.extend([mine, theirs]);
    assert_eq!(page.markdown(), "영 하나 둘 셋 넷\n\n끝\n\n더\n");
}

#[test]
fn exchanges_what_points_somewhere_else() {
    let mut document = Page::of("준비 #여행 끝\n\nhttps://example.com/a\n\n$x$ 와 #집");
    let wanted = "준비 #일본 끝\n\nhttps://example.com/b\n\n$y$ 와 #집\n";
    assert!(document.put(wanted));
    assert_eq!(document.markdown(), wanted);
}

#[test]
fn keeps_colors_when_letters_change() {
    let mut page = Page::sample();
    let markdown = page.markdown();
    page.put(&markdown.replace("줄을", "줄도").replace("환전은", "환전만"));
    let nodes = page.nodes();
    let callout = nodes.iter().find(|node| &*node.kind == "callout").unwrap();
    assert_eq!(callout.string("color"), Some("yellow"));
    let highlight = nodes.iter().flat_map(|node| &node.children).flat_map(|node| &node.marks);
    let highlight = highlight.filter(|mark| mark.kind == "highlight").collect::<Vec<_>>();
    assert_eq!(highlight[0].string("color"), Some("yellow"));
}

#[test]
fn reads_markdown_as_blocks() {
    let kinds = |text: &str| {
        let nodes = parse(text).unwrap();
        let blocks = Outline::read(&nodes, &Titles::new()).blocks;
        blocks
            .into_iter()
            .map(|block| format!("{} {}", block.kind, block.text))
            .collect::<Vec<_>>()
    };
    for (text, expected) in [
        (
            "- [ ] 우유\n- [x] 달걀\n- 그냥",
            &["taskItem 우유", "taskItem 달걀", "bulletListItem 그냥"][..],
        ),
        ("7) 일곱\n8) 여덟", &["orderedListItem 일곱", "orderedListItem 여덟"]),
        (
            "#여행 #1번 # 2 #3 a#b \\#글자 #일/회의.",
            &["paragraph #여행 #1번 # 2 #3 a#b #글자 #일/회의."],
        ),
        ("> 💡 생각", &["callout ", "paragraph 생각"]),
        ("> 1 번", &["blockquote ", "paragraph 1 번"]),
        ("식은 $$x$$ 이다\n\n$$\ny\n$$", &["paragraph 식은 x 이다", "blockMath "]),
        ("<b>굵게</b>", &["paragraph <b>굵게</b>"]),
        ("<columns>\n\n하나\n\n</columns>", &["paragraph 하나"]),
        ("<tab>\n\n하나", &["paragraph 하나"]),
        ("</columns>\n\n하나", &["paragraph </columns>", "paragraph 하나"]),
        (
            "> <details>\n> <summary>접기</summary>\n>\n> 안\n\n밖\n\n</details>",
            &[
                "blockquote ",
                "details 접기",
                "paragraph 안",
                "paragraph 밖",
                "paragraph </details>",
            ],
        ),
        ("- # 제목", &["bulletListItem ", "heading 제목"]),
        ("```\n```", &["codeBlock "]),
        ("![그림](https://example.com/a.png)", &["image 그림"]),
        ("앞 ![그림](https://example.com/a.png)", &["paragraph 앞 그림"]),
        ("![그림](https://example.com/a.png) 뒤", &["paragraph 그림 뒤"]),
        ("1~2 3~4 ~~지움~~", &["paragraph 1~2 3~4 지움"]),
        ("", &[]),
    ] {
        assert_eq!(kinds(text), expected, "{text}");
    }
    assert!(parse(&"> ".repeat(70)).is_err());
    let tags = parse("#여행 #1번 # 2 #3 a#b \\#글자 #일/회의.").unwrap();
    let tags: Vec<_> = tags[0].children.iter().filter_map(|node| node.string("name")).collect();
    assert_eq!(tags, ["여행", "1번", "일/회의"]);
}

#[test]
fn writes_what_it_can_read_again() {
    for text in [
        "\\#여행 과 #여행",
        "1~2 3~4 \\~5",
        "**굵게** 와 *기울임* 과 ***둘 다***",
        "a \\< b, c > d, \\$5 와 \\$6",
        "<tabs>\n\n<tab title=\"&quot;1&quot; &amp; 2\">\n\n글\n\n</tab>\n\n</tabs>",
        "- 하나\n\n  ```js\n  a\n\n  b\n  ```\n- 둘",
        "[링크](https://example.com) 와 [페이지](/app/p/22222222-2222-4222-8222-222222222222)",
        "| a | b |\n| --- | --- |\n| \\| | `x\\|y` |",
        "> [기사 \\[1\\]](https://example.com/a \"bookmark\")\n>\n> 요약 \\#여행 1~2",
        "> [https://example.com/a](https://example.com/a \"bookmark\")",
        "> [기사](<https://example.com/a (b)> \"bookmark\")",
    ] {
        let page = Page::of(text);
        assert_eq!(page.markdown().trim_end(), text);
    }
}

#[test]
fn reads_a_quote_of_a_page_as_a_card() {
    let read = |text: &str| parse(text).unwrap();
    let nodes = read("앞\n\n> [기사 **하나**](https://example.com/a \"bookmark\")\n\n뒤");
    assert_eq!(&*nodes[1].kind, "blockquote", "a title with marks stays a link");

    let [card] = &read("> [기사](https://example.com/a \"bookmark\")\n>\n> 한 줄\n> 두 줄 #여행")[..] else {
        panic!("more than a card");
    };
    assert_eq!((&*card.kind, card.string("url")), ("bookmark", Some("https://example.com/a")));
    assert_eq!(
        (card.string("title"), card.string("description")),
        (Some("기사"), Some("한 줄 두 줄 #여행"))
    );
    assert!(card.has_name() && card.string("id").is_some());

    // Nothing that somebody has written below it gets lost.
    let quote = &read("> [기사](https://example.com/a \"bookmark\")\n>\n> 하나\n>\n> 둘")[0];
    let kinds: Vec<_> = quote.children.iter().map(|node| &*node.kind).collect();
    assert_eq!(
        (&*quote.kind, &kinds[..]),
        ("blockquote", &["bookmark", "paragraph", "paragraph"][..])
    );

    for text in [
        "[기사](https://example.com/a \"bookmark\")",
        "> [기사](https://example.com/a)",
        "> [기사](https://example.com/a \"bookmark\") 뒤",
        "> 앞 [기사](https://example.com/a \"bookmark\")",
        "> 앞\n>\n> [기사](https://example.com/a \"bookmark\")",
    ] {
        let blocks = Outline::read(&read(text), &Titles::new()).blocks;
        assert!(blocks.iter().all(|block| block.kind != "bookmark"), "{text}");
    }
}

#[test]
fn has_the_names_of_the_contract() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    for (kind, node) in schema["nodes"].as_object().unwrap() {
        let has_name = node["attributes"].as_array().is_some_and(|names| names.contains(&json!("id")));
        assert_eq!(Node::new(kind).has_name(), has_name, "{kind}");
    }
}

/// Names of the sample.
fn sample_id(number: u8) -> String {
    format!("00000000-0000-4000-8000-{number:012}")
}

impl Page {
    fn change(&mut self, change: impl FnOnce(&mut Editor<'_, '_>, &XmlFragmentRef) -> Result<(), Missing>) -> Result<(), Missing> {
        let (result, update) = self.document().change(&titles(), change);
        assert!(check_update(&EMPTY, &self.0, &update).is_ok());
        self.0.push(update);
        result
    }

    fn insert(&mut self, place: Value, markdown: &str) -> Result<(), Missing> {
        self.change(|editor, body| editor.insert_at(body, &at(place), parse(markdown).unwrap()))
    }
}

#[test]
fn puts_blocks_where_they_belong() {
    let mut page = Page::of("# 가\n\n하나\n\n## 나\n\n둘\n\n# 다\n\n- 셋\n- 넷");
    page.insert(json!("start"), "처음").unwrap();
    page.insert(json!("end"), "- 끝").unwrap();
    page.insert(json!({ "heading": "가" }), "가의 끝").unwrap();
    page.insert(json!({ "heading": "나" }), "나의 끝").unwrap();
    let blocks = Outline::read(&page.nodes(), &Titles::new()).blocks;
    let id = |text: &str| blocks.iter().find(|block| block.text == text).unwrap().id.clone();
    page.insert(json!({ "after": id("셋") }), "- 셋 반").unwrap();
    page.insert(json!({ "after": id("셋") }), "글").unwrap();
    page.insert(json!({ "after": id("하나") }), "하나 반").unwrap();
    assert_eq!(
        page.markdown(),
        "처음\n\n# 가\n\n하나\n\n하나 반\n\n## 나\n\n둘\n\n가의 끝\n\n나의 끝\n\n# 다\n\n- 셋\n- 셋 반\n- 넷\n- 끝\n\n글\n"
    );
    assert_eq!(page.insert(json!({ "heading": "라" }), "글"), Err(Missing));
    assert_eq!(page.insert(json!({ "after": "없음" }), "글"), Err(Missing));
}

#[test]
fn leaves_nothing_behind_that_the_editor_does_not_know() {
    let mut page = Page::sample();
    // The only item of a list in a list, the only text of a column, the only text of a quote, and a whole table.
    for number in [42, 44, 35, 31] {
        page.change(|editor, body| editor.delete(body, &sample_id(number)).map(drop))
            .unwrap();
    }
    let markdown = page.markdown();
    assert!(!markdown.contains("안쪽 목록") && !markdown.contains("왼쪽") && !markdown.contains("환전") && !markdown.contains("3박"));
    let nodes = page.nodes();
    let kinds: Vec<_> = nodes.iter().map(|node| &*node.kind).collect();
    assert!(!kinds.contains(&"table") && !kinds.contains(&"callout") && kinds.contains(&"columnList"));
    let mut open: Vec<_> = nodes.iter().collect();
    while let Some(node) = open.pop() {
        open.extend(&node.children);
        let can_be_empty = !["List", "Item", "Content", "Cell", "blockquote", "column", "tab"]
            .iter()
            .any(|end| node.kind.ends_with(end));
        assert!(can_be_empty || !node.children.is_empty(), "{} is empty", node.kind);
    }
    assert_eq!(
        page.change(|editor, body| editor.delete(body, &sample_id(42)).map(drop)),
        Err(Missing)
    );
}

#[test]
fn changes_the_text_of_one_block() {
    let mut page = Page::sample();
    page.change(|editor, body| editor.write_text(body, &sample_id(14), "짐 다 싸기"))
        .unwrap();
    page.change(|editor, body| editor.check(body, &sample_id(14), true)).unwrap();
    page.change(|editor, body| editor.write_text(body, &sample_id(2), "11월에 가족 모두와 갔다. 비행기는 샀고 호텔은 아직 못 샀다."))
        .unwrap();
    page.change(|editor, body| editor.write_text(body, &sample_id(43), "접었다"))
        .unwrap();
    page.change(|editor, body| editor.write_text(body, &sample_id(37), "let a;\nlet b;"))
        .unwrap();
    let markdown = page.markdown();
    for text in [
        "- [x] 짐 다 싸기\n  - [ ] 충전기",
        "11월에 **가족 모두**와 갔다. [비행기]",
        "<summary>접었다</summary>",
        "```rust\nlet a;\nlet b;\n```",
    ] {
        assert!(markdown.contains(text), "{text}");
    }
    assert_eq!(
        page.change(|editor, body| editor.write_text(body, &sample_id(31), "표")),
        Err(Missing)
    );
    assert_eq!(page.change(|editor, body| editor.check(body, &sample_id(16), true)), Err(Missing));
}

#[test]
fn moves_blocks_with_their_names() {
    let mut page = Page::of("하나\n\n- 둘\n- 셋");
    let id = Outline::read(&page.nodes(), &Titles::new()).blocks[2].id.clone();
    page.change(|editor, body| {
        let node = editor.delete(body, &id)?;
        editor.insert_at(body, &at(json!("start")), vec![node])
    })
    .unwrap();
    assert_eq!(page.markdown(), "- 셋\n\n하나\n\n- 둘\n");
    assert_eq!(Outline::read(&page.nodes(), &Titles::new()).blocks[0].id, id);
    assert_eq!(text_of(&page.nodes()), "셋/하나/둘");
}
