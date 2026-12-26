use super::{ImageSize, reader::Reader};

const RIFF_LENGTH: usize = 4;
const CHUNK_HEADER_LENGTH: usize = 8;
const ANIMATION_FLAG: u8 = 0b10;
const KNOWN_FLAGS: u8 = 0b0011_1110;
const MAX_SIDE: u32 = 0x3fff;
/// How large a frame is and how it is shown comes before its picture.
const FRAME_HEADER_LENGTH: usize = 16;
const ANIMATION_HEADER_LENGTH: usize = 6;

struct Chunk<'a> {
    kind: [u8; 4],
    content: Reader<'a>,
}

/// Reads how the file is divided. A file that ends too early is refused, as its parts say how long they are.
pub fn measure(content: &[u8]) -> Option<ImageSize> {
    let mut reader = Reader(content.get(RIFF_LENGTH..)?);
    let length = usize::try_from(reader.u32_le()?).ok()?;
    let mut reader = Reader(reader.take(length)?);
    reader.take(4)?;
    let first = chunk(&mut reader)?;
    if first.kind != *b"VP8X" {
        let is_whole = reader.0.is_empty() || chunk(&mut reader).is_some();
        return read_picture(&first).filter(|_| is_whole);
    }
    let mut header = first.content;
    let [flags, _, _, _] = header.array()?;
    let (width, height) = (header.u24_le()? + 1, header.u24_le()? + 1);
    if flags & !KNOWN_FLAGS != 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let frames = if flags & ANIMATION_FLAG == 0 {
        let picture = read_still(&mut reader)?;
        u32::from((picture.width, picture.height) == (width, height))
    } else {
        count_frames(&mut reader, width, height)?
    };
    (frames > 0).then_some(ImageSize { width, height, frames })
}

fn chunk<'a>(reader: &mut Reader<'a>) -> Option<Chunk<'a>> {
    let kind = reader.array()?;
    let length = usize::try_from(reader.u32_le()?).ok()?;
    let content = Reader(reader.take(length)?);
    reader.take(length % 2)?;
    Some(Chunk { kind, content })
}

fn read_still(reader: &mut Reader) -> Option<ImageSize> {
    let mut picture = None;
    while !reader.0.is_empty() {
        let part = chunk(reader)?;
        match &part.kind {
            b"VP8 " | b"VP8L" | b"VP8X" if picture.is_some() => return None,
            b"VP8 " | b"VP8L" => picture = Some(read_picture(&part)?),
            _ => {}
        }
    }
    picture
}

fn count_frames(reader: &mut Reader, width: u32, height: u32) -> Option<u32> {
    let mut is_announced = false;
    let mut frames = 0;
    while !reader.0.is_empty() {
        let mut ahead = *reader;
        let part = chunk(&mut ahead)?;
        match &part.kind {
            b"ANIM" if part.content.0.len() >= ANIMATION_HEADER_LENGTH => is_announced = true,
            b"ANMF" if is_announced => {
                let content = reader.0.get(CHUNK_HEADER_LENGTH..reader.0.len() - ahead.0.len())?;
                let length = read_frame(Reader(content), width, height)?;
                frames += 1;
                // Whatever stands behind the picture of a frame is read like the chunks around it.
                reader.take(CHUNK_HEADER_LENGTH + length)?;
                continue;
            }
            b"ANMF" | b"ALPH" | b"VP8 " | b"VP8L" | b"VP8X" => return None,
            _ => {}
        }
        *reader = ahead;
    }
    Some(frames)
}

/// Reads a frame, which has to fit into the whole picture, and tells where its picture ends.
fn read_frame(content: Reader, width: u32, height: u32) -> Option<usize> {
    let mut frame = content;
    let mut position = Reader(frame.take(FRAME_HEADER_LENGTH)?);
    let (left, top) = (position.u24_le()? * 2, position.u24_le()? * 2);
    let mut part = chunk(&mut frame)?;
    if part.kind == *b"ALPH" {
        part = chunk(&mut frame)?;
        // The other kind has its own transparency.
        if part.kind != *b"VP8 " {
            return None;
        }
    }
    let picture = read_picture(&part)?;
    (left + picture.width <= width && top + picture.height <= height).then_some(content.0.len() - frame.0.len())
}

fn read_picture(chunk: &Chunk) -> Option<ImageSize> {
    let mut content = chunk.content;
    let (width, height) = match &chunk.kind {
        b"VP8 " => {
            let tag = content.u24_le()?;
            let is_shown_key_frame = tag & 1 == 0 && (tag >> 1) & 7 <= 3 && (tag >> 4) & 1 == 1;
            let is_first_part_whole = usize::try_from(tag >> 5).ok()? < chunk.content.0.len();
            if !is_shown_key_frame || !is_first_part_whole || content.array()? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            let side = |value: u16| u32::from(value & 0x3fff);
            (side(content.u16_le()?), side(content.u16_le()?))
        }
        b"VP8L" => {
            if content.u8()? != 0x2f {
                return None;
            }
            let bits = content.u32_le()?;
            if bits >> 29 != 0 {
                return None;
            }
            ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        _ => return None,
    };
    (width > 0 && height > 0).then_some(ImageSize { width, height, frames: 1 })
}
