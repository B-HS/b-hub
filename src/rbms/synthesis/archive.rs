use std::io::Write;

use flate2::{Compression, Crc, write::DeflateEncoder};

use super::{
    bms::{COUNT_FILE, HIT_FILE},
    sound::{COUNT, HIT},
    spec::short_id,
};

const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const END_SIGNATURE: u32 = 0x0605_4b50;
/// The oldest version that knows the method.
const VERSION: u16 = 20;
const UTF8_NAMES: u16 = 0x0800;
/// The first of January 1980, so that the same files always make the same archive.
const TIME: u16 = 0;
const DATE: u16 = 0x0021;

#[derive(Clone, Copy)]
enum Method {
    Store = 0,
    Deflate = 8,
}

/// Collects the files of a ZIP archive. Everything is small and in memory, so there are no lengths of 64 bits.
#[derive(Default)]
struct Archive {
    bytes: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

impl Archive {
    fn add(&mut self, name: &str, data: &[u8], method: Method) {
        let offset = length(&self.bytes);
        let deflated = match method {
            Method::Store => None,
            Method::Deflate => Some(deflate(data)),
        };
        let stored = deflated.as_deref().unwrap_or(data);
        let mut crc = Crc::new();
        crc.update(data);

        let mut header = Vec::new();
        for field in [VERSION, UTF8_NAMES, method as u16, TIME, DATE] {
            header.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), length(stored), length(data), length(name.as_bytes())] {
            header.extend(field.to_le_bytes());
        }
        self.bytes.extend(LOCAL_SIGNATURE.to_le_bytes());
        self.bytes.extend(&header);
        self.bytes.extend(name.as_bytes());
        self.bytes.extend(stored);

        self.directory.extend(CENTRAL_SIGNATURE.to_le_bytes());
        self.directory.extend(VERSION.to_le_bytes());
        self.directory.extend(&header);
        // There is no comment, only one disk and no attribute.
        self.directory.extend([0; 10]);
        self.directory.extend(offset.to_le_bytes());
        self.directory.extend(name.as_bytes());
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let offset = length(&self.bytes);
        self.bytes.extend(&self.directory);
        self.bytes.extend(END_SIGNATURE.to_le_bytes());
        self.bytes.extend([0; 4]);
        self.bytes.extend(self.count.to_le_bytes());
        self.bytes.extend(self.count.to_le_bytes());
        self.bytes.extend(length(&self.directory).to_le_bytes());
        self.bytes.extend(offset.to_le_bytes());
        self.bytes.extend([0; 2]);
        self.bytes
    }
}

fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).expect("charts are much smaller than 4 GiB")
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .and_then(|()| encoder.finish())
        .expect("writing to memory does not fail")
}

/// Packs a chart with the sounds that it plays.
pub fn pack(id: &str, chart: &[u8]) -> Vec<u8> {
    pack_with(id, chart, Method::Deflate)
}

fn pack_with(id: &str, chart: &[u8], method: Method) -> Vec<u8> {
    let mut archive = Archive::default();
    archive.add(&format!("rbms-training-{}.bms", short_id(id)), chart, method);
    archive.add(HIT_FILE, &HIT.to_wav(), Method::Store);
    archive.add(COUNT_FILE, &COUNT.to_wav(), Method::Store);
    archive.finish()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::DeflateDecoder;

    use super::*;

    const ID: &str = "tc_00000000000000000000000000000000";
    const CHART: &[u8] = include_bytes!("contract/basic-160.bms");

    fn read_u32(bytes: &[u8], at: usize) -> usize {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    }

    #[test]
    fn packs_the_bytes_of_the_original() {
        assert!(pack_with(ID, CHART, Method::Store) == include_bytes!("contract/basic-160.zip"));
    }

    #[test]
    fn compresses_only_the_chart() {
        let (stored, packed) = (pack_with(ID, CHART, Method::Store), pack(ID, CHART));
        let name_end = 30 + "rbms-training-00000000.bms".len();
        let packed_end = name_end + read_u32(&packed, 18);
        let mut chart = Vec::new();
        DeflateDecoder::new(&packed[name_end..packed_end]).read_to_end(&mut chart).unwrap();
        assert!(chart == CHART && packed.len() < stored.len());
        assert_eq!(packed[8..10], [8, 0]);
        // The checksum and the length before the compression.
        assert_eq!(packed[14..18], stored[14..18]);
        assert_eq!(packed[22..name_end], stored[22..name_end]);

        let directory = |bytes: &[u8]| read_u32(bytes, bytes.len() - 6);
        let sounds = &packed[packed_end..directory(&packed)];
        assert!(*sounds == stored[name_end + CHART.len()..directory(&stored)]);
        assert_eq!(read_u32(&packed, directory(&packed)), CENTRAL_SIGNATURE as usize);
    }
}
