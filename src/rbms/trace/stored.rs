//! How large documents are stored: as JSON that is written like in JavaScript, and compressed.

use std::io::{self, BufWriter, Write};

use flate2::{Compression, write::GzEncoder};
use serde::Serialize;
use serde_json::ser::Formatter;
use sha2::{Digest, Sha256};

use crate::javascript::number;

/// A document that is ready for its column.
pub struct Compressed {
    pub data: Vec<u8>,
    /// How many bytes the text had before.
    pub text_size: usize,
}

/// Writes numbers like `JSON.stringify`, where `2.0` is `2`.
struct JavaScript;

/// Passes on what is written as long as there is not too much of it.
struct Counter<W> {
    inner: W,
    size: usize,
    max: usize,
}

struct Hasher(Sha256);

impl Formatter for JavaScript {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(number::to_string(value).as_bytes())
    }
}

impl<W: Write> Write for Counter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.size + bytes.len() > self.max {
            return Err(io::Error::other("the document is too large"));
        }
        let written = self.inner.write(bytes)?;
        self.size += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Write for Hasher {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes a document piece by piece, since the whole text can take many times as much memory as what it was read from.
fn write<T: Serialize, W: Write>(document: &T, output: W, max: usize) -> io::Result<(W, usize)> {
    let counter = Counter {
        inner: output,
        size: 0,
        max,
    };
    let mut writer = BufWriter::new(counter);
    document.serialize(&mut serde_json::Serializer::with_formatter(&mut writer, JavaScript))?;
    let counter = writer.into_inner().map_err(io::IntoInnerError::into_error)?;
    Ok((counter.inner, counter.size))
}

pub fn compress<T: Serialize>(document: &T) -> io::Result<Compressed> {
    let (encoder, text_size) = write(document, GzEncoder::new(Vec::new(), Compression::default()), usize::MAX)?;
    Ok(Compressed {
        data: encoder.finish()?,
        text_size,
    })
}

/// The SHA-256 of the text.
pub fn hash<T: Serialize>(document: &T) -> io::Result<String> {
    let (hasher, _) = write(document, Hasher(Sha256::new()), usize::MAX)?;
    Ok(hex::encode(hasher.0.finalize()))
}

/// Writes a document for a column of JSON, unless its text takes more bytes than this.
pub fn to_text<T: Serialize>(document: &T, max: usize) -> io::Result<String> {
    let (text, _) = write(document, Vec::new(), max)?;
    String::from_utf8(text).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{golden, rbms::table::decompress};

    #[test]
    fn writes_what_the_original_stores() {
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/shared/json-text.json")) {
            let number: serde_json::Result<f64> = serde_json::from_str(input.as_str().unwrap());
            let Ok(number) = number else { continue };
            let text = output["text"].as_str().unwrap();
            assert_eq!(to_text(&number, 100).unwrap(), text, "{input}");
            let compressed = compress(&number).unwrap();
            assert_eq!(decompress(&compressed.data).unwrap(), text.as_bytes());
            assert_eq!(compressed.text_size, text.len());
            assert_eq!(hash(&number).unwrap(), hex::encode(Sha256::digest(text)));
        }
    }

    #[test]
    fn stops_before_a_text_becomes_too_large() {
        assert_eq!(to_text(&[1.0, 2.5], 7).unwrap(), "[1,2.5]");
        assert!(to_text(&[1.0, 2.5], 6).is_err());
        assert!(to_text(&vec![0; 100_000], 100_000).is_err());
    }
}
