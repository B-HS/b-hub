//! The charts that scores belong to.

use super::{
    Rbms,
    error::{Code, Result},
};
use crate::{
    error::{is_duplicate, retry_locked},
    time::Timestamp,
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

/// What a run tells about the chart that it was played on.
#[derive(Clone, Copy, Debug)]
pub struct SeenChart<'a> {
    pub sha256: &'a str,
    pub md5: Option<&'a str>,
    pub title: &'a str,
    pub artist: &'a str,
    pub level: Option<i32>,
    pub mode: &'a str,
    pub notes: i32,
    pub lntype: i32,
}

/// The hashes of a chart that is stored.
#[derive(Clone, Debug)]
pub struct KnownChart {
    pub sha256: String,
    pub md5: Option<String>,
}

impl From<SeenChart<'_>> for KnownChart {
    fn from(seen: SeenChart<'_>) -> Self {
        Self {
            sha256: seen.sha256.to_owned(),
            md5: seen.md5.map(str::to_owned),
        }
    }
}

fn first_filled<'a>(stored: &'a str, seen: &'a str) -> &'a str {
    if stored.is_empty() { seen } else { stored }
}

impl Rbms {
    /// Finds a stored chart by either hash. The SHA-256 decides when there are both.
    pub async fn find_chart(&self, hashes: ChartHashes<'_>) -> Result<Option<Chart>> {
        let database = &self.services.database;
        let chart = if let Some(sha256) = hashes.sha256 {
            sqlx::query_as!(
                Chart,
                "SELECT sha256, md5, title, artist, level, mode, notes FROM rbms_chart WHERE sha256 = ?",
                sha256
            )
            .fetch_optional(database)
            .await?
        } else if let Some(md5) = hashes.md5 {
            sqlx::query_as!(
                Chart,
                "SELECT sha256, md5, title, artist, level, mode, notes FROM rbms_chart WHERE md5 = ?",
                md5
            )
            .fetch_optional(database)
            .await?
        } else {
            None
        };
        Ok(chart)
    }

    /// Finds the chart that a path names. What is no hash is refused, and a chart that nobody has played is missing.
    pub async fn chart_at(&self, hash: &str) -> Result<Option<Chart>> {
        let hashes = ChartHashes::of(hash);
        if hashes == ChartHashes::default() {
            return Err(Code::IrChartNotFound.into());
        }
        self.find_chart(hashes).await
    }

    /// Whether an administrator has excluded the chart from everything. Either hash is enough. Hashes that are none are nobody's.
    pub async fn is_blocked(&self, hashes: ChartHashes<'_>) -> Result<bool> {
        let sha256 = hashes.sha256.and_then(|sha256| ChartHashes::of(sha256).sha256);
        let md5 = hashes.md5.and_then(|md5| ChartHashes::of(md5).md5);
        if sha256.is_none() && md5.is_none() {
            return Ok(false);
        }
        let is_blocked = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM rbms_chart_blocklist WHERE sha256 = ? OR md5 = ?) AS "is_blocked!: bool""#,
            sha256,
            md5
        );
        Ok(is_blocked.fetch_one(&self.services.database).await?)
    }

    /// Refuses a chart that an administrator has excluded before anything about it is stored.
    pub async fn refuse_blocked(&self, hashes: ChartHashes<'_>) -> Result<()> {
        if self.is_blocked(hashes).await? {
            Err(Code::IrChartBlocked.into())
        } else {
            Ok(())
        }
    }

    /// Stores a chart that somebody has played. Of one that is there already, only what is empty is filled in. A MD5 that another chart
    /// has is left out, because the game would send a run that is refused for that again and again.
    pub async fn ensure_chart(&self, seen: SeenChart<'_>) -> Result<KnownChart> {
        let hashes = ChartHashes {
            md5: None,
            sha256: Some(seen.sha256),
        };
        let mut stored = self.find_chart(hashes).await?;
        if stored.is_none() {
            for new in [seen, SeenChart { md5: None, ..seen }] {
                match self.insert_chart(new).await {
                    Ok(()) => return Ok(new.into()),
                    Err(error) if is_duplicate(&error) => {}
                    Err(error) => return Err(error.into()),
                }
                // Somebody else was the first one to play it a moment ago, or another chart has the MD5.
                stored = self.find_chart(hashes).await?;
                if stored.is_some() {
                    break;
                }
            }
        }
        let stored = stored.ok_or(sqlx::Error::RowNotFound)?;
        let md5 = stored
            .md5
            .as_deref()
            .filter(|md5| !md5.is_empty())
            .or(seen.md5)
            .or(stored.md5.as_deref());
        let (title, artist) = (first_filled(&stored.title, seen.title), first_filled(&stored.artist, seen.artist));
        let level = stored.level.or(seen.level);
        let filled = SeenChart {
            md5,
            title,
            artist,
            level,
            ..seen
        };
        if (md5, title, artist, level) == (stored.md5.as_deref(), &stored.title, &stored.artist, stored.level) {
            return Ok(filled.into());
        }
        match self.fill_chart(filled).await {
            Ok(()) => Ok(filled.into()),
            Err(error) if is_duplicate(&error) => {
                let filled = SeenChart {
                    md5: stored.md5.as_deref(),
                    ..filled
                };
                self.fill_chart(filled).await?;
                Ok(filled.into())
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn insert_chart(&self, seen: SeenChart<'_>) -> sqlx::Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_chart (sha256, md5, title, artist, level, mode, notes, lntype, extra)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, '{}')",
                seen.sha256,
                seen.md5,
                seen.title,
                seen.artist,
                seen.level,
                seen.mode,
                seen.notes,
                seen.lntype
            )
            .execute(&self.services.database)
            .await
        })
        .await
        .map(drop)
    }

    async fn fill_chart(&self, filled: SeenChart<'_>) -> sqlx::Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "UPDATE rbms_chart SET md5 = ?, title = ?, artist = ?, level = ?, updated_at = ? WHERE sha256 = ?",
                filled.md5,
                filled.title,
                filled.artist,
                filled.level,
                Timestamp::now(),
                filled.sha256
            )
            .execute(&self.services.database)
            .await
        })
        .await
        .map(drop)
    }

    /// Takes what is missing about a chart from the difficulty tables that come with the server.
    pub fn fill_chart_text(&self, md5: &str, title: String, artist: String) -> (String, String) {
        let text = if title.is_empty() || artist.is_empty() {
            self.table_text(md5)
        } else {
            None
        };
        match text {
            Some(text) => (
                if title.is_empty() { text.title.to_owned() } else { title },
                if artist.is_empty() { text.artist.to_owned() } else { artist },
            ),
            None => (title, artist),
        }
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
