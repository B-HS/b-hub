//! The layouts of charts, which an administrator uploads. They stay on the server: no address answers with one, only with what was worked
//! out from it.

use std::collections::{HashMap, HashSet};

use garde::{Path, Report, Validate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, MySql, QueryBuilder};

use super::{
    input::{check_lengths, check_sha256, default_batch, require},
    list::{MAX_NOTES, MAX_TIME_US, TempoChange, Within, deserialize_list, deserialize_optional_name, deserialize_within},
    stored::{Compressed, compress, hash},
};
use crate::{
    domain::Domain,
    error::{is_duplicate, retry_locked},
    extract::Reason,
    heavy::{self, Lane as Turn},
    javascript::number::{deserialize_integer, deserialize_optional_integer},
    rbms::{
        Rbms,
        analysis::{
            chart_features::{ChartFeatures, ChartNotes, ChartPattern, LongNoteKind, compute_chart_features},
            constants::ANALYSIS_VERSION,
            pattern_tags::PatternTag,
            record::Record,
            to_json,
        },
        chart::ChartHashes,
        course::catalog::push_list,
        error::{RbmsError, Result},
        extract::parse,
        score::value::{Object, deserialize_object},
        table::decompress,
    },
    time::Timestamp,
};

const FORMAT: &str = "rbms-chart-pattern";
const MODE: &str = "BEAT_7K";
/// How many charts are looked up with one statement.
const LOOKUP_SIZE: usize = 1000;
/// How many charts one read looks at again, because their features are of an older version.
const MAX_REPEATED: usize = 10;

type Lane = Within<u8, 0, 7>;

/// A layout as the tools of the game write it. It is stored with these fields in this order.
#[derive(Debug, Deserialize, Serialize, Validate)]
#[garde(allow_unvalidated)]
pub struct PatternUpload {
    #[garde(custom(check_format))]
    format: String,
    #[serde(deserialize_with = "deserialize_within::<_, _, 1, 1>")]
    version: i32,
    #[serde(deserialize_with = "deserialize_within::<_, _, 1, { i64::MAX }>")]
    parser_version: i64,
    #[garde(custom(check_md5))]
    pub md5: String,
    #[garde(custom(check_sha256))]
    sha256: String,
    #[garde(custom(check_mode))]
    mode: String,
    #[serde(deserialize_with = "deserialize_optional_name")]
    declared_ln: Option<LongNoteKind>,
    has_undefined_ln: bool,
    uses_control_flow: bool,
    init_bpm: f64,
    /// Zero when the chart does not say.
    #[garde(range(min = 0.0))]
    total: f64,
    #[serde(deserialize_with = "deserialize_integer")]
    rank: i64,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    play_level: Option<i64>,
    #[serde(deserialize_with = "deserialize_within::<_, _, 0, { i64::MAX }>")]
    playable_notes: i64,
    #[serde(deserialize_with = "deserialize_object")]
    #[garde(dive)]
    notes: PatternNotes,
    #[serde(deserialize_with = "deserialize_list::<_, Object<TempoChange>, { usize::MAX }>")]
    #[garde(custom(check_tempo))]
    tempo: Vec<TempoChange>,
}

/// The notes in columns, ordered by time and then lane.
#[derive(Debug, Deserialize, Serialize)]
struct PatternNotes {
    #[serde(deserialize_with = "deserialize_list::<_, Within<i64, 0, MAX_TIME_US>, MAX_NOTES>")]
    time_us: Vec<i64>,
    #[serde(deserialize_with = "deserialize_list::<_, Lane, MAX_NOTES>")]
    lane: Vec<u8>,
    #[serde(deserialize_with = "deserialize_list::<_, Within<u8, 0, 3>, MAX_NOTES>")]
    kind: Vec<u8>,
    /// The place in measures.
    #[serde(deserialize_with = "deserialize_list::<_, f64, MAX_NOTES>")]
    section: Vec<f64>,
}

/// Which charts to look at again.
#[derive(Debug, Deserialize, Validate)]
pub struct PatternBatch {
    #[serde(default = "default_batch", deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = 200))]
    limit: u32,
    /// The last chart of the batch before.
    #[serde(default)]
    #[garde(inner(custom(check_md5)))]
    after: Option<String>,
}

/// An upload with the hash that tells whether anything has changed.
pub struct PreparedPattern {
    upload: PatternUpload,
    content_hash: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternOutcome {
    Created,
    Replaced,
    Unchanged,
}

#[derive(Debug, Serialize)]
pub struct StoredPattern {
    md5: String,
    pub outcome: PatternOutcome,
    parser_version: i64,
    features_version: i64,
    features_recomputed: bool,
    note_count: usize,
}

/// How many charts of the difficulty tables have a layout.
#[derive(Debug, Serialize)]
pub struct PatternCoverage {
    tables: Vec<TableCoverage>,
    patterns_total: i64,
    stale_features: i64,
    analysis_version: i64,
}

#[derive(Debug, Serialize)]
struct TableCoverage {
    table_id: String,
    name: String,
    table_md5s: usize,
    covered: usize,
    missing: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RepeatedPatterns {
    analysis_version: i64,
    examined: usize,
    recomputed: usize,
    /// The charts whose layout cannot be read.
    skipped: Vec<String>,
    /// Where the next batch begins, or nothing after the last one.
    next_after: Option<String>,
    remaining: i64,
}

/// What is known about the notes of a chart.
#[derive(Clone, Debug)]
pub struct StoredFeatures {
    /// The features as they were stored, which can be those of an older version.
    pub features: Value,
    /// Whether an older version of the analysis found them.
    pub is_stale: bool,
}

struct Meta {
    parser_version: i32,
    content_hash: String,
    features_version: i32,
}

#[derive(FromRow)]
struct FeatureRow {
    md5: String,
    features: Option<String>,
    features_version: i32,
}

/// What has to be worked out before a layout is stored.
struct Prepared {
    document: Compressed,
    features: String,
}

impl Validate for PatternNotes {
    type Context = ();

    fn validate_into(&self, (): &(), parent: &mut dyn FnMut() -> Path, report: &mut Report) {
        let Self {
            time_us,
            lane,
            kind,
            section,
        } = self;
        let others = [("lane", lane.len()), ("kind", kind.len()), ("section", section.len())];
        let before = report.iter().count();
        check_lengths(time_us.len(), &others, parent, report);
        if report.iter().count() > before {
            return;
        }
        let mut refuse = |column: &'static str, place: usize| {
            report.append(parent().join(column).join(place), Reason::InvalidValue.into());
        };
        if let Some(place) = section.iter().position(|section| *section < 0.0) {
            return refuse("section", place);
        }
        let places: Vec<_> = time_us.iter().zip(lane).collect();
        if let Some(place) = places.windows(2).position(|pair| pair[0] > pair[1]) {
            refuse("time_us", place + 1);
        }
    }
}

fn check_format(format: &str, (): &()) -> garde::Result {
    require(format == FORMAT)
}

fn check_mode(mode: &str, (): &()) -> garde::Result {
    require(mode == MODE)
}

pub fn check_md5(md5: &str, (): &()) -> garde::Result {
    require(ChartHashes::of(md5).md5.is_some())
}

fn check_tempo(tempo: &[TempoChange], (): &()) -> garde::Result {
    require(tempo.is_sorted_by_key(|change| change.t_us))
}

impl PatternUpload {
    pub fn hashes(&self) -> ChartHashes<'_> {
        ChartHashes {
            md5: Some(&self.md5),
            sha256: Some(&self.sha256),
        }
    }

    /// Takes out what the analysis looks at.
    pub fn chart_pattern(&self) -> ChartPattern {
        ChartPattern {
            md5: self.md5.clone(),
            sha256: self.sha256.clone(),
            declared_ln: self.declared_ln,
            init_bpm: self.init_bpm,
            notes: ChartNotes {
                time_us: self.notes.time_us.clone(),
                lane: self.notes.lane.clone(),
                kind: self.notes.kind.clone(),
            },
            tempo: self.tempo.iter().copied().map(Into::into).collect(),
        }
    }

    fn features(&self) -> Result<String> {
        write_features(&compute_chart_features(&self.chart_pattern()))
    }
}

fn write_features(features: &ChartFeatures) -> Result<String> {
    to_json(features).map_err(|error| RbmsError::internal(error.to_string()))
}

impl PreparedPattern {
    /// Reads and checks a layout. A large one takes many milliseconds.
    pub fn read(body: &[u8]) -> Result<Self> {
        let upload: PatternUpload = parse(body)?;
        let content_hash = hash(&upload).map_err(|error| RbmsError::internal(error.to_string()))?;
        Ok(Self { upload, content_hash })
    }

    pub fn upload(&self) -> &PatternUpload {
        &self.upload
    }

    fn is_known(&self, meta: &Meta) -> bool {
        i64::from(meta.parser_version) == self.upload.parser_version && meta.content_hash == self.content_hash
    }

    fn prepare(&self) -> Result<Prepared> {
        Ok(Prepared {
            document: compress(&self.upload).map_err(|error| RbmsError::internal(error.to_string()))?,
            features: self.upload.features()?,
        })
    }
}

/// Reads a stored layout. One that cannot be read counts as missing.
pub fn read_pattern(data: &[u8]) -> Option<ChartPattern> {
    serde_json::from_slice(&decompress(data).ok()?).ok()
}

fn has_tag_shares(features: &Value) -> bool {
    let tags = features["tags"].as_object();
    tags.is_some_and(|tags| tags.values().all(|share| share["ratio"].is_number()))
}

/// Adds a condition to a query: at least one of these tags has at least this share of the judged notes of the chart, whose MD5 is in the
/// column.
pub fn push_tag_condition(query: &mut QueryBuilder<MySql>, column: &'static str, tags: &[PatternTag], min_ratio: f64) {
    query
        .push(column)
        .push(" IN (SELECT pattern.md5 FROM rbms_chart_pattern pattern WHERE ");
    for (place, tag) in tags.iter().enumerate() {
        query.push(if place == 0 {
            "JSON_EXTRACT(pattern.features, "
        } else {
            " OR JSON_EXTRACT(pattern.features, "
        });
        query.push_bind(format!("$.tags.{}.ratio", <&str>::from(tag)));
        query.push(") >= ").push_bind(min_ratio);
    }
    query.push(")");
}

impl FeatureRow {
    fn read(self) -> (String, StoredFeatures) {
        let features = self.features.as_deref().map(serde_json::from_str);
        let features: Value = features.and_then(Result::ok).unwrap_or_default();
        let is_current = i64::from(self.features_version) == ANALYSIS_VERSION && features["analysis_version"] == ANALYSIS_VERSION;
        let stored = StoredFeatures {
            features,
            is_stale: !is_current,
        };
        (self.md5, stored)
    }
}

#[allow(dead_code, reason = "bundles S11 and S12 use this")]
impl StoredFeatures {
    /// The share that every tag has in the judged notes.
    pub fn tag_shares(&self) -> Record<String, f64> {
        let tags = self.features["tags"].as_object().into_iter().flatten();
        tags.filter_map(|(tag, share)| Some((tag.clone(), share["ratio"].as_f64()?)))
            .collect()
    }
}

impl Rbms {
    /// Stores the layout of a chart. One that has not changed is left alone, except for features of an older version.
    pub async fn store_pattern(&self, pattern: PreparedPattern, account_id: Option<&str>) -> Result<StoredPattern> {
        let answer = |outcome, features_recomputed, upload: &PatternUpload| StoredPattern {
            md5: upload.md5.clone(),
            outcome,
            parser_version: upload.parser_version,
            features_version: ANALYSIS_VERSION,
            features_recomputed,
            note_count: upload.notes.time_us.len(),
        };
        let meta = self.pattern_meta(&pattern.upload.md5).await?;
        if let Some(meta) = meta.as_ref().filter(|meta| pattern.is_known(meta)) {
            let is_stale = i64::from(meta.features_version) < ANALYSIS_VERSION;
            let md5 = pattern.upload.md5.clone();
            let stored = answer(PatternOutcome::Unchanged, is_stale, &pattern.upload);
            if is_stale {
                let features = heavy::run(Domain::Rbms, Turn::Shared, move || pattern.upload.features()).await??;
                self.update_features(&md5, &features).await?;
            }
            return Ok(stored);
        }
        let prepare = move || (pattern.prepare(), pattern);
        let (prepared, pattern) = heavy::run(Domain::Rbms, Turn::Shared, prepare).await?;
        let prepared = prepared?;
        if meta.is_none() {
            if self.insert_pattern(&pattern, &prepared, account_id).await? {
                return Ok(answer(PatternOutcome::Created, true, &pattern.upload));
            }
            // Somebody else was faster, mostly with the same layout.
            let meta = self.pattern_meta(&pattern.upload.md5).await?;
            if let Some(meta) = meta.filter(|meta| pattern.is_known(meta)) {
                let is_stale = i64::from(meta.features_version) < ANALYSIS_VERSION;
                if is_stale {
                    self.update_features(&pattern.upload.md5, &prepared.features).await?;
                }
                return Ok(answer(PatternOutcome::Unchanged, is_stale, &pattern.upload));
            }
        }
        self.replace_pattern(&pattern, &prepared, account_id).await?;
        Ok(answer(PatternOutcome::Replaced, true, &pattern.upload))
    }

    async fn pattern_meta(&self, md5: &str) -> Result<Option<Meta>> {
        let meta = sqlx::query_as!(
            Meta,
            "SELECT parser_version, content_hash, features_version FROM rbms_chart_pattern WHERE md5 = ?",
            md5
        );
        Ok(meta.fetch_optional(&self.services.database).await?)
    }

    /// Tells whether the layout is stored now, and was not before.
    async fn insert_pattern(&self, pattern: &PreparedPattern, prepared: &Prepared, account_id: Option<&str>) -> Result<bool> {
        let PatternUpload {
            md5,
            sha256,
            mode,
            version,
            parser_version,
            playable_notes,
            notes,
            ..
        } = &pattern.upload;
        let inserted = retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_chart_pattern
                     (md5, sha256, mode, format_version, parser_version, playable_notes, note_count, content_hash, byte_size, data,
                      features, features_version, uploaded_by_account_id, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                md5,
                sha256,
                mode,
                version,
                parser_version,
                playable_notes,
                count(notes.time_us.len()),
                pattern.content_hash,
                count(prepared.document.text_size),
                prepared.document.data,
                prepared.features,
                ANALYSIS_VERSION,
                account_id,
                Timestamp::now().millis()
            )
            .execute(&self.services.database)
            .await
        });
        match inserted.await {
            Ok(_) => Ok(true),
            Err(error) if is_duplicate(&error) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    async fn replace_pattern(&self, pattern: &PreparedPattern, prepared: &Prepared, account_id: Option<&str>) -> Result<()> {
        let PatternUpload {
            md5,
            sha256,
            mode,
            version,
            parser_version,
            playable_notes,
            notes,
            ..
        } = &pattern.upload;
        retry_locked(async || {
            sqlx::query!(
                "UPDATE rbms_chart_pattern
                 SET sha256 = ?, mode = ?, format_version = ?, parser_version = ?, playable_notes = ?, note_count = ?, content_hash = ?,
                     byte_size = ?, data = ?, features = ?, features_version = ?, uploaded_by_account_id = ?, updated_at = ?
                 WHERE md5 = ?",
                sha256,
                mode,
                version,
                parser_version,
                playable_notes,
                count(notes.time_us.len()),
                pattern.content_hash,
                count(prepared.document.text_size),
                prepared.document.data,
                prepared.features,
                ANALYSIS_VERSION,
                account_id,
                Timestamp::now().millis(),
                md5
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(())
    }

    async fn update_features(&self, md5: &str, features: &str) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "UPDATE rbms_chart_pattern SET features = ?, features_version = ?, updated_at = ? WHERE md5 = ?",
                features,
                ANALYSIS_VERSION,
                Timestamp::now().millis(),
                md5
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(())
    }

    /// The compressed layout of a chart, for the analysis alone.
    pub(super) async fn pattern_data(&self, md5: &str) -> sqlx::Result<Option<Vec<u8>>> {
        sqlx::query_scalar!("SELECT data FROM rbms_chart_pattern WHERE md5 = ?", md5)
            .fetch_optional(&self.services.database)
            .await
    }

    /// Works out the features of a chart from its stored layout, or nothing if that cannot be read.
    async fn repeat_features(&self, md5: &str, data: Vec<u8>) -> Result<Option<String>> {
        let compute = move || read_pattern(&data).map(|chart| write_features(&compute_chart_features(&chart)));
        let Some(features) = heavy::run(Domain::Rbms, Turn::Shared, compute).await? else {
            return Ok(None);
        };
        let features = features?;
        self.update_features(md5, &features).await?;
        Ok(Some(features))
    }

    /// The features of charts by their MD5. Charts without a layout are missing. Only a few of those of an older version are worked out
    /// again, the first ones first, and the others are as they were.
    #[allow(dead_code, reason = "bundles S11 and S12 use this")]
    pub async fn chart_features(&self, md5s: &[&str]) -> Result<HashMap<String, StoredFeatures>> {
        let mut rows: Vec<FeatureRow> = Vec::new();
        for part in md5s.chunks(LOOKUP_SIZE) {
            let mut query: QueryBuilder<MySql> =
                QueryBuilder::new("SELECT md5, CAST(features AS CHAR) AS features, features_version FROM rbms_chart_pattern WHERE md5");
            push_list(&mut query, part.iter().copied());
            rows.extend(query.build_query_as::<FeatureRow>().fetch_all(&self.services.database).await?);
        }
        if rows.is_empty() {
            return Ok(HashMap::new());
        }
        let read = move || rows.into_iter().map(FeatureRow::read).collect::<HashMap<_, _>>();
        let mut found = heavy::run(Domain::Rbms, Turn::Shared, read).await?;
        let mut repeated = 0;
        let mut all = HashMap::new();
        for md5 in md5s {
            let Some((md5, mut stored)) = found.remove_entry(*md5) else {
                continue;
            };
            if stored.is_stale && repeated < MAX_REPEATED {
                repeated += 1;
                if let Some(data) = self.pattern_data(&md5).await?
                    && let Some(text) = self.repeat_features(&md5, data).await?
                {
                    stored.features = serde_json::from_str(&text).map_err(|error| RbmsError::internal(error.to_string()))?;
                    stored.is_stale = false;
                }
            }
            if !stored.is_stale || has_tag_shares(&stored.features) {
                all.insert(md5, stored);
            }
        }
        Ok(all)
    }

    /// Counts the charts of the difficulty table that comes with the server which have a layout.
    pub async fn pattern_coverage(&self) -> Result<PatternCoverage> {
        let table = self.bundled_table()?;
        let mut known = HashSet::new();
        let md5s = table.entries.iter().map(|entry| entry.md5.as_str());
        let md5s: Vec<&str> = md5s.filter(|md5| known.insert(*md5)).collect();
        let mut present: HashSet<String> = HashSet::new();
        for part in md5s.chunks(LOOKUP_SIZE) {
            let mut query: QueryBuilder<MySql> = QueryBuilder::new("SELECT md5 FROM rbms_chart_pattern WHERE md5");
            push_list(&mut query, part.iter().copied());
            let found: Vec<String> = query.build_query_scalar().fetch_all(&self.services.database).await?;
            present.extend(found);
        }
        let missing = md5s.iter().filter(|md5| !present.contains(**md5)).map(|md5| (*md5).to_owned());
        let patterns_total = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_chart_pattern");
        Ok(PatternCoverage {
            tables: vec![TableCoverage {
                table_id: table.id.clone(),
                name: table.name.clone(),
                table_md5s: md5s.len(),
                covered: present.len(),
                missing: missing.collect(),
            }],
            patterns_total: patterns_total.fetch_one(&self.services.database).await?,
            stale_features: self.stale_patterns().await?,
            analysis_version: ANALYSIS_VERSION,
        })
    }

    async fn stale_patterns(&self) -> Result<i64> {
        let stale = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM rbms_chart_pattern WHERE features_version < ?",
            ANALYSIS_VERSION
        );
        Ok(stale.fetch_one(&self.services.database).await?)
    }

    /// Works out the features of the next charts whose version is an older one, one after another. A chart that cannot be read stays as it
    /// was.
    pub async fn repeat_patterns(&self, batch: &PatternBatch) -> Result<RepeatedPatterns> {
        let md5s = sqlx::query_scalar!(
            "SELECT md5 FROM rbms_chart_pattern WHERE features_version < ? AND (? IS NULL OR md5 > ?) ORDER BY md5 LIMIT ?",
            ANALYSIS_VERSION,
            batch.after,
            batch.after,
            batch.limit
        );
        let md5s = md5s.fetch_all(&self.services.database).await?;
        let mut skipped = Vec::new();
        for md5 in &md5s {
            let is_repeated = match self.pattern_data(md5).await? {
                Some(data) => match self.repeat_features(md5, data).await {
                    Ok(features) => features.is_some(),
                    Err(error) => {
                        tracing::warn!(?error, md5, "the features of a chart could not be stored");
                        false
                    }
                },
                None => false,
            };
            if !is_repeated {
                skipped.push(md5.clone());
            }
        }
        let is_full = md5s.len() == batch.limit as usize;
        Ok(RepeatedPatterns {
            analysis_version: ANALYSIS_VERSION,
            examined: md5s.len(),
            recomputed: md5s.len() - skipped.len(),
            skipped,
            next_after: md5s.last().filter(|_| is_full).cloned(),
            remaining: self.stale_patterns().await?,
        })
    }
}

/// How many there are, for a column.
pub fn count(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}
