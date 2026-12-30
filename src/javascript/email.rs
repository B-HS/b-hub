use std::sync::LazyLock;

use regex::Regex;

static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9_'+\-.]*[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\-]*\.)+[A-Za-z]{2,}$").expect("the pattern is valid")
});

/// Whether a text is what the original servers take for an email address.
pub fn is_email(text: &str) -> bool {
    !text.starts_with('.') && !text.contains("..") && EMAIL.is_match(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_rules_of_the_original_servers() {
        for email in ["a@b.co", "a.b+c@mail.example.com", "o'neil@example.com", "_@a-b.kr"] {
            assert!(is_email(email), "{email}");
        }
        for email in [
            "",
            "a",
            "a@b",
            "a@b.c",
            ".a@b.co",
            "a.@b.co",
            "a..b@b.co",
            "a'@b.co",
            "a@-b.co",
            "a@b..co",
            "a b@b.co",
            "가@b.co",
            "a@b.co\n",
        ] {
            assert!(!is_email(email), "{email}");
        }
    }
}
