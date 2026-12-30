//! Small changes to texts that several parts of the hub make.

/// The first characters of a text, as many as there is room for.
pub fn truncated(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// Puts a text into a single line, with one space between its words.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Writes a text so that HTML, XML and SVG show it as it is.
pub fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_between_characters() {
        assert_eq!(truncated("가나다", 2), "가나");
        assert_eq!(truncated("가", 2), "가");
    }

    #[test]
    fn leaves_single_spaces_between_words() {
        assert_eq!(one_line(" 오사카\n\t 여행 "), "오사카 여행");
        assert_eq!(one_line(" \n"), "");
    }

    #[test]
    fn leaves_nothing_that_markup_would_read() {
        assert_eq!(escape_markup(r#"<a href="b">'&'"#), "&lt;a href=&quot;b&quot;&gt;&#39;&amp;&#39;");
    }
}
