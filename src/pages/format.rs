use maud::{Html, html};

use crate::time::Timestamp;

const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
const MISSING: &str = "-";

/// Writes an instant as `2026-01-02 03:04:05` in UTC.
pub fn time(time: impl Into<Option<Timestamp>>) -> String {
    time.into()
        .map_or_else(|| MISSING.to_owned(), |time| time.utc().format("%Y-%m-%d %H:%M:%S").to_string())
}

pub fn day(time: impl Into<Option<Timestamp>>) -> String {
    time.into()
        .map_or_else(|| MISSING.to_owned(), |time| time.utc().format("%Y-%m-%d").to_string())
}

pub fn bytes(bytes: i64) -> String {
    if bytes == 0 {
        return "0 B".to_owned();
    }
    #[expect(clippy::cast_precision_loss, reason = "only the first digits are shown")]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(value < 10.0);
    format!("{value:.digits$} {}", UNITS[unit])
}

/// Shows enough of a secret to recognize it.
pub fn masked(token: &str) -> String {
    let chars: Vec<_> = token.chars().collect();
    if chars.is_empty() {
        return MISSING.to_owned();
    }
    let part = |range: &[char]| range.iter().collect::<String>();
    if chars.len() <= 8 {
        return format!("{}***", part(&chars[..chars.len().min(2)]));
    }
    format!("{}…{}", part(&chars[..4]), part(&chars[chars.len() - 4..]))
}

pub fn shortened(text: Option<&str>, max_chars: usize) -> String {
    let Some(text) = text.filter(|text| !text.is_empty()) else {
        return MISSING.to_owned();
    };
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Shows a value, or a dash when there is none.
pub fn or_dash(value: Option<impl maud::ToHtml>) -> Html {
    match value {
        Some(value) => html! { (value) },
        None => Html::from_already_escaped_const(MISSING),
    }
}

pub fn mono(text: impl maud::ToHtml) -> Html {
    html! { span.mono { (text) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_sizes() {
        for (size, expected) in [
            (0, "0 B"),
            (5, "5.0 B"),
            (512, "512 B"),
            (1536, "1.5 KB"),
            (10_240, "10 KB"),
            (5_368_709_120, "5.0 GB"),
        ] {
            assert_eq!(bytes(size), expected);
        }
    }

    #[test]
    fn writes_times() {
        let instant: Timestamp = "2026-01-02T03:04:05.678Z".parse().unwrap();
        assert_eq!(time(instant), "2026-01-02 03:04:05");
        assert_eq!(day(instant), "2026-01-02");
        assert_eq!(time(None), "-");
    }

    #[test]
    fn shortens_texts() {
        assert_eq!(masked("abc"), "ab***");
        assert_eq!(masked("abcdefghij"), "abcd…ghij");
        assert_eq!(masked(""), "-");
        assert_eq!(shortened(Some("가나다"), 2), "가나…");
        assert_eq!(shortened(Some("가나"), 2), "가나");
        assert_eq!(shortened(None, 2), "-");
    }
}
