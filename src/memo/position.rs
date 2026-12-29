//! Where something stands among its neighbors, as text that is compared byte by byte. There is always room for another one between two of
//! them, so moving something changes nothing else. Clients make most of these themselves, as `fractional-indexing` does.

/// As much as the column holds.
const MAX_LENGTH: usize = 64;
const FIRST: &str = "a0";
const LOWEST_DIGIT: u8 = b'0';
const HIGHEST_DIGIT: u8 = b'z';
const MIDDLE_DIGIT: char = 'V';

/// How long the whole number at the beginning is, which its first letter tells. Those from `Z` downwards are negative.
fn integer_length(position: &str) -> Option<usize> {
    let head = *position.as_bytes().first()?;
    match head {
        b'a'..=b'z' => Some(usize::from(head - b'a') + 2),
        b'A'..=b'Z' => Some(usize::from(b'Z' - head) + 2),
        _ => None,
    }
}

/// Whether clients can find room before and after a position. A fraction must not end with a zero, because nothing fits right before it.
pub fn is_position(position: &str) -> bool {
    integer_length(position).is_some_and(|length| {
        position.len() <= MAX_LENGTH
            && position.len() >= length
            && position.bytes().all(|digit| digit.is_ascii_alphanumeric())
            && (position.len() == length || !position.ends_with('0'))
    })
}

/// The digit after another one, in the order of their bytes.
fn next_digit(digit: u8) -> Option<u8> {
    match digit {
        b'9' => Some(b'A'),
        b'Z' => Some(b'a'),
        HIGHEST_DIGIT => None,
        digit => Some(digit + 1),
    }
}

/// The next whole number, or `None` after the last one.
fn next_integer(integer: &str) -> Option<String> {
    let mut digits = integer.as_bytes().to_vec();
    for digit in digits.iter_mut().skip(1).rev() {
        if let Some(next) = next_digit(*digit) {
            *digit = next;
            return String::from_utf8(digits).ok();
        }
        *digit = LOWEST_DIGIT;
    }
    // Every digit began again, so the number gets longer, or shorter while it is negative.
    match digits[0] {
        HIGHEST_DIGIT => return None,
        b'Z' => return Some(FIRST.to_owned()),
        b'A'..=b'Y' => {
            digits.pop();
        }
        _ => digits.push(LOWEST_DIGIT),
    }
    digits[0] += 1;
    String::from_utf8(digits).ok()
}

/// A position after another one, or the first of all.
pub fn after(last: Option<&str>) -> String {
    let Some(last) = last else {
        return FIRST.to_owned();
    };
    integer_length(last)
        .and_then(|length| next_integer(last.get(..length)?))
        .unwrap_or_else(|| format!("{last}{MIDDLE_DIGIT}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_clients_can_work_with() {
        for position in ["a0", "a0V", "Zz", "b00", "z00000000000000000000000000", "a1zzV"] {
            assert!(is_position(position), "{position}");
        }
        for position in [
            "",
            "a",
            "b0",
            "a00",
            "a0V0",
            "0a",
            "a-",
            "a0 ",
            "가0",
            &format!("a0{}", "V".repeat(63)),
        ] {
            assert!(!is_position(position), "{position}");
        }
    }

    #[test]
    fn counts_as_clients_do() {
        for (last, next) in [
            (None, "a0"),
            (Some("a0"), "a1"),
            (Some("a9"), "aA"),
            (Some("aZ"), "aa"),
            (Some("az"), "b00"),
            (Some("b0z"), "b10"),
            (Some("bzz"), "c000"),
            (Some("a0V"), "a1"),
            (Some("Zz"), "a0"),
            (Some("Yzz"), "Z0"),
            (Some("Y0z"), "Y10"),
        ] {
            assert_eq!(after(last), next, "{last:?}");
        }
    }

    #[test]
    fn always_goes_up() {
        let mut last = "Xzx0".to_owned();
        for _ in 0..10_000 {
            let next = after(Some(&last));
            assert!(next > last && is_position(&next), "{last} {next}");
            last = next;
        }
        let end = format!("z{}", "z".repeat(26));
        let next = after(Some(&end));
        assert!(next > end && is_position(&next));
    }
}
