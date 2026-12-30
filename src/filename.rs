use std::borrow::Cow;

use axum::http::HeaderValue;
use percent_encoding::{AsciiSet, percent_decode_str, utf8_percent_encode};

use crate::uri::COMPONENT;

const MAX_CHARS: usize = 255;
const FALLBACK: &str = "file";
/// Unicode lists Hangul syllables by their leading consonant, vowel and final consonant, which may be missing.
const FIRST_SYLLABLE: u32 = 0xAC00;
const FIRST_LEAD: u32 = 0x1100;
const FIRST_VOWEL: u32 = 0x1161;
const NO_TAIL: u32 = 0x11A7;
const LEADS: u32 = 19;
const VOWELS: u32 = 21;
const TAILS: u32 = 28;

/// Makes a file name sent by a client safe to store and to repeat in headers. Directories are dropped.
/// Files always get a name, even when nothing is left of the one that was sent.
pub fn sanitize(name: &str) -> String {
    clean(name).unwrap_or_else(|| FALLBACK.to_owned())
}

/// Like [`sanitize`], but refuses names of which nothing is left.
pub fn clean(name: &str) -> Option<String> {
    let decoded = percent_decode_str(name).decode_utf8().unwrap_or(Cow::Borrowed(name));
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe: String = base
        .replace("..", "")
        .chars()
        .filter(|char| !char.is_ascii_control() && *char != '"')
        .collect();
    let safe = safe.trim();
    (!safe.is_empty()).then(|| compose(safe).chars().take(MAX_CHARS).collect())
}

/// Puts the letters of Hangul syllables together. Macs name files with the letters apart, but nobody types them like that.
pub fn compose(text: &str) -> String {
    let mut composed = String::with_capacity(text.len());
    for char in text.chars() {
        match composed.chars().next_back().and_then(|last| join(last, char)) {
            Some(syllable) => {
                composed.pop();
                composed.push(syllable);
            }
            None => composed.push(char),
        }
    }
    composed
}

/// Takes Hangul syllables apart into their letters, like the names of files on a Mac.
pub fn decompose(text: &str) -> String {
    text.chars()
        .flat_map(|char| {
            let syllable = u32::from(char).wrapping_sub(FIRST_SYLLABLE);
            if syllable >= LEADS * VOWELS * TAILS {
                return [Some(char), None, None];
            }
            let lead = char::from_u32(FIRST_LEAD + syllable / (VOWELS * TAILS));
            let vowel = char::from_u32(FIRST_VOWEL + syllable / TAILS % VOWELS);
            let tail = Some(syllable % TAILS).filter(|tail| *tail > 0);
            [lead, vowel, tail.and_then(|tail| char::from_u32(NO_TAIL + tail))]
        })
        .flatten()
        .collect()
}

/// Adds a letter to the one or the syllable before it, if both belong together.
fn join(last: char, next: char) -> Option<char> {
    let (last, next) = (u32::from(last), u32::from(next));
    let lead = last.wrapping_sub(FIRST_LEAD);
    let vowel = next.wrapping_sub(FIRST_VOWEL);
    if lead < LEADS && vowel < VOWELS {
        return char::from_u32(FIRST_SYLLABLE + (lead * VOWELS + vowel) * TAILS);
    }
    let syllable = last.wrapping_sub(FIRST_SYLLABLE);
    let tail = next.wrapping_sub(NO_TAIL);
    let is_open = syllable < LEADS * VOWELS * TAILS && syllable.is_multiple_of(TAILS);
    if is_open && (1..TAILS).contains(&tail) {
        return char::from_u32(last + tail);
    }
    None
}

/// Creates a `Content-Disposition` value that makes browsers save a file under its name.
pub fn attachment(name: &str) -> HeaderValue {
    let name = utf8_percent_encode(name, COMPONENT);
    HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")).expect("escaped names are valid")
}

/// Like [`attachment`], but also names the file for browsers that read nothing but ASCII.
pub fn international_attachment(name: &str) -> HeaderValue {
    international("attachment", name)
}

/// Lets browsers show a file, and tells them its name for when somebody saves it.
pub fn international_inline(name: &str) -> HeaderValue {
    international("inline", name)
}

fn international(disposition: &str, name: &str) -> HeaderValue {
    const EXTENDED: &AsciiSet = &COMPONENT.add(b'\'').add(b'(').add(b')').add(b'*');
    let ascii: String = name
        .chars()
        .map(|char| {
            if matches!(char, ' '..='~') && !matches!(char, '"' | '\\') {
                char
            } else {
                '_'
            }
        })
        .collect();
    let extended = utf8_percent_encode(name, EXTENDED);
    HeaderValue::from_str(&format!("{disposition}; filename=\"{ascii}\"; filename*=UTF-8''{extended}")).expect("escaped names are valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_safe_part() {
        for (name, expected) in [
            ("사진.png", "사진.png"),
            ("..%2F..%2Fetc%2Fpasswd", "passwd"),
            (r"C:\temp\a.txt", "a.txt"),
            ("a\"b\r\nc.txt", "abc.txt"),
            ("100%.txt", "100%.txt"),
            ("  ..  ", "file"),
            ("", "file"),
        ] {
            assert_eq!(sanitize(name), expected, "{name}");
        }
        assert_eq!(sanitize(&"가".repeat(300)).chars().count(), 255);
    }

    #[test]
    fn refuses_names_of_which_nothing_is_left() {
        for name in ["", "   ", "\u{3000}", "..", " .. ", "a/", "%2F", "\"\"", "...."] {
            assert_eq!(clean(name), None, "{name}");
        }
        assert_eq!(clean(" 사진.png ").as_deref(), Some("사진.png"));
        assert_eq!(clean(".env").as_deref(), Some(".env"));
    }

    #[test]
    fn takes_hangul_apart_and_puts_it_together() {
        for (composed, decomposed) in [
            ("휴가", "\u{1112}\u{1172}\u{1100}\u{1161}"),
            ("각 힣.txt", "\u{1100}\u{1161}\u{11A8} \u{1112}\u{1175}\u{11C2}.txt"),
            ("ㄱ a.b", "ㄱ a.b"),
            ("", ""),
        ] {
            assert_eq!(compose(decomposed), composed, "{composed}");
            assert_eq!(decompose(composed), decomposed, "{composed}");
            assert_eq!(compose(composed), composed);
            assert_eq!(decompose(decomposed), decomposed);
        }
        // Letters that do not make up a syllable stay as they are.
        for letters in [
            "\u{1161}\u{1100}",
            "\u{1100}\u{1100}",
            "\u{1100}\u{11A8}",
            "각\u{11A8}",
            "가\u{11A7}",
            "가\u{1161}",
        ] {
            assert_eq!(compose(letters), letters, "{letters}");
        }
        assert_eq!(sanitize(&decompose("여름휴가 사진.jpg")), "여름휴가 사진.jpg");
        assert_eq!(sanitize(&decompose(&"각".repeat(255))).chars().count(), 255);
    }

    #[test]
    fn escapes_names_in_headers() {
        assert_eq!(attachment("a 가\".txt"), "attachment; filename=\"a%20%EA%B0%80%22.txt\"");
        assert_eq!(
            international_attachment("a(1) 가\".txt"),
            "attachment; filename=\"a(1) __.txt\"; filename*=UTF-8''a%281%29%20%EA%B0%80%22.txt"
        );
    }
}
