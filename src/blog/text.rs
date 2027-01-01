use std::{ops::RangeInclusive, sync::LazyLock};

use regex::{Captures, Regex, RegexBuilder};

const EXCERPT_CHARS: usize = 200;
/// How much of an excerpt may stand before the word that it was made for.
const CONTEXT_CHARS: usize = 60;
const CHARS_PER_MINUTE: usize = 500;
/// Joins several emoji to one, such as the members of a family.
const JOINER: char = '\u{200D}';
/// Two of these make a flag.
const FLAG_LETTERS: RangeInclusive<char> = '\u{1F1E6}'..='\u{1F1FF}';

static CODE_FENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)```.*?```"));
static URL: LazyLock<Regex> = LazyLock::new(|| pattern(r"https?://\S+"));
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
/// What belongs to the character before it, such as an accent, the skin color of an emoji or the vowel of a decomposed syllable.
static CHARACTER_REST: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\p{gcb=Extend}\p{gcb=SpacingMark}\p{gcb=V}\p{gcb=T}\p{gcb=ZWJ}]"));
static IMAGE_SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r#"(?i)!\[[^\]]*\]\(\s*<?([^\s<>)]+)>?(?:\s+(?:"[^"]*"|'[^']*'|\([^)]*\)))?\s*\)"#,
        r#"|<img\b[^>]*?\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#,
    ))
});

/// What markup is replaced with, in the order in which it is taken out of a text.
static MARKUP: LazyLock<[(Regex, &str); 15]> = LazyLock::new(|| {
    [
        (pattern(r"[\x{200B}\x{2060}\x{FEFF}]"), ""),
        (CODE_FENCE.clone(), " "),
        (pattern(r"(?mR)^[ \t|:-]*---[ \t|:-]*$"), " "),
        (pattern(r"(?mR)^[ \t]*(?:_[ \t]*){3,}$"), " "),
        (pattern(r"!\[[^\]]*\]\([^)]*\)"), " "),
        (pattern(r"\[((?:\\.|[^\]\\])*)\]\([^)]*\)"), "$1"),
        (URL.clone(), " "),
        (pattern(r"<[^>]+>"), " "),
        (pattern(r"(?mR)^\s{0,3}(?:#{1,6}|>|[-*+]|\d+\.)\s+"), ""),
        (pattern(r"\[[ xX]\]\s+"), ""),
        (pattern(r"`([^`]*)`"), "$1"),
        (pattern(r"[*~]+"), ""),
        (pattern(r"\|"), " "),
        // What has a backslash before it stands for itself.
        (pattern(r"\\([!-/:-@\[-`{-~])"), "$1"),
        (WHITESPACE.clone(), " "),
    ]
});

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the patterns in this module are valid")
}

/// A Markdown text without its markup, on a single line.
fn plain(markdown: &str) -> String {
    let plain = MARKUP.iter().fold(markdown.to_owned(), |text, (markup, replacement)| {
        markup.replace_all(&text, *replacement).into_owned()
    });
    plain.trim().to_owned()
}

fn shortened(plain: &str) -> String {
    match plain.char_indices().nth(EXCERPT_CHARS) {
        Some((end, _)) => format!("{}…", plain[..end].trim_end()),
        None => plain.to_owned(),
    }
}

/// The beginning of a Markdown text without its markup.
pub fn excerpt(markdown: &str) -> String {
    shortened(&plain(markdown))
}

/// Finds a word as it is written, except for its case.
pub fn finder(word: &str) -> Regex {
    let pattern = RegexBuilder::new(&regex::escape(word)).case_insensitive(true).build();
    pattern.expect("an escaped text is a valid pattern")
}

/// The part of a Markdown text around a word, without the markup. Code is only searched when the word is nowhere else.
pub fn excerpt_around(markdown: &str, word: &Regex) -> Option<String> {
    let find = |text: &str| word.find(text).map(|found| around(text, found.start()));
    find(&plain(markdown)).or_else(|| {
        CODE_FENCE.find_iter(markdown).find_map(|block| {
            let block = block.as_str().trim_matches('`');
            let code = block.split_once('\n').map_or(block, |(_language, code)| code);
            find(WHITESPACE.replace_all(code, " ").trim())
        })
    })
}

/// Whether a text can be cut at a position without taking a character apart that consists of several code points.
fn is_between_characters(text: &str, position: usize) -> bool {
    let Some((before, after)) = text.split_at_checked(position) else {
        return false;
    };
    let is_flag_letter = |char: &char| FLAG_LETTERS.contains(char);
    let is_in_flag = after.starts_with(|char| is_flag_letter(&char)) && before.chars().rev().take_while(is_flag_letter).count() % 2 == 1;
    !(is_in_flag || before.ends_with(JOINER) || CHARACTER_REST.is_match(after))
}

/// An excerpt that shows what stands at a position of a plain text, with some of the words before it.
fn around(text: &str, position: usize) -> String {
    let go_back = |end: usize, chars: usize| text[..end].char_indices().rev().nth(chars - 1).map_or(0, |(start, _)| start);
    let can_cut = |position: &usize| is_between_characters(text, *position);
    let (beginning, start) = match go_back(position, CONTEXT_CHARS).min(go_back(text.len(), EXCERPT_CHARS)) {
        0 => ("", 0),
        start => {
            let start = text[start..position].find(' ').map_or(start, |space| start + space + 1);
            ("…", (start..position).find(can_cut).unwrap_or(position))
        }
    };
    match text[start..].char_indices().nth(EXCERPT_CHARS) {
        Some((length, _)) => {
            let end = start + length;
            let end = (start + 1..=end).rev().find(can_cut).unwrap_or(end);
            format!("{beginning}{}…", text[start..end].trim_end())
        }
        None => format!("{beginning}{}", &text[start..]),
    }
}

/// How long reading a Markdown text takes. Code and addresses do not count.
pub fn reading_minutes(markdown: &str) -> usize {
    let prose = CODE_FENCE.replace_all(markdown, "");
    let prose = URL.replace_all(&prose, "");
    let chars = prose.chars().filter(|char| !char.is_whitespace()).count();
    chars.div_ceil(CHARS_PER_MINUTE).max(1)
}

/// The distinct addresses of all images in a Markdown text, in the order in which they appear.
pub fn image_urls(markdown: &str) -> Vec<String> {
    let markdown = CODE_FENCE.replace_all(markdown, " ");
    let source = |image: Captures| image.iter().skip(1).flatten().next().map(|url| url.as_str().trim().to_owned());
    let mut urls = Vec::new();
    for url in IMAGE_SOURCE.captures_iter(&markdown).filter_map(source) {
        if !url.is_empty() && !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_markup_from_excerpts() {
        for (markdown, expected) in [
            (
                "# 제목\n\n본문 **강조** 와 [링크](https://a.test) 입니다.",
                "제목 본문 강조 와 링크 입니다.",
            ),
            ("앞\n```rust\nfn main() {}\n```\n뒤 `코드`", "앞 뒤 코드"),
            (
                "> [\\[번역\\] 기사](https://example.com/a \"bookmark\")\n>\n> 첫 문장 \\#여행 3\\<5\n\n뒤",
                "[번역] 기사 첫 문장 #여행 3<5 뒤",
            ),
            ("| 이름 | 값 |\n| --- | :-: |\n| 가 | 1 |", "이름 값 가 1"),
            ("- [ ] 할 일\n- [x] 한 일\n1. 하나\n> 인용", "할 일 한 일 하나 인용"),
            ("___\n<b>굵게</b> ~~취소~~ ![그림](a.png) https://a.test/b 끝", "굵게 취소 끝"),
            ("", ""),
        ] {
            assert_eq!(excerpt(markdown), expected, "{markdown}");
        }
    }

    #[test]
    fn cuts_long_excerpts() {
        assert_eq!(excerpt(&"가".repeat(200)), "가".repeat(200));
        assert_eq!(excerpt(&"가".repeat(201)), format!("{}…", "가".repeat(200)));
        assert_eq!(excerpt(&format!("{} 나다", "가".repeat(199))), format!("{}…", "가".repeat(199)));
    }

    #[test]
    fn shows_what_stands_around_a_word() {
        let long = "가나 ".repeat(100);
        let find = |markdown: &str, word: &str| excerpt_around(markdown, &finder(word));
        let found = find(&format!("{long}**Rust** 는 {long}"), "rust").unwrap();
        assert_eq!(found, format!("…{}Rust 는 {}가…", "가나 ".repeat(19), "가나 ".repeat(45)));
        assert!(found.chars().count() <= EXCERPT_CHARS + 2);

        let last = find(&format!("{long}끝말"), "끝말").unwrap();
        assert_eq!(last, format!("…{}끝말", "가나 ".repeat(65)));
        assert_eq!(find("# 첫 줄\n\n짧은 글", "짧은").as_deref(), Some("첫 줄 짧은 글"));
        assert_eq!(find(&format!("앞 {long}"), "앞"), Some(excerpt(&format!("앞 {long}"))));
    }

    #[test]
    fn looks_for_words_in_code_last() {
        let find = |markdown: &str, word: &str| excerpt_around(markdown, &finder(word));
        let markdown = "앞\n```rust\nlet names: Vec<String> =\n    read();\n```\n뒤 `read`";
        assert_eq!(find(markdown, "vec<string>").as_deref(), Some("let names: Vec<String> = read();"));
        assert_eq!(find(markdown, "read").as_deref(), Some("앞 뒤 read"));
        assert_eq!(find("```한 줄 코드```", "코드").as_deref(), Some("한 줄 코드"));
    }

    #[test]
    fn knows_when_a_word_is_only_in_the_markup() {
        let markdown = "[링크](https://a.test/hidden) ![그림](b.png)\n```rust\n1\n```";
        for word in ["hidden", "b.png", "rust", "없음", "résumé"] {
            assert_eq!(excerpt_around(markdown, &finder(word)), None, "{word}");
        }
        assert_eq!(excerpt_around("값은 1.5 와 a+b", &finder("1x5")), None);
        assert!(excerpt_around("값은 1.5 와 a+b", &finder("A+B")).is_some());
    }

    #[test]
    fn never_cuts_a_character_apart() {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        let flag_of_england = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}";
        let decomposed_syllable = "\u{1112}\u{1161}\u{11AB}";
        for character in ["👍🏽", "❤️", "🇰🇷", "1️⃣", "e\u{301}", family, flag_of_england, decomposed_syllable] {
            let length = character.chars().count();
            let find = |text: &str| excerpt_around(text, &finder("끝")).unwrap();
            let is_whole = |characters: &str| characters.replace(character, "").is_empty();
            for shift in 0..length {
                let after = format!("{}{}", "다".repeat(shift), character.repeat(200));
                let found = find(&format!("{}{}끝{after}", character.repeat(100), "나".repeat(shift)));
                let (left, right) = found.trim_matches('…').split_once('끝').unwrap();
                assert!(left.starts_with(character) && is_whole(left.trim_end_matches('나')), "{found}");
                assert!(right.ends_with(character) && is_whole(right.trim_start_matches('다')), "{found}");
                assert!(found.chars().count() > EXCERPT_CHARS - length, "{found}");

                let found = find(&format!("끝{after}"));
                let right = found.strip_prefix('끝').and_then(|right| right.strip_suffix('…')).unwrap();
                assert!(right.ends_with(character) && is_whole(right.trim_start_matches('다')), "{found}");
            }
        }
    }

    #[test]
    fn shows_a_word_between_characters_without_an_end() {
        let marks = |count: usize| "\u{301}".repeat(count);
        let found = excerpt_around(&format!("e{}끝{}", marks(300), marks(300)), &finder("끝")).unwrap();
        assert_eq!(found, format!("…끝{}…", marks(EXCERPT_CHARS - 1)));
    }

    #[test]
    fn estimates_reading_time() {
        assert_eq!(reading_minutes(""), 1);
        assert_eq!(reading_minutes(&"가 ".repeat(500)), 1);
        assert_eq!(reading_minutes(&"가".repeat(501)), 2);
        assert_eq!(reading_minutes(&format!("```\n{}\n```", "가".repeat(5000))), 1);
    }

    #[test]
    fn finds_images_once() {
        let markdown = r#"![a](https://a.test/1.png "제목") <img alt="x" src='https://a.test/2.png'> ![b](<https://a.test/1.png>)
```
![c](https://a.test/3.png)
```
<img src=https://a.test/4.png>"#;
        assert_eq!(
            image_urls(markdown),
            ["https://a.test/1.png", "https://a.test/2.png", "https://a.test/4.png"]
        );
    }
}
