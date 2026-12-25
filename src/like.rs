/// A `LIKE` pattern that finds a text anywhere in a column. Wildcards in the text stand for themselves.
pub fn containing(text: &str) -> String {
    let escaped = text.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_");
    format!("%{escaped}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_wildcards() {
        assert_eq!(containing(r"100%_\"), r"%100\%\_\\%");
    }
}
