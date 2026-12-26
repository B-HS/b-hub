use super::{ImageSize, reader::Reader};

const SIGNATURE_LENGTH: usize = 6;
const EXTENSION: u8 = 0x21;
const COMMENT: u8 = 0xfe;
const IMAGE: u8 = 0x2c;
const DESCRIPTOR_LENGTH: usize = 10;
const TRAILER: u8 = 0x3b;
const MAX_CODE_SIZE: u8 = 12;
/// A frame that ends too early counts when this much of its pixels is there.
const MIN_PIXEL_DATA: usize = 3;
/// Sizes that programs wrote for the screen they ran on. The frames tell how large such a picture is.
const SCREENS: [(u16, u16); 6] = [(640, 480), (640, 512), (800, 600), (1024, 768), (1280, 1024), (1600, 1200)];
const MAX_TRUSTED_SIDE: u16 = 2048;

enum Frame {
    Complete,
    CutOff,
}

enum Stop {
    /// There are no more frames, or the file ends before the next one is complete.
    End,
    Damaged,
}

/// Reads the whole file, because the number of frames is written nowhere.
pub fn measure(content: &[u8]) -> Option<ImageSize> {
    let mut reader = Reader(content.get(SIGNATURE_LENGTH..)?);
    let (width, height) = (reader.u16_le()?, reader.u16_le()?);
    let [flags, _, _] = reader.array()?;
    skip_colors(&mut reader, flags)?;
    let is_trusted = [width, height].iter().all(|side| (1..=MAX_TRUSTED_SIDE).contains(side)) && !SCREENS.contains(&(width, height));
    let (width, height) = if is_trusted { (width.into(), height.into()) } else { (1, 1) };
    let mut size = ImageSize { width, height, frames: 0 };
    loop {
        match read_frame(&mut reader, &mut size) {
            Ok(Frame::Complete) => size.frames += 1,
            Ok(Frame::CutOff) if size.frames > 0 => {
                size.frames += 1;
                return Some(size);
            }
            Err(Stop::End) if size.frames > 0 => return Some(size),
            _ => return None,
        }
    }
}

/// Reads one frame. The first one makes the picture larger when it reaches beyond it.
fn read_frame(reader: &mut Reader, size: &mut ImageSize) -> Result<Frame, Stop> {
    if reader.0.first() == Some(&TRAILER) {
        return Err(Stop::End);
    }
    while reader.0.first() == Some(&EXTENSION) {
        let [_, label] = reader.array().ok_or(Stop::End)?;
        // The first block of the others has a fixed place, so its length does not say whether more follow.
        if label != COMMENT {
            skip_block(reader).ok_or(Stop::End)?;
        }
        skip_blocks(reader).ok_or(Stop::End)?;
    }
    if reader.0.len() < DESCRIPTOR_LENGTH {
        return Err(Stop::End);
    }
    if reader.u8() != Some(IMAGE) {
        return Err(Stop::Damaged);
    }
    let mut side = || reader.u16_le().map(u32::from).ok_or(Stop::End);
    let (left, top, width, height) = (side()?, side()?, side()?, side()?);
    let flags = reader.u8().ok_or(Stop::End)?;
    if size.frames == 0 {
        size.width = size.width.max(left + width);
        size.height = size.height.max(top + height);
    }
    skip_colors(reader, flags).ok_or(Stop::End)?;
    if reader.0.len() < MIN_PIXEL_DATA {
        return Err(Stop::End);
    }
    if reader.u8().is_none_or(|code_size| code_size >= MAX_CODE_SIZE) {
        return Err(Stop::Damaged);
    }
    Ok(skip_blocks(reader).map_or(Frame::CutOff, |()| Frame::Complete))
}

fn skip_colors(reader: &mut Reader, flags: u8) -> Option<()> {
    if flags & 0x80 != 0 {
        reader.take(3 << ((flags & 7) + 1))?;
    }
    Some(())
}

/// Skips blocks up to the empty one that ends them.
fn skip_blocks(reader: &mut Reader) -> Option<()> {
    while skip_block(reader)? > 0 {}
    Some(())
}

/// Skips one block and tells how long it is.
fn skip_block(reader: &mut Reader) -> Option<u8> {
    let length = reader.u8()?;
    reader.take(length.into())?;
    Some(length)
}
