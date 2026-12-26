use super::{ImageSize, reader::Reader};

const SIGNATURE_LENGTH: usize = 2;
const MAX_SIDE: u16 = 65500;
const MAX_SAMPLING: u8 = 4;
const MAX_SCAN_COMPONENTS: u8 = 4;
const TABLES: u8 = 4;
const CODE_LENGTHS: usize = 16;
const MAX_CODES: usize = 256;

struct Frame {
    size: ImageSize,
    components: Vec<u8>,
}

/// Reads up to where the pixels begin.
pub fn measure(content: &[u8]) -> Option<ImageSize> {
    let mut reader = Reader(content.get(SIGNATURE_LENGTH..)?);
    let mut frame = None;
    loop {
        match marker(&mut reader)? {
            // These stand alone.
            0x01 | 0xd0..=0xd7 => {}
            0xc4 => check_codes(segment(&mut reader)?)?,
            0xdb => check_quantization(segment(&mut reader)?)?,
            0xda => {
                let frame: Frame = frame?;
                check_scan(segment(&mut reader)?, &frame.components)?;
                return Some(frame.size);
            }
            0xc0..=0xc3 | 0xc9..=0xcb if frame.is_none() => frame = Some(read_frame(segment(&mut reader)?)?),
            0xdd => check_restart(segment(&mut reader)?)?,
            0xcc | 0xdc => {
                segment(&mut reader)?;
            }
            0xe0..=0xef | 0xfe => {
                let length = reader.u16()?.saturating_sub(2);
                reader.take(length.into())?;
            }
            _ => return None,
        }
    }
}

/// Finds the next marker. Whatever stands before it is passed over.
fn marker(reader: &mut Reader) -> Option<u8> {
    loop {
        while reader.u8()? != 0xff {}
        let kind = loop {
            match reader.u8()? {
                0xff => {}
                kind => break kind,
            }
        };
        if kind != 0 {
            return Some(kind);
        }
    }
}

fn segment<'a>(reader: &mut Reader<'a>) -> Option<Reader<'a>> {
    let length = reader.u16()?.checked_sub(2)?;
    reader.take(length.into()).map(Reader)
}

fn read_frame(mut content: Reader) -> Option<Frame> {
    let precision = content.u8()?;
    let (height, width) = (content.u16()?, content.u16()?);
    let count = content.u8()?;
    let mut components = Vec::new();
    for _ in 0..count {
        let [id, sampling, _] = content.array()?;
        if ![sampling >> 4, sampling & 0xf]
            .iter()
            .all(|factor| (1..=MAX_SAMPLING).contains(factor))
        {
            return None;
        }
        components.push(id);
    }
    let has_pixels = [width, height].iter().all(|side| (1..=MAX_SIDE).contains(side)) && count > 0;
    let is_valid = matches!(precision, 8 | 12 | 16) && has_pixels && content.0.is_empty();
    let size = ImageSize {
        width: width.into(),
        height: height.into(),
        frames: 1,
    };
    is_valid.then_some(Frame { size, components })
}

fn check_scan(mut content: Reader, components: &[u8]) -> Option<()> {
    let count = content.u8()?;
    let mut scanned = Vec::new();
    for _ in 0..count {
        let [id, _] = content.array()?;
        if !components.contains(&id) || scanned.contains(&id) {
            return None;
        }
        scanned.push(id);
    }
    let is_valid = (1..=MAX_SCAN_COMPONENTS).contains(&count) && content.0.len() == 3;
    is_valid.then_some(())
}

fn check_restart(content: Reader) -> Option<()> {
    (content.0.len() == 2).then_some(())
}

fn check_codes(mut content: Reader) -> Option<()> {
    while !content.0.is_empty() {
        let index = content.u8()?;
        let count = content.array::<CODE_LENGTHS>()?.iter().map(|count| usize::from(*count)).sum();
        if index & !0x10 >= TABLES || count > MAX_CODES {
            return None;
        }
        content.take(count)?;
    }
    Some(())
}

fn check_quantization(mut content: Reader) -> Option<()> {
    while !content.0.is_empty() {
        let index = content.u8()?;
        if index & 0xf >= TABLES {
            return None;
        }
        content.take(if index >> 4 == 0 { 64 } else { 128 })?;
    }
    Some(())
}
