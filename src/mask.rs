//! Names and addresses as somebody else may see them.

/// The characters of an address that may be seen. An address without more than these is hidden.
const SHOWN_MAIL_CHARS: usize = 2;

/// Users choose their names, which must not be able to control the terminal or to change how the rest of the line looks.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter(|&character| !character.is_control() && !is_invisible(character))
        .collect()
}

/// Whether a character has no width, breaks the line, or changes the direction of what follows.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
    )
}

/// Hides most of an address, but not where it is.
pub fn masked(mail: &str) -> String {
    let Some((user, domain)) = mail.rsplit_once('@') else {
        return "***".to_owned();
    };
    let shown = match user.char_indices().nth(SHOWN_MAIL_CHARS) {
        Some((end, _)) => &user[..end],
        None => "",
    };
    format!("{shown}***@{domain}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_names_without_what_changes_the_line() {
        for removed in [
            '\u{1b}', '\u{85}', '\u{61c}', '\u{200b}', '\u{200f}', '\u{2028}', '\u{202e}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{feff}',
        ] {
            assert_eq!(printable(&format!("홍{removed}길동{removed}")), "홍길동", "{removed:?}");
        }
        for kept in ["홍 길동", "é\u{301}", "\u{2010}\u{2027}\u{202f}", "שם"] {
            assert_eq!(printable(kept), kept);
        }
    }

    #[test]
    fn hides_addresses() {
        for (mail, expected) in [
            ("gildong@example.test", "gi***@example.test"),
            ("abc@example.test", "ab***@example.test"),
            ("ab@example.test", "***@example.test"),
            ("a@example.test", "***@example.test"),
            ("@example.test", "***@example.test"),
            ("홍길동@example.test", "홍길***@example.test"),
            ("홍길@example.test", "***@example.test"),
            ("\"a@b\"@example.test", "\"a***@example.test"),
            ("gildong", "***"),
            ("", "***"),
        ] {
            assert_eq!(masked(mail), expected, "{mail}");
        }
    }
}
