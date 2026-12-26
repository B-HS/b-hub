//! The charts that scores belong to. Bundle S2 writes this.

use super::{
    Rbms,
    error::{RbmsError, Result},
};

const MD5_LENGTH: usize = 32;
const SHA256_LENGTH: usize = 64;

/// The two hashes that charts are known by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChartHashes<'a> {
    pub md5: Option<&'a str>,
    pub sha256: Option<&'a str>,
}

/// A chart as it is stored. Those who only need its hashes and its title do not have to read more.
#[derive(Clone, Debug)]
pub struct Chart {
    pub sha256: String,
    pub md5: Option<String>,
    pub title: String,
    pub artist: String,
    pub level: Option<i32>,
    pub mode: String,
    pub notes: i32,
}

impl<'a> ChartHashes<'a> {
    /// Tells by the length which hash a path or a body has. Everything else is no hash, and neither are capital letters.
    pub fn of(hash: &'a str) -> Self {
        let is_hexadecimal = hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        Self {
            md5: (is_hexadecimal && hash.len() == MD5_LENGTH).then_some(hash),
            sha256: (is_hexadecimal && hash.len() == SHA256_LENGTH).then_some(hash),
        }
    }
}

impl Rbms {
    /// Finds a stored chart by either hash. The SHA-256 decides when there are both.
    #[allow(clippy::unused_async, reason = "bundle S2 reads the database here")]
    pub async fn find_chart(&self, _hashes: ChartHashes<'_>) -> Result<Option<Chart>> {
        Err(RbmsError::unwritten())
    }

    /// Whether an administrator has excluded the chart from everything. Either hash is enough. Hashes that are none are nobody's.
    #[allow(clippy::unused_async, reason = "bundle S2 reads the database here")]
    pub async fn is_blocked(&self, _hashes: ChartHashes<'_>) -> Result<bool> {
        Err(RbmsError::unwritten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_hashes_apart_by_their_length() {
        let (md5, sha256) = ("0a".repeat(16), "0a".repeat(32));
        assert_eq!(ChartHashes::of(&md5).md5, Some(md5.as_str()));
        assert_eq!(ChartHashes::of(&md5).sha256, None);
        assert_eq!(ChartHashes::of(&sha256).sha256, Some(sha256.as_str()));
        for hash in ["", "0a", &"0A".repeat(16), &"0g".repeat(16)] {
            assert_eq!(ChartHashes::of(hash), ChartHashes::default(), "{hash}");
        }
    }
}
