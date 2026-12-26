use std::sync::LazyLock;

use regex::Regex;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::javascript::text::{WHITESPACE, is_whitespace, trim};

const ID_HASH_BYTES: usize = 16;
const ID_PREFIX: &str = "chart-";
const TILDES: [char; 3] = ['〜', '～', '∼'];
/// The second sheet writes this title without the last quotation mark.
const ALIAS: (&str, &str) = (r#"Life Is A Game ft.DD"ナカタ"Metal""#, r#"Life Is A Game ft.DD"ナカタ"Metal"#);
/// The game writes 焱影 as 火影.
const MATCH_ALIAS: (&str, &str) = ("火影", "焱影");

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("[{WHITESPACE}]+")).expect("the pattern is valid"));
static LATIN_MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\p{Script=Latin})\p{M}+").expect("the pattern is valid"));
static DECORATIONS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{So}+").expect("the pattern is valid"));

/// Names a chart after its title. Records refer to it and the browser extension computes it as well, so it must never change.
pub fn chart_id(title: &str, difficulty: &str) -> String {
    let normalized = title.nfkc().collect::<String>().replace(TILDES, "~");
    let normalized = SPACES.replace_all(&normalized, " ");
    let key = match trim(&normalized) {
        key if key == ALIAS.0 => ALIAS.1,
        key => key,
    };
    let hash = Sha256::digest(format!("{key}\0{difficulty}"));
    format!("{ID_PREFIX}{}", hex::encode(&hash[..ID_HASH_BYTES]))
}

/// Whether something looks like the id of a chart. There may still be none with it.
pub fn is_chart_id(id: &str) -> bool {
    let is_digit = |digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f');
    id.strip_prefix(ID_PREFIX)
        .is_some_and(|hash| hash.len() == 2 * ID_HASH_BYTES && hash.bytes().all(is_digit))
}

/// What titles have in common that the game and the table write differently. Decorations, spaces and the marks of Latin letters do not
/// count, but the voiced marks of kana do.
pub fn match_key(title: &str, difficulty: &str) -> String {
    let key = match comparable(title) {
        key if key == MATCH_ALIAS.0 => MATCH_ALIAS.1.to_owned(),
        key => key,
    };
    format!("{key}\0{difficulty}")
}

fn comparable(title: &str) -> String {
    let decomposed: String = title.nfkd().collect();
    let composed: String = LATIN_MARKS.replace_all(&decomposed, "$1").nfc().collect();
    let plain = composed.replace(TILDES, "~");
    DECORATIONS.replace_all(&plain, "").replace(is_whitespace, "").to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    /// How many charts the sheets have, and how many titles show what those do not.
    const TITLES: usize = 666 + 18;

    #[test]
    fn names_every_chart_like_the_original() {
        let cases = golden::cases(include_str!("../../tools/compare/golden/iidx/catalog-title.json"));
        assert_eq!(cases.len(), TITLES);
        for (input, output) in cases {
            let (title, difficulty) = (input["title"].as_str().unwrap(), input["difficulty"].as_str().unwrap());
            assert_eq!(output["id"], chart_id(title, difficulty), "{input}");
            assert_eq!(output["matchKey"], match_key(title, difficulty), "{input}");
        }
    }

    #[test]
    fn follows_each_rule_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/chart-id.json")) {
            let (title, difficulty) = (input["title"].as_str().unwrap(), input["difficulty"].as_str().unwrap());
            assert_eq!(output, chart_id(title, difficulty), "{input}");
        }
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/chart-match-key.json")) {
            assert_eq!(output, match_key(input.as_str().unwrap(), "A"), "{input}");
        }
    }
}
