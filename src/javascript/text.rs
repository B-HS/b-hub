use serde::{Deserialize, Deserializer};

/// What JavaScript takes for white space, for use between the brackets of a regular expression. `\s` stands for other characters here.
pub const WHITESPACE: &str = r"\t-\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

pub fn is_whitespace(char: char) -> bool {
    match char {
        '\u{85}' => false,
        '\u{FEFF}' => true,
        _ => char.is_whitespace(),
    }
}

/// Removes white space from both ends like `trim` in JavaScript.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_whitespace)
}

/// Counts what JavaScript calls the length of a text.
pub fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Cuts a text after so many units like `slice` in JavaScript, but leaves out a character of which only half would remain.
pub fn prefix(text: &str, max_length: usize) -> &str {
    let mut length = 0;
    let end = text.char_indices().find(|(_, char)| {
        length += char.len_utf16();
        length > max_length
    });
    end.map_or(text, |(end, _)| &text[..end])
}

/// Reads a text without the white space around it, which does not count towards its length either.
pub fn deserialize_trimmed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    Ok(trim(&text).to_owned())
}

/// Puts the beginning of a text into a single line.
pub fn excerpt(text: &str, max_length: usize) -> String {
    let words: Vec<_> = text.split(is_whitespace).filter(|word| !word.is_empty()).collect();
    let line = words.join(" ");
    let end = line.char_indices().nth(max_length).map_or(line.len(), |(end, _)| end);
    trim(&line[..end]).to_owned()
}

#[cfg(test)]
mod tests {
    use regex::Regex;

    use super::*;
    use crate::golden;

    #[test]
    fn trims_and_counts_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/shared/text.json")) {
            let text = input.as_str().unwrap();
            assert_eq!(output["trimmed"], trim(text), "{input}");
            assert_eq!(output["length"], length(text), "{input}");
        }
    }

    #[test]
    fn names_the_same_characters_in_both_forms() {
        let pattern = Regex::new(&format!("^[{WHITESPACE}]$")).unwrap();
        for char in char::MIN..=char::MAX {
            assert_eq!(pattern.is_match(char.encode_utf8(&mut [0; 4])), is_whitespace(char), "{char:?}");
        }
    }

    #[test]
    fn takes_the_same_beginning_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/comment-excerpt.json")) {
            assert_eq!(output, excerpt(input.as_str().unwrap(), 80), "{input}");
        }
    }

    #[test]
    fn cuts_between_characters() {
        assert_eq!(prefix("가나다", 2), "가나");
        assert_eq!(prefix("a\u{1F600}b", 2), "a");
        assert_eq!(prefix("a\u{1F600}b", 3), "a\u{1F600}");
        assert_eq!(prefix("ab", 5), "ab");
        assert_eq!(prefix("ab", 0), "");
    }
}
