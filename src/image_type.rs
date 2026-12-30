use crate::image_header::ImageFormat;

/// The kinds of pictures that programs for mail, language models and blogs can show.
const SUPPORTED: [ImageFormat; 4] = [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Gif, ImageFormat::Webp];

pub fn is_supported(mime_type: &str) -> bool {
    SUPPORTED.iter().any(|format| format.mime_type() == mime_type)
}

/// Whether content is what its type claims. Types other than those of supported pictures are believed.
pub fn matches(content: &[u8], mime_type: &str) -> bool {
    !is_supported(mime_type) || ImageFormat::detect(content).is_some_and(|format| format.mime_type() == mime_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_content_with_its_type() {
        assert!(matches(b"\xff\xd8\xff\xe0", "image/jpeg"));
        assert!(!matches(b"GIF89a", "image/png"));
        assert!(matches(b"RIFF\x24\0\0\0WEBPVP8 ", "image/webp"));
        assert!(!matches(b"RIFF\x24\0\0\0WAVEfmt ", "image/webp"));
        assert!(matches(b"anything", "application/pdf"));
        assert!(!is_supported("image/svg+xml"));
    }
}
