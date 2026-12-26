use super::{ImageSize, reader::Reader};

const SIGNATURE_LENGTH: usize = 8;
const MAX_SIDE: u32 = 100_000_000;
const MAX_LENGTH: usize = 0x7fff_ffff;

/// Reads up to where the pixels begin.
pub fn measure(content: &[u8]) -> Option<ImageSize> {
    let mut reader = Reader(content.get(SIGNATURE_LENGTH..)?);
    let (kind, header) = chunk(&mut reader)?;
    if kind != *b"IHDR" {
        return None;
    }
    let (size, has_palette) = read_header(Reader(header))?;
    let mut palette_is_missing = has_palette;
    loop {
        let mut ahead = reader;
        let length = usize::try_from(ahead.u32()?).ok()?;
        if ahead.array()? == *b"IDAT" {
            return (!palette_is_missing && length <= MAX_LENGTH).then_some(size);
        }
        let (kind, content) = chunk(&mut reader)?;
        match &kind {
            b"PLTE" if !content.is_empty() && content.len().is_multiple_of(3) => palette_is_missing = false,
            // Pictures that do not need a palette may have a damaged one.
            b"PLTE" if !has_palette => {}
            // The other parts that begin with a capital letter cannot be here.
            [b'A'..=b'Z', ..] => return None,
            _ => {}
        }
    }
}

fn chunk<'a>(reader: &mut Reader<'a>) -> Option<([u8; 4], &'a [u8])> {
    let length = usize::try_from(reader.u32()?).ok()?;
    if length > MAX_LENGTH {
        return None;
    }
    let kind: [u8; 4] = reader.array()?;
    if !kind.iter().all(u8::is_ascii_alphabetic) {
        return None;
    }
    let content = reader.take(length)?;
    // The sum over the chunk. Decoders tell whoever looks at the picture when it is wrong.
    reader.u32()?;
    Some((kind, content))
}

fn read_header(mut header: Reader) -> Option<(ImageSize, bool)> {
    let (width, height) = (header.u32()?, header.u32()?);
    let [depth, color, 0, 0, 0 | 1] = header.array()? else {
        return None;
    };
    let is_depth_known = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    let is_valid = header.0.is_empty() && is_depth_known && [width, height].iter().all(|side| (1..=MAX_SIDE).contains(side));
    let size = ImageSize { width, height, frames: 1 };
    is_valid.then_some((size, color == 3))
}
