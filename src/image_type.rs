/// How files of the supported image types begin.
const SIGNATURES: [(&str, &[u8]); 4] = [
    ("image/jpeg", &[0xff, 0xd8, 0xff]),
    ("image/png", &[0x89, b'P', b'N', b'G']),
    ("image/gif", b"GIF8"),
    ("image/webp", b"RIFF"),
];

fn signature(mime_type: &str) -> Option<&'static [u8]> {
    SIGNATURES
        .iter()
        .find(|(known, _)| *known == mime_type)
        .map(|(_, signature)| *signature)
}

pub fn is_supported(mime_type: &str) -> bool {
    signature(mime_type).is_some()
}

/// Whether content is what its type claims. Types without a known signature are believed.
pub fn matches(content: &[u8], mime_type: &str) -> bool {
    signature(mime_type).is_none_or(|signature| content.starts_with(signature))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_content_with_its_type() {
        assert!(matches(b"\xff\xd8\xff\xe0", "image/jpeg"));
        assert!(!matches(b"GIF89a", "image/png"));
        assert!(matches(b"anything", "application/pdf"));
        assert!(!is_supported("image/svg+xml"));
    }
}
