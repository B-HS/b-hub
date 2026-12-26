use std::collections::HashSet;

use super::{ImageSize, reader::Reader};

/// A file with more items than this is refused before they are read.
const MAX_ITEMS: u32 = 1000;
const MAX_SIDE: u32 = 0x7fff_ffff;

/// What the file says about one of its items.
struct Item {
    id: u32,
    kind: [u8; 4],
    is_picture: bool,
    is_hidden: bool,
}

impl Item {
    /// Tells whether this can be the picture that the file is about. The other kinds only count next to it.
    fn is_main(&self) -> bool {
        matches!(&self.kind, b"av01" | b"grid" | b"iden" | b"iovl") && !self.is_hidden
    }
}

struct Part<'a> {
    kind: [u8; 4],
    content: Reader<'a>,
}

/// Reads the box that describes the pictures. Turning a picture changes neither the number of its pixels nor what this returns.
pub fn measure(content: &[u8]) -> Option<ImageSize> {
    let mut reader = Reader(content);
    let mut meta = loop {
        let part = read_box(&mut reader)?;
        if part.kind == *b"meta" {
            break part.content;
        }
    };
    if has_box(reader, b"meta") {
        return None;
    }
    first_version(&mut meta)?;
    let parts = read_boxes(meta)?;
    let find = |kind: &[u8; 4]| find_box(&parts, kind);
    let mut handler = find(b"hdlr")?;
    first_version(&mut handler)?;
    let [_, kind]: [[u8; 4]; 2] = [handler.array()?, handler.array()?];
    if kind != *b"pict" {
        return None;
    }
    let primary = read_primary(find(b"pitm")?)?;
    let items = read_items(find(b"iinf")?)?;
    let known: HashSet<u32> = items.iter().filter(|item| item.is_picture).map(|item| item.id).collect();
    let references = find(b"iref").map_or(Some(Vec::new()), read_additions)?;
    let additions: HashSet<u32> = references
        .into_iter()
        .filter(|(_, targets)| targets.iter().any(|target| known.contains(target)))
        .map(|(item, _)| item)
        .collect();
    find(b"iloc")?;
    if !items.iter().any(|item| item.id == primary && item.is_main()) || additions.contains(&primary) {
        return None;
    }
    let pictures = items
        .iter()
        .filter(|item| item.is_picture && !item.is_hidden && !additions.contains(&item.id))
        .count();
    let (width, height) = read_size(find(b"iprp")?, primary)?;
    let is_valid = [width, height].iter().all(|side| (1..=MAX_SIDE).contains(side));
    is_valid.then_some(ImageSize {
        width,
        height,
        frames: u32::try_from(pictures).ok()?.max(1),
    })
}

fn read_box<'a>(reader: &mut Reader<'a>) -> Option<Part<'a>> {
    let (length, kind) = (reader.u32()?, reader.array()?);
    let length = match length {
        0 => reader.0.len(),
        1 => usize::try_from(reader.array().map(u64::from_be_bytes)?).ok()?.checked_sub(16)?,
        length => usize::try_from(length).ok()?.checked_sub(8)?,
    };
    let content = Reader(reader.take(length)?);
    Some(Part { kind, content })
}

/// Looks for a box, also for one that the file ends within.
fn has_box(mut reader: Reader, kind: &[u8; 4]) -> bool {
    loop {
        if reader.0.get(4..8) == Some(kind) {
            return true;
        }
        if read_box(&mut reader).is_none() {
            return false;
        }
    }
}

fn read_boxes(mut reader: Reader) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    while !reader.0.is_empty() {
        parts.push(read_box(&mut reader)?);
    }
    Some(parts)
}

fn find_box<'a>(parts: &[Part<'a>], kind: &[u8; 4]) -> Option<Reader<'a>> {
    parts.iter().find(|part| part.kind == *kind).map(|part| part.content)
}

/// Reads the version of a box, and leaves out its flags.
fn full_box(reader: &mut Reader) -> Option<u8> {
    reader.array().map(|[version, _, _, _]| version)
}

/// Refuses versions of a box that nobody has defined.
fn first_version(reader: &mut Reader) -> Option<()> {
    (full_box(reader)? == 0).then_some(())
}

/// Reads a number that is longer in newer versions of a box.
fn number(reader: &mut Reader, is_long: bool) -> Option<u32> {
    if is_long { reader.u32() } else { reader.u16().map(u32::from) }
}

fn read_primary(mut content: Reader) -> Option<u32> {
    let version = full_box(&mut content)?;
    number(&mut content, version > 0)
}

fn read_items(mut content: Reader) -> Option<Vec<Item>> {
    let version = full_box(&mut content)?;
    let count = number(&mut content, version > 0).filter(|count| *count <= MAX_ITEMS)?;
    (0..count).map(|_| read_item(read_box(&mut content)?)).collect()
}

fn read_item(Part { kind, content: mut entry }: Part) -> Option<Item> {
    let [version @ 0..=3, _, _, flags] = entry.array()? else {
        return None;
    };
    let id = number(&mut entry, version > 2)?;
    entry.u16()?;
    // The first versions do not say what an item is.
    let item_kind = if version < 2 { [0; 4] } else { entry.array()? };
    let is_picture = match &item_kind {
        b"mime" => entry.0.split(|byte| *byte == 0).nth(1) == Some(b"image/jpeg"),
        b"av01" | b"avc1" | b"grid" | b"hvc1" | b"iden" | b"iovl" | b"j2k1" | b"jpeg" | b"lhv1" | b"mski" | b"unci" | b"vvc1" => true,
        _ => false,
    };
    (kind == *b"infe").then_some(Item {
        id,
        kind: item_kind,
        is_picture,
        is_hidden: flags & 1 != 0,
    })
}

/// Lists the items that only add something to others, such as their transparency, together with those others.
fn read_additions(mut content: Reader) -> Option<Vec<(u32, Vec<u32>)>> {
    let version = full_box(&mut content)?;
    read_boxes(content)?
        .into_iter()
        .filter(|part| matches!(&part.kind, b"auxl" | b"thmb"))
        .map(|Part { mut content, .. }| {
            let item = number(&mut content, version > 0)?;
            let targets = (0..content.u16()?).map(|_| number(&mut content, version > 0));
            Some((item, targets.collect::<Option<_>>()?))
        })
        .collect()
}

fn read_size(content: Reader, item: u32) -> Option<(u32, u32)> {
    let parts = read_boxes(content)?;
    let properties = read_boxes(find_box(&parts, b"ipco")?)?;
    let indexes = find_indexes(find_box(&parts, b"ipma")?, item)?;
    let own = || indexes.iter().filter_map(|index| properties.get(index.checked_sub(1)?));
    let mut sizes = own().filter(|property| property.kind == *b"ispe");
    let (mut size, None) = (sizes.next()?.content, sizes.next()) else {
        return None;
    };
    first_version(&mut size)?;
    let (width, height) = (size.u32()?, size.u32()?);
    own()
        .filter(|property| property.kind == *b"clap")
        .all(|property| fits(property.content, width, height).unwrap_or(false))
        .then_some((width, height))
}

/// Tells whether the part of a picture that is shown lies within it. The picture counts as a whole either way.
fn fits(mut part: Reader, width: u32, height: u32) -> Option<bool> {
    let mut is_within = |side: u32| {
        let (length, divisor) = (u64::from(part.u32()?), u64::from(part.u32()?));
        Some(length > 0 && divisor > 0 && length <= u64::from(side) * divisor)
    };
    Some(is_within(width)? && is_within(height)?)
}

/// Finds which properties belong to an item. They are counted from one.
fn find_indexes(mut content: Reader, wanted: u32) -> Option<Vec<usize>> {
    let [version, _, _, flags] = content.array()?;
    let is_long = flags & 1 != 0;
    let mut found = None;
    for _ in 0..content.u32()? {
        let id = number(&mut content, version > 0)?;
        let count = content.u8()?;
        let indexes = (0..count).map(|_| {
            // The first bit says whether a reader has to know the property.
            if is_long {
                content.u16().map(|index| usize::from(index & 0x7fff))
            } else {
                content.u8().map(|index| usize::from(index & 0x7f))
            }
        });
        let indexes = indexes.collect::<Option<Vec<_>>>()?;
        if id == wanted && found.is_none() {
            found = Some(indexes);
        }
    }
    found
}
