//! Rules that several parts of the server have for what the game and the pages send.

use crate::extract::Reason;

pub const MD5_LENGTH: usize = 32;
pub const SHA256_LENGTH: usize = 64;
const MAX_TABLE_ID_LENGTH: usize = 64;

/// The version of the requests of clients that do not name one.
pub const fn first_version() -> i64 {
    1
}

/// Whether a text only has digits of a hash. Capital letters are none.
pub fn is_hexadecimal(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether a text can be an id that the server made of a prefix and so many random digits.
pub fn is_random_id(id: &str, prefix: &str, length: usize) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|digits| digits.len() == length && is_hexadecimal(digits))
}

/// Whether a table can have this id.
pub fn is_table_id(id: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    id.len() <= MAX_TABLE_ID_LENGTH && id.bytes().next().is_some_and(is_plain) && id.bytes().all(|byte| byte == b'-' || is_plain(byte))
}

/// Refuses a text with fewer or more characters. Like the original server, this counts an emoji once.
pub fn check_length(text: &str, min: usize, max: usize) -> garde::Result {
    let length = text.chars().count();
    if length < min {
        Err(Reason::TooShort.with_limit(min))
    } else if length > max {
        Err(Reason::TooLong.with_limit(max))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_ids_that_the_server_makes() {
        for (id, is_known) in [
            ("a_00ff", true),
            ("a_00fF", false),
            ("a_00f", false),
            ("a_00ff0", false),
            ("b_00ff", false),
            ("", false),
        ] {
            assert_eq!(is_random_id(id, "a_", 4), is_known, "{id}");
        }
    }

    #[test]
    fn knows_the_ids_of_tables() {
        let longest = "a".repeat(MAX_TABLE_ID_LENGTH);
        for id in ["insane1", "1-a", longest.as_str()] {
            assert!(is_table_id(id), "{id}");
        }
        for id in ["", "-a", "A", "a_b", "가", &format!("{longest}a")] {
            assert!(!is_table_id(id), "{id}");
        }
    }

    #[test]
    fn counts_characters() {
        assert!(check_length("가나", 1, 2).is_ok());
        assert_eq!(check_length("", 1, 2).unwrap_err().message(), "too_short 1");
        assert_eq!(check_length("가나다", 1, 2).unwrap_err().message(), "too_long 2");
    }
}
