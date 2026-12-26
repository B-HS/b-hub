//! The builds of the game that are known, and the charts that are excluded.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;

use super::{
    Rbms,
    chart::ChartHashes,
    error::Result,
    score::{
        input::check_length,
        policy::BuildTrust,
        value::{deserialize_object, deserialize_objects},
    },
};
use crate::{
    error::retry_locked,
    extract::Reason,
    javascript::{number::deserialize_integer, text::trim},
};

const MAX_NAME_LENGTH: usize = 32;
const MAX_CHANNEL_LENGTH: usize = 16;
const MAX_NOTE_LENGTH: usize = 255;
const DEFAULT_CHANNEL: &str = "stable";
const MAX_SOURCE_ID_LENGTH: usize = 64;
const MAX_LABEL_LENGTH: usize = 200;
const MAX_PATH_LENGTH: usize = 512;

/// A build of the game, by the hash of its file.
#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
pub struct Build {
    #[garde(custom(check_sha256))]
    pub sha256: String,
    #[serde(default)]
    #[garde(custom(check_name))]
    pub version: String,
    #[serde(default)]
    #[garde(custom(check_name))]
    pub platform: String,
    #[serde(default = "default_channel")]
    #[garde(custom(check_channel))]
    pub channel: String,
    /// In milliseconds.
    #[serde(default, deserialize_with = "deserialize_integer")]
    #[garde(range(min = 0))]
    pub released_at: i64,
    /// The runs of a build that is known but not trusted never count.
    #[serde(default = "yes")]
    #[garde(skip)]
    pub trusted: bool,
    #[serde(default)]
    #[garde(custom(check_note))]
    pub note: String,
}

/// Charts to exclude, which come from the same place.
#[derive(Debug, Deserialize, Validate)]
pub struct BlockedCharts {
    #[serde(deserialize_with = "deserialize_object")]
    #[garde(dive)]
    pub source: BlockedSource,
    #[serde(deserialize_with = "deserialize_objects")]
    #[garde(length(min = 1, max = 1000), dive)]
    pub charts: Vec<BlockedChart>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct BlockedSource {
    #[garde(custom(check_source_id))]
    pub id: String,
    #[garde(custom(check_label))]
    pub label: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct BlockedChart {
    #[garde(custom(check_md5))]
    pub md5: String,
    #[garde(custom(check_sha256))]
    pub sha256: String,
    /// Where the chart was found, for the administrators.
    #[garde(custom(check_path))]
    pub path: String,
}

/// How many charts came, and how many of them were new.
#[derive(Debug, Serialize)]
pub struct Blocked {
    pub received: usize,
    pub added: u64,
    pub already_listed: u64,
}

#[derive(Debug, Serialize)]
pub struct SourceSummary {
    pub id: String,
    pub label: String,
    pub charts: i64,
}

fn default_channel() -> String {
    DEFAULT_CHANNEL.to_owned()
}

const fn yes() -> bool {
    true
}

fn check_sha256(hash: &str, (): &()) -> garde::Result {
    require(ChartHashes::of(hash).sha256.is_some())
}

fn check_md5(hash: &str, (): &()) -> garde::Result {
    require(ChartHashes::of(hash).md5.is_some())
}

fn check_name(name: &str, (): &()) -> garde::Result {
    check_length(Some(name), MAX_NAME_LENGTH)
}

fn check_channel(channel: &str, (): &()) -> garde::Result {
    check_length(Some(channel), MAX_CHANNEL_LENGTH)
}

fn check_note(note: &str, (): &()) -> garde::Result {
    check_length(Some(note), MAX_NOTE_LENGTH)
}

/// Accepts words of small letters and digits with single hyphens between them.
fn check_source_id(id: &str, (): &()) -> garde::Result {
    check_length(Some(id), MAX_SOURCE_ID_LENGTH)?;
    let is_word = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    require(id.split('-').all(is_word))
}

fn check_label(label: &str, (): &()) -> garde::Result {
    check_filled(trim(label), MAX_LABEL_LENGTH)
}

fn check_path(path: &str, (): &()) -> garde::Result {
    check_filled(path, MAX_PATH_LENGTH)
}

fn check_filled(text: &str, max: usize) -> garde::Result {
    if text.is_empty() {
        return Err(Reason::TooShort.with_limit(1));
    }
    check_length(Some(text), max)
}

fn require(is_valid: bool) -> garde::Result {
    if is_valid { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

impl Rbms {
    /// Lists the builds that are known. The latest one comes first.
    pub async fn builds(&self) -> Result<Vec<Build>> {
        let builds = sqlx::query_as!(
            Build,
            r#"SELECT sha256, version, platform, channel, released_at, trusted AS "trusted: bool", note
               FROM rbms_client_build ORDER BY released_at DESC"#
        );
        Ok(builds.fetch_all(&self.services.database).await?)
    }

    pub async fn store_build(&self, build: &Build) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_client_build (sha256, version, platform, channel, released_at, trusted, note)
                 VALUES (?, ?, ?, ?, ?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE version = new.version, platform = new.platform, channel = new.channel,
                     released_at = new.released_at, trusted = new.trusted, note = new.note",
                build.sha256,
                build.version,
                build.platform,
                build.channel,
                build.released_at,
                build.trusted,
                build.note
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(())
    }

    /// What is known about the build that a run was played with.
    pub async fn build_trust(&self, sha256: Option<&str>) -> Result<BuildTrust> {
        let Some(sha256) = sha256.filter(|sha256| !sha256.is_empty()) else {
            return Ok(BuildTrust::Unknown);
        };
        let is_trusted = sqlx::query_scalar!(
            r#"SELECT trusted AS "trusted: bool" FROM rbms_client_build WHERE sha256 = ?"#,
            sha256
        );
        Ok(match is_trusted.fetch_optional(&self.services.database).await? {
            Some(true) => BuildTrust::Trusted,
            Some(false) => BuildTrust::Untrusted,
            None => BuildTrust::Unknown,
        })
    }

    /// Excludes charts from everything. Those that are listed already stay as they are, whichever of their hashes is known.
    pub async fn block_charts(&self, input: &BlockedCharts, account_id: Option<&str>) -> Result<Blocked> {
        let BlockedCharts { source, charts } = input;
        let label = trim(&source.label);
        let added = retry_locked(async || {
            let mut query = QueryBuilder::new(
                "INSERT IGNORE INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path, added_by_account_id) ",
            );
            query.push_values(charts, |mut row, chart| {
                row.push_bind(&chart.sha256)
                    .push_bind(&chart.md5)
                    .push_bind(&source.id)
                    .push_bind(label)
                    .push_bind(&chart.path)
                    .push_bind(account_id);
            });
            Ok(query.build().execute(&self.services.database).await?.rows_affected())
        })
        .await?;
        Ok(Blocked {
            received: charts.len(),
            added,
            already_listed: charts.len() as u64 - added,
        })
    }

    /// Lists where the excluded charts come from.
    pub async fn blocked_sources(&self) -> Result<Vec<SourceSummary>> {
        let sources = sqlx::query_as!(
            SourceSummary,
            r#"SELECT source_id AS id, MAX(source_label) AS "label!", COUNT(*) AS charts
               FROM rbms_chart_blocklist GROUP BY source_id ORDER BY source_id"#
        );
        Ok(sources.fetch_all(&self.services.database).await?)
    }
}
