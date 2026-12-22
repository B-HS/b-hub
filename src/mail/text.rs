use std::{collections::HashSet, sync::LazyLock};

use percent_encoding::percent_decode_str;
use regex::{Regex, Replacer};

const SNIPPET_CHARS: usize = 200;

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

/// Turns markup into text that can be read without a browser.
pub fn from_html(html: &str) -> String {
    static REPLACEMENTS: LazyLock<[(Regex, &str); 12]> = LazyLock::new(|| {
        [
            (pattern(r"(?s)<!--.*?-->"), ""),
            (pattern(r"(?is)<script.*?</script>|<style.*?</style>"), ""),
            (pattern(r"(?i)<br\s*/?>"), "\n"),
            (pattern(r"(?i)<li[^>]*>"), "\n- "),
            (pattern(r"(?i)</(?:p|div|li|tr|h[1-6]|table|blockquote|ul|ol)>"), "\n"),
            (pattern(r"<[^>]+>"), ""),
            (pattern(r"(?i)&nbsp;"), " "),
            (pattern(r"(?i)&lt;"), "<"),
            (pattern(r"(?i)&gt;"), ">"),
            (pattern(r"(?i)&quot;"), "\""),
            (pattern(r"&#39;"), "'"),
            (pattern(r"(?i)&amp;"), "&"),
        ]
    });
    static SPACES: LazyLock<Regex> = LazyLock::new(|| pattern(r"[ \t]+"));
    static LINE_BREAKS: LazyLock<Regex> = LazyLock::new(|| pattern(r" ?\n ?"));
    static EMPTY_LINES: LazyLock<Regex> = LazyLock::new(|| pattern(r"\n{3,}"));

    let text = REPLACEMENTS
        .iter()
        .map(|(pattern, replacement)| (pattern, *replacement))
        .chain([(&*SPACES, " "), (&*LINE_BREAKS, "\n"), (&*EMPTY_LINES, "\n\n")])
        .fold(html.to_owned(), |text, (pattern, replacement)| {
            pattern.replace_all(&text, replacement).into_owned()
        });
    text.trim().to_owned()
}

/// The beginning of a message, which lists show below the subject.
pub fn snippet(text: Option<&str>, html: Option<&str>) -> Option<String> {
    let source = match text.filter(|text| !text.trim().is_empty()) {
        Some(text) => text.to_owned(),
        None => from_html(html?),
    };
    let trimmed = source.trim();
    (!trimmed.is_empty()).then(|| truncated(trimmed, SNIPPET_CHARS))
}

pub fn truncated(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Finds the embedded files that markup shows by their `cid:` address.
pub fn referenced_content_ids(html: &str) -> HashSet<String> {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?i)cid:([^\s"'<>)]+)"#));
    REFERENCE
        .captures_iter(html)
        .flat_map(|reference| {
            let id = &reference[1];
            let decoded = percent_decode_str(id).decode_utf8().map(String::from).ok();
            [Some(id.to_owned()), decoded]
        })
        .flatten()
        .collect()
}

/// Replaces the `cid:` addresses in markup with the result of the given function.
pub fn replace_content_ids(html: &str, replacer: impl Replacer) -> String {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\bcid:([^'"\s]{1,256})"#));
    REFERENCE.replace_all(html, replacer).into_owned()
}

/// Hides addresses of internal machines in the message of a mail server.
pub fn without_hosts(message: &str) -> String {
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b\d{1,3}(?:\.\d{1,3}){3}\b|\b[a-zA-Z0-9-]+\.(?:internal|local|localdomain|corp|lan)\b"));
    HOST.replace_all(message, "[redacted]").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_markup_as_text() {
        let html = "<style>p{}</style><p>안녕&nbsp; <b>하세요</b></p><!-- 숨김 --><ul><li>하나</li><li>둘 &lt;3</li></ul><br><br/><br />끝 &amp;lt;";
        assert_eq!(from_html(html), "안녕 하세요\n\n- 하나\n\n- 둘 <3\n\n끝 &lt;");
    }

    #[test]
    fn prefers_text_for_snippets() {
        assert_eq!(snippet(Some(" 본문 "), Some("<p>마크업</p>")).as_deref(), Some("본문"));
        assert_eq!(snippet(Some("  "), Some("<p>마크업</p>")).as_deref(), Some("마크업"));
        assert_eq!(snippet(None, Some("<p> </p>")), None);
        assert_eq!(snippet(Some(&"가".repeat(300)), None).unwrap().chars().count(), SNIPPET_CHARS);
    }

    #[test]
    fn finds_embedded_files() {
        let ids = referenced_content_ids(r#"<img src="cid:a%40b"><img src='CID:logo'>"#);
        assert_eq!(ids, ["a%40b", "a@b", "logo"].map(str::to_owned).into());
    }

    #[test]
    fn hides_internal_hosts() {
        assert_eq!(
            without_hosts("connect 10.0.0.1:993 on db.internal"),
            "connect [redacted]:993 on [redacted]"
        );
        assert_eq!(without_hosts("imap.naver.com refused"), "imap.naver.com refused");
    }
}
