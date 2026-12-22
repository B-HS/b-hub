use std::sync::LazyLock;

use regex::{Captures, Regex};

const EXCERPT_CHARS: usize = 200;
const CHARS_PER_MINUTE: usize = 500;

static CODE_FENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)```.*?```"));
static URL: LazyLock<Regex> = LazyLock::new(|| pattern(r"https?://\S+"));
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+"));
static IMAGE_SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r#"(?i)!\[[^\]]*\]\(\s*<?([^\s<>)]+)>?(?:\s+(?:"[^"]*"|'[^']*'|\([^)]*\)))?\s*\)"#,
        r#"|<img\b[^>]*?\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#,
    ))
});

/// What markup is replaced with, in the order in which it is taken out of a text.
static MARKUP: LazyLock<[(Regex, &str); 14]> = LazyLock::new(|| {
    [
        (pattern(r"[\x{200B}\x{2060}\x{FEFF}]"), ""),
        (CODE_FENCE.clone(), " "),
        (pattern(r"(?mR)^[ \t|:-]*---[ \t|:-]*$"), " "),
        (pattern(r"(?mR)^[ \t]*(?:_[ \t]*){3,}$"), " "),
        (pattern(r"!\[[^\]]*\]\([^)]*\)"), " "),
        (pattern(r"\[([^\]]*)\]\([^)]*\)"), "$1"),
        (URL.clone(), " "),
        (pattern(r"<[^>]+>"), " "),
        (pattern(r"(?mR)^\s{0,3}(?:#{1,6}|>|[-*+]|\d+\.)\s+"), ""),
        (pattern(r"\[[ xX]\]\s+"), ""),
        (pattern(r"`([^`]*)`"), "$1"),
        (pattern(r"[*~]+"), ""),
        (pattern(r"\|"), " "),
        (WHITESPACE.clone(), " "),
    ]
});

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the patterns in this module are valid")
}

/// The beginning of a Markdown text without its markup.
pub fn excerpt(markdown: &str) -> String {
    let plain = MARKUP.iter().fold(markdown.to_owned(), |text, (markup, replacement)| {
        markup.replace_all(&text, *replacement).into_owned()
    });
    let plain = plain.trim();
    match plain.char_indices().nth(EXCERPT_CHARS) {
        Some((end, _)) => format!("{}…", plain[..end].trim_end()),
        None => plain.to_owned(),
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
