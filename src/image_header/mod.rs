//! Tells what kind of picture a file is and how many pixels it has, from the parts of the file that describe it. Nothing is decoded.

mod avif;
mod gif;
mod jpeg;
mod png;
mod reader;
mod webp;

/// Where the signature of an AVIF file and the second half of that of a WebP file are.
const AVIF_BRAND: (usize, &[u8]) = (4, b"ftypavif");
const WEBP_NAME: (usize, &[u8]) = (8, b"WEBP");

/// A kind of picture that visitors may upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Webp,
    Gif,
    Avif,
}

/// How large a picture is once it is decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
    /// More than one when the picture moves.
    pub frames: u32,
}

impl ImageFormat {
    /// Recognizes a file by how it begins. What the browser says about it is not needed.
    pub fn detect(content: &[u8]) -> Option<Self> {
        let has = |(offset, part): (usize, &[u8])| content.get(offset..).is_some_and(|rest| rest.starts_with(part));
        match content {
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Self::Png),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Self::Gif),
            [b'R', b'I', b'F', b'F', ..] if has(WEBP_NAME) => Some(Self::Webp),
            _ if has(AVIF_BRAND) => Some(Self::Avif),
            _ => None,
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
            Self::Avif => "image/avif",
        }
    }

    /// How names of stored files end.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Avif => "avif",
        }
    }

    /// Reads the size of a file of this kind. There is none when the part that describes the picture is damaged.
    pub fn measure(self, content: &[u8]) -> Option<ImageSize> {
        match self {
            Self::Jpeg => jpeg::measure(content),
            Self::Png => png::measure(content),
            Self::Webp => webp::measure(content),
            Self::Gif => gif::measure(content),
            Self::Avif => avif::measure(content),
        }
    }
}

impl ImageSize {
    /// Counts the pixels of all frames.
    pub fn pixels(self) -> u64 {
        (u64::from(self.width) * u64::from(self.height)).saturating_mul(self.frames.into())
    }
}

#[cfg(test)]
mod tests {
    use base64::{Engine, prelude::BASE64_STANDARD};
    use serde_json::{Value, json};

    use super::*;
    use crate::golden;

    fn describe(content: &[u8]) -> Value {
        let Some(format) = ImageFormat::detect(content) else {
            return json!({ "reason": "UNSUPPORTED_TYPE" });
        };
        match format.measure(content) {
            Some(size) => json!({ "mime": format.mime_type(), "pixels": size.pixels() }),
            None => json!({ "reason": "CONTENT_MISMATCH" }),
        }
    }

    #[test]
    fn agrees_with_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/trip/image-size.json")) {
            let content = BASE64_STANDARD.decode(input["content"].as_str().unwrap()).unwrap();
            assert_eq!(output, describe(&content), "{}", input["name"]);
        }
    }

    #[test]
    fn refuses_a_picture_that_is_described_twice() {
        let cases = golden::cases(include_str!("../../tools/compare/golden/trip/image-size.json"));
        let (input, _) = cases.iter().find(|(input, _)| input["name"] == "avif").unwrap();
        let content = BASE64_STANDARD.decode(input["content"].as_str().unwrap()).unwrap();
        let find = |name: &[u8]| content.windows(name.len()).position(|part| part == name).unwrap();
        let (start, end) = (find(b"meta") - 4, find(b"mdat") - 4);
        let with_two_descriptions = [&content[..end], &content[start..]].concat();
        assert_eq!(ImageFormat::Avif.measure(&with_two_descriptions), None);

        // The properties of the only item are the last bytes of the description. The second one is the size.
        let mut with_two_sizes = content.clone();
        with_two_sizes[end - 1] = 2;
        assert_eq!(ImageFormat::Avif.measure(&with_two_sizes), None);
    }

    #[test]
    fn survives_files_that_end_anywhere() {
        for (input, _) in golden::cases(include_str!("../../tools/compare/golden/trip/image-size.json")) {
            let content = BASE64_STANDARD.decode(input["content"].as_str().unwrap()).unwrap();
            for length in 0..content.len() {
                describe(&content[..length]);
            }
        }
    }
}
