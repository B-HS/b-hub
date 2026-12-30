//! Cuts a text into parts that are short enough to be compared with a question.

use super::block::Block;
use crate::text::truncated;

/// About how long a part is. That is a few paragraphs, which mostly are about one thing.
const WANTED_CHARS: usize = 1200;
/// A heading begins another part only after so much text. Otherwise lists of short sections would fall apart.
const MIN_CHARS: usize = 300;
const MAX_PATH_CHARS: usize = 200;
/// Nobody asks about what is further down.
const MAX_CHUNKS: usize = 1000;

/// A part of a text. It begins with the headings that it is under, because the text often makes no sense without them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// The block that it begins with.
    pub block_id: String,
    pub content: String,
}

struct Cutter<'a> {
    /// The headings above, with their levels.
    headings: Vec<(u64, &'a str)>,
    chunks: Vec<Chunk>,
    current: Option<Chunk>,
    /// How much is written in the current part, without the headings above it.
    length: usize,
}

impl Cutter<'_> {
    fn path(&self) -> String {
        let path = self.headings.iter().map(|(_, text)| *text).collect::<Vec<_>>().join(" / ");
        truncated(&path, MAX_PATH_CHARS)
    }

    fn finish(&mut self) {
        self.chunks.extend(self.current.take());
        self.length = 0;
    }

    fn add(&mut self, block_id: &str, line: &str) {
        let length = line.chars().count();
        if self.length + length > WANTED_CHARS {
            self.finish();
        }
        let path = self.path();
        let chunk = self.current.get_or_insert_with(|| Chunk {
            block_id: block_id.to_owned(),
            content: path,
        });
        if !chunk.content.is_empty() {
            chunk.content.push('\n');
        }
        chunk.content.push_str(line);
        self.length += length;
    }
}

/// Cuts what is written in some blocks into parts, in the order of reading.
pub fn cut(blocks: &[Block]) -> Vec<Chunk> {
    let mut cutter = Cutter {
        headings: Vec::new(),
        chunks: Vec::new(),
        current: None,
        length: 0,
    };
    for block in blocks.iter().filter(|block| !block.text.trim().is_empty()) {
        if cutter.chunks.len() >= MAX_CHUNKS {
            break;
        }
        let level = (block.kind == "heading").then(|| block.props.get("level").and_then(serde_json::Value::as_u64).unwrap_or(1));
        if let Some(level) = level {
            if cutter.length >= MIN_CHARS {
                cutter.finish();
            }
            cutter.headings.retain(|(above, _)| *above < level);
        }
        let mark = match block.is_checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        for piece in pieces(block.text.trim()) {
            cutter.add(&block.id, &format!("{mark}{piece}"));
        }
        if let Some(level) = level {
            cutter.headings.push((level, block.text.trim()));
        }
    }
    cutter.finish();
    cutter.chunks.truncate(MAX_CHUNKS);
    cutter.chunks
}

/// Cuts a long text where a sentence, a line or at least a word ends.
fn pieces(mut text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    while let Some((end, _)) = text.char_indices().nth(WANTED_CHARS) {
        let part = &text[..end];
        let after = |ends: &[char]| part.rfind(ends).map(|at| at + part[at..].chars().next().map_or(1, char::len_utf8));
        let is_long_enough = |at: &usize| *at >= part.len() / 2;
        let cut = after(&['\n'])
            .filter(is_long_enough)
            .or_else(|| after(&['.', '!', '?', '。']).filter(is_long_enough))
            .or_else(|| after(&[' ']).filter(is_long_enough))
            .unwrap_or(end);
        pieces.push(text[..cut].trim());
        text = text[cut..].trim_start();
    }
    pieces.push(text);
    pieces
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn block(id: &str, kind: &str, text: &str, props: &serde_json::Value) -> Block {
        Block {
            id: id.to_owned(),
            parent_id: None,
            kind: kind.to_owned(),
            text: text.to_owned(),
            is_checked: (kind == "taskItem").then_some(true),
            props: props.as_object().cloned().unwrap_or_default(),
        }
    }

    #[test]
    fn keeps_sections_together_with_the_headings_above() {
        let long = "배포는 금요일에 한다. ".repeat(30);
        let blocks = [
            block("1", "heading", "회의록", &json!({ "level": 1 })),
            block("2", "paragraph", "짧은 말", &json!({})),
            block("3", "heading", "배포", &json!({ "level": 2 })),
            block("4", "paragraph", &long, &json!({})),
            block("5", "heading", "다음 일", &json!({ "level": 2 })),
            block("6", "taskItem", "서버 확인", &json!({})),
        ];
        let chunks = cut(&blocks);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].block_id, "1");
        assert!(chunks[0].content.starts_with("회의록\n짧은 말\n배포\n배포는"));
        assert_eq!(chunks[1].block_id, "5");
        assert_eq!(chunks[1].content, "회의록\n다음 일\n[x] 서버 확인");
        assert_eq!(cut(&[block("1", "paragraph", "  ", &json!({}))]), []);
    }

    #[test]
    fn cuts_long_texts_where_a_sentence_ends() {
        let text = "가나다라마바사. ".repeat(400);
        let chunks = cut(&[block("1", "paragraph", &text, &json!({}))]);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.content.chars().count() <= WANTED_CHARS);
            assert!(chunk.content.ends_with('.') && chunk.content.starts_with('가'));
        }
        let endless = "가".repeat(WANTED_CHARS * 2 + 5);
        let lengths: Vec<_> = cut(&[block("1", "paragraph", &endless, &json!({}))])
            .iter()
            .map(|chunk| chunk.content.chars().count())
            .collect();
        assert_eq!(lengths, [WANTED_CHARS, WANTED_CHARS, 5]);
    }
}
