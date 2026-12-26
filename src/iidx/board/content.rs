use serde_json::{Map, Value};

use crate::{
    domain::Domain,
    heavy::{self, Lane},
    iidx::{
        error::{IidxError, Result},
        file::{FILE_PATH, Purpose, read_key},
    },
    javascript::json,
    rich_text::{self, MarkKind, NodeKind, Rules},
};

pub const MAX_BYTES: usize = 200 * 1024;

const RULES: Rules = Rules {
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
    max_bytes: MAX_BYTES,
    max_images: Some(20),
    max_image_description: Some(200),
};

/// Posts only show pictures that were uploaded for one. Whose they are does not matter.
fn is_board_file(source: &str) -> bool {
    let key = source.strip_prefix(FILE_PATH).and_then(read_key);
    key.is_some_and(|(purpose, _)| purpose == Purpose::Board)
}

/// Checks the text of a post, and returns it the way it is stored.
pub async fn check(content: Map<String, Value>) -> Result<String> {
    let checked = heavy::run(Domain::Iidx, Lane::Shared, move || {
        rich_text::parse(&Value::Object(content), &RULES).map(|document| json::to_string(&document))
    });
    checked.await?.map_err(|error| {
        tracing::debug!(%error, "the text of a post was refused");
        IidxError::InvalidContent
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/rich-text.json")) {
            let result = rich_text::parse(&input, &RULES).map_or_else(|error| error.to_string(), |document| json::to_string(&document));
            assert_eq!(output, result, "{input}");
        }
    }
}
