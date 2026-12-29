//! Looks at an update before `yrs` reads it.
//!
//! A few bytes can claim that billions of entries follow, or put lists into each other without end. Reading either would end the whole
//! server, not only the request. An update of the editor never does that, and only has the kinds of content that are known here.

use super::ROOT;

/// How deep lists and objects in an attribute may lie in each other.
const MAX_VALUE_DEPTH: usize = 32;

const GARBAGE: u8 = 0;
const DELETED: u8 = 1;
const STRING: u8 = 4;
const FORMAT: u8 = 6;
const TYPE: u8 = 7;
const ANY: u8 = 8;
const SKIP: u8 = 10;
const CONTENT: u8 = 0b0000_1111;
const HAS_ORIGIN: u8 = 0b1000_0000;
const HAS_RIGHT_ORIGIN: u8 = 0b0100_0000;
const HAS_PARENT_SUB: u8 = 0b0010_0000;

const XML_ELEMENT: u8 = 3;
const XML_TEXT: u8 = 6;

/// Bytes that are left to read.
struct Reader<'a>(&'a [u8]);

/// Whether an update has the form that the editor gives it, as far as that is needed to read it safely.
pub fn is_harmless(update: &[u8]) -> bool {
    scan(&mut Reader(update)).is_some()
}

fn scan(reader: &mut Reader<'_>) -> Option<()> {
    for _ in 0..reader.count()? {
        let blocks = reader.count()?;
        reader.integer()?; // client
        reader.integer()?; // clock
        for _ in 0..blocks {
            block(reader)?;
        }
    }
    // What was deleted follows.
    for _ in 0..reader.count()? {
        reader.integer()?; // client
        for _ in 0..reader.count()? {
            reader.id()?; // clock and length
        }
    }
    reader.0.is_empty().then_some(())
}

fn block(reader: &mut Reader<'_>) -> Option<()> {
    let info = reader.byte()?;
    if matches!(info, GARBAGE | SKIP) {
        return reader.integer().map(drop);
    }
    for flag in [HAS_ORIGIN, HAS_RIGHT_ORIGIN] {
        if info & flag != 0 {
            reader.id()?;
        }
    }
    if info & (HAS_ORIGIN | HAS_RIGHT_ORIGIN) == 0 {
        if reader.integer()? == 1 {
            // Nothing would ever read what is somewhere else.
            (reader.string()? == ROOT.as_bytes()).then_some(())?;
        } else {
            reader.id()?;
        }
        if info & HAS_PARENT_SUB != 0 {
            reader.string()?;
        }
    }
    match info & CONTENT {
        DELETED => reader.integer().map(drop),
        STRING => reader.string().map(drop),
        // The value is JSON, which has a limit of its own.
        FORMAT => reader.string().and_then(|_| reader.string()).map(drop),
        TYPE => match reader.byte()? {
            XML_ELEMENT => reader.string().map(drop),
            XML_TEXT => Some(()),
            _ => None,
        },
        ANY => {
            for _ in 0..reader.count()? {
                value(reader, MAX_VALUE_DEPTH)?;
            }
            Some(())
        }
        _ => None,
    }
}

fn value(reader: &mut Reader<'_>, depth: usize) -> Option<()> {
    let depth = depth.checked_sub(1)?;
    match reader.byte()? {
        120 | 121 | 126 | 127 => Some(()),
        125 => reader.integer().map(drop),
        124 => reader.take(4).map(drop),
        122 | 123 => reader.take(8).map(drop),
        119 => reader.string().map(drop),
        118 => {
            for _ in 0..reader.count()? {
                reader.string()?;
                value(reader, depth)?;
            }
            Some(())
        }
        117 => {
            for _ in 0..reader.count()? {
                value(reader, depth)?;
            }
            Some(())
        }
        _ => None,
    }
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    /// Seven bits in every byte, the lowest first. Numbers with a sign take as many bytes, and their value does not matter here.
    fn integer(&mut self) -> Option<u64> {
        let mut number = 0;
        for shift in (0..u64::BITS).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    /// How many entries follow. Each of them takes at least a byte.
    fn count(&mut self) -> Option<usize> {
        let count = usize::try_from(self.integer()?).ok()?;
        (count <= self.0.len()).then_some(count)
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let length = self.integer()?;
        self.take(usize::try_from(length).ok()?)
    }

    fn id(&mut self) -> Option<()> {
        self.integer()?;
        self.integer().map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_does_not_end_where_it_should() {
        assert!(is_harmless(&[0, 1, 7, 1, 0, 3]), "only deletes something");
        assert!(!is_harmless(&[0, 1, 7, 2, 0, 3]));
        assert!(!is_harmless(&[0, 0, 0]));
    }

    /// An update with one block that is right below the body.
    fn with_block(content: u8, rest: &[u8]) -> Vec<u8> {
        [&[1, 1, 1, 0, content, 1, 4], ROOT.as_bytes(), rest, &[0]].concat()
    }

    #[test]
    fn takes_what_the_editor_writes() {
        assert!(is_harmless(&[0, 0]));
        assert!(is_harmless(&with_block(TYPE, &[XML_ELEMENT, 1, b'p'])));
        assert!(is_harmless(&with_block(ANY, &[1, 118, 1, 1, b'a', 117, 2, 120, 125, 1])));
    }

    #[test]
    fn refuses_what_claims_to_be_large() {
        assert!(!is_harmless(&[0xff, 0xff, 0xff, 0xff, 0x0f, 1, 1, 0]));
        assert!(!is_harmless(&with_block(ANY, &[0xff, 0xff, 0xff, 0x7f, 120])));
        assert!(!is_harmless(&with_block(ANY, &[1, 118, 0xff, 0xff, 0xff, 0x7f, 120])));
        assert!(!is_harmless(&[]));
    }

    #[test]
    fn refuses_values_that_lie_too_deep_in_each_other() {
        let nested = |depth: usize| with_block(ANY, &[&[1][..], &[117, 1].repeat(depth), &[126]].concat());
        assert!(is_harmless(&nested(MAX_VALUE_DEPTH - 1)));
        assert!(!is_harmless(&nested(MAX_VALUE_DEPTH)));
        assert!(!is_harmless(&nested(400_000)));
    }

    #[test]
    fn refuses_what_the_editor_does_not_have() {
        for (content, rest) in [(9, &[1, b'a', 118, 0][..]), (3, &[1, 0]), (5, &[2, b'{', b'}']), (TYPE, &[1])] {
            assert!(!is_harmless(&with_block(content, rest)), "{content}");
        }
        assert!(
            !is_harmless(&[1, 1, 1, 0, STRING, 1, 1, b'x', 1, b'a', 0]),
            "another place than the body"
        );
    }
}
