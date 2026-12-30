//! Recognizes files that run as a program when somebody opens them. No part of the hub takes one.

/// How names of programs end, without the dot.
pub const EXTENSIONS: [&str; 17] = [
    "exe", "bat", "cmd", "scr", "msi", "pif", "vbs", "js", "ps1", "sh", "com", "jar", "dll", "wsf", "hta", "cpl", "reg",
];
const MIME_TYPES: [&str; 11] = [
    "application/x-msdownload",
    "application/x-executable",
    "application/x-msdos-program",
    "application/x-sh",
    "application/x-bat",
    "application/x-csh",
    "text/html",
    "application/javascript",
    "application/x-msi",
    "application/hta",
    "application/x-ms-shortcut",
];

pub fn has_name(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    extension.is_some_and(|extension| EXTENSIONS.contains(&extension.as_str()))
}

/// Looks at a type without its parameters.
pub fn has_type(mime_type: &str) -> bool {
    MIME_TYPES.iter().any(|known| known.eq_ignore_ascii_case(mime_type))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_programs_in_any_case() {
        for name in ["a.exe", "설치.MSI", "a.pdf.js", ".Jar"] {
            assert!(has_name(name), "{name}");
        }
        for name in ["a.pdf", "exe", "a.exe.txt", ""] {
            assert!(!has_name(name), "{name}");
        }
        assert!(has_type("Text/HTML"));
        assert!(!has_type("text/plain"));
    }
}
