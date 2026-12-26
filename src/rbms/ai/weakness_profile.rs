//! The weaknesses of a player in the last 90 days, which are kept until the plays that they come from change. No AI is asked for them.

use std::cmp::Ordering;

use chrono::{NaiveTime, TimeDelta};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    domain::Domain,
    error::retry_locked,
    heavy::{self, Lane},
    javascript::json,
    rbms::{
        Rbms,
        analysis::{
            constants::{ANALYSIS_VERSION, PLAY_ANALYSIS_VERSION},
            record::Record,
            sample::Evidence,
            to_json,
            weakness_key::WeaknessKind,
            weakness_profile::{
                Measurement, PROFILE_VERSION, ProfileCell, ProfilePlay, ProfileWindow, SampleLevel, WeaknessProfile,
                compute_weakness_profile, measure_profile_keys,
            },
        },
        error::{RbmsError, Result},
        room::ListPlace,
        trace::{AnalyzedPlay, AnalyzedPlays, PlaysFingerprint, pattern::count},
    },
    time::Timestamp,
};

/// Names the only window that profiles are kept for.
const WINDOW_KEY: &str = "recent90";
const WINDOW_DAYS: i64 = 90;
/// The plays of so many days are compared with the older ones.
const RECENT_DAYS: i64 = 30;
/// Only the latest plays of a window count.
const MAX_PLAYS: u32 = 300;
const DAY_MS: i64 = 86_400_000;
/// How many tags with a strong timing, and how many that come before mistakes, the AI is told of.
const DIGEST_TIMING_TOP: usize = 3;
const DIGEST_CONTEXT_TOP: usize = 3;

/// A profile and what it was made from, for whoever has to name it later.
#[derive(Debug)]
pub struct CurrentProfile {
    pub profile: WeaknessProfile,
    pub fingerprint: String,
    pub computed_at: i64,
}

impl From<AnalyzedPlay> for ProfilePlay {
    fn from(AnalyzedPlay { play, summary }: AnalyzedPlay) -> Self {
        Self {
            chart_sha256: play.chart_sha256,
            played_at: play.played_at,
            is_training: play.is_training,
            summary,
        }
    }
}

/// The start of the day in UTC that was so many days ago.
fn day_before(now: Timestamp, days: i64) -> Timestamp {
    let today = now.utc().date_naive().and_time(NaiveTime::MIN).and_utc();
    Timestamp::from(today) - TimeDelta::days(days)
}

/// The start of the window, which holds whole days.
pub(super) fn window_start(now: Timestamp) -> Timestamp {
    day_before(now, WINDOW_DAYS)
}

/// Names what a profile is made from. A new play, a new analysis, another day, or another training chart changes it.
pub(super) fn fingerprint_of(plays: &PlaysFingerprint, since: Timestamp) -> String {
    let parts = json!([
        PROFILE_VERSION,
        { "play": PLAY_ANALYSIS_VERSION, "pattern": ANALYSIS_VERSION },
        since.utc().date_naive().to_string(),
        plays.analyses,
        plays.latest_computed_at,
        plays.latest_played_at,
        plays.training_charts,
    ]);
    hex::encode(Sha256::digest(json::to_string(&parts)))
}

/// Works something out from plays, which lose their memory when that is done, whoever still waits. Their place comes with the result.
async fn from_plays<T: Send + 'static>(
    found: AnalyzedPlays,
    window: ProfileWindow,
    work: impl FnOnce(&[ProfilePlay], &ProfileWindow) -> T + Send + 'static,
) -> Result<(T, Option<ListPlace>)> {
    let work = move || {
        let AnalyzedPlays { plays, place, .. } = found;
        let plays: Vec<ProfilePlay> = plays.into_iter().map(Into::into).collect();
        let result = work(&plays, &window);
        drop(plays);
        (result, place)
    };
    Ok(heavy::run(Domain::Rbms, Lane::Shared, work).await?)
}

impl Rbms {
    pub async fn weakness_profile(&self, account_id: &str) -> Result<CurrentProfile> {
        self.weakness_profile_at(account_id, Timestamp::now()).await
    }

    pub(super) async fn weakness_profile_at(&self, account_id: &str, now: Timestamp) -> Result<CurrentProfile> {
        let since = window_start(now);
        let fingerprint = self.profile_fingerprint(account_id, since).await?;
        if let Some(stored) = self.stored_profile(account_id, &fingerprint).await? {
            return Ok(stored);
        }
        let place = self.room.plays(account_id).await?;
        // Whoever had the turn before may have made it by now. This also names the plays before they are read, so that one that comes in
        // the meantime is not taken for one that was counted.
        let mut fingerprint = self.profile_fingerprint(account_id, since).await?;
        if let Some(stored) = self.stored_profile(account_id, &fingerprint).await? {
            return Ok(stored);
        }
        let found = self.plays_since_in(place, account_id, since.millis(), MAX_PLAYS).await?;
        if found.repeated > 0 {
            fingerprint = self.profile_fingerprint(account_id, since).await?;
        }
        let stale = found.stale;
        let window = ProfileWindow {
            from_ms: since.millis(),
            to_ms: now.millis(),
            recent_from_ms: day_before(now, RECENT_DAYS).millis(),
            days: WINDOW_DAYS,
            stale: count(stale + found.oversized),
        };
        let compute = |plays: &[ProfilePlay], window: &ProfileWindow| {
            let profile = compute_weakness_profile(plays, window);
            to_json(&profile).map(|text| (profile, text))
        };
        // The next one of the account finds what this one stores, so the place is kept until then.
        let (computed, _place) = from_plays(found, window, compute).await?;
        let (profile, text) = computed.map_err(|error| RbmsError::internal(error.to_string()))?;
        let current = CurrentProfile {
            profile,
            fingerprint,
            computed_at: now.millis(),
        };
        // The next read may have more of the plays that are stale. Those that are too large are left out every time.
        if stale == 0 {
            self.save_profile(account_id, &current, &text).await?;
        }
        Ok(current)
    }

    async fn profile_fingerprint(&self, account_id: &str, since: Timestamp) -> Result<String> {
        Ok(fingerprint_of(&self.plays_fingerprint(account_id, since.millis()).await?, since))
    }

    /// The profile that was kept, as long as it was made from the same. One that cannot be read counts as missing.
    async fn stored_profile(&self, account_id: &str, fingerprint: &str) -> Result<Option<CurrentProfile>> {
        let stored = sqlx::query!(
            r#"SELECT CAST(data AS CHAR) AS "data!: String", computed_at FROM rbms_play_profile
               WHERE account_id = ? AND window_key = ? AND profile_version = ? AND fingerprint = ?"#,
            account_id,
            WINDOW_KEY,
            PROFILE_VERSION,
            fingerprint
        );
        let Some(stored) = stored.fetch_optional(&self.services.database).await? else {
            return Ok(None);
        };
        Ok(serde_json::from_str(&stored.data).ok().map(|profile| CurrentProfile {
            profile,
            fingerprint: fingerprint.to_owned(),
            computed_at: stored.computed_at,
        }))
    }

    async fn save_profile(&self, account_id: &str, current: &CurrentProfile, text: &str) -> Result<()> {
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_play_profile (account_id, window_key, profile_version, fingerprint, data, computed_at)
                 VALUES (?, ?, ?, ?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE profile_version = new.profile_version, fingerprint = new.fingerprint, data = new.data,
                     computed_at = new.computed_at",
                account_id,
                WINDOW_KEY,
                PROFILE_VERSION,
                current.fingerprint,
                text,
                current.computed_at
            )
            .execute(&self.services.database)
            .await
        })
        .await?;
        Ok(())
    }

    /// Measures some of the keys of a profile in the plays since then, in milliseconds. One without enough plays has no value.
    pub async fn measure_weaknesses(&self, account_id: &str, since: i64, keys: &[&str]) -> Result<Record<String, Option<Measurement>>> {
        self.measure_weaknesses_at(account_id, since, keys, Timestamp::now()).await
    }

    pub(super) async fn measure_weaknesses_at(
        &self,
        account_id: &str,
        since: i64,
        keys: &[&str],
        now: Timestamp,
    ) -> Result<Record<String, Option<Measurement>>> {
        let found = self.plays_since(account_id, since, MAX_PLAYS).await?;
        let begun_days = -since.saturating_sub(now.millis()).div_euclid(DAY_MS);
        let window = ProfileWindow {
            from_ms: since,
            to_ms: now.millis(),
            recent_from_ms: since,
            days: begun_days.max(1),
            stale: count(found.stale + found.oversized),
        };
        let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
        let measure = move |plays: &[ProfilePlay], window: &ProfileWindow| {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            measure_profile_keys(plays, window, &keys)
        };
        Ok(from_plays(found, window, measure).await?.0)
    }
}

fn descending(left: f64, right: f64) -> Ordering {
    right.partial_cmp(&left).unwrap_or(Ordering::Equal)
}

/// What the AI is told of a profile.
#[allow(clippy::unnecessary_wraps, reason = "other bundles call it like this")]
pub fn profile_digest(profile: &WeaknessProfile) -> Result<Value> {
    let cells_of = |kinds: &'static [WeaknessKind]| profile.cells.iter().filter(move |cell| kinds.contains(&cell.kind));
    let tags_with = |evidence: Evidence| -> Vec<_> {
        let cells = cells_of(&[WeaknessKind::Tag]).filter(|cell| cell.evidence == evidence);
        cells.flat_map(|cell| cell.key.tags()).collect()
    };
    let WeaknessProfile { window, density, .. } = profile;
    let sustained = density.sustained_minus_burst;

    let known = profile
        .weaknesses
        .iter()
        .filter(|item| item.sample_level != SampleLevel::Insufficient);
    let weaknesses = known.map(|item| {
        json!({
            "key": item.key,
            "kind": item.kind,
            "value": item.value,
            "unit": item.unit,
            "evidence": item.evidence,
            "sample_level": item.sample_level,
            "notes": item.notes,
            "charts": item.charts,
            "trend_delta": item.trend_delta,
        })
    });
    let strengths = profile
        .strengths
        .iter()
        .map(|item| json!({ "key": item.key, "kind": item.kind, "value": item.value, "unit": item.unit, "evidence": item.evidence }));

    let mut timing: Vec<&ProfileCell> = cells_of(&[WeaknessKind::Timing])
        .filter(|cell| cell.evidence == Evidence::Strong)
        .collect();
    let size = |cell: &ProfileCell| cell.value.unwrap_or_default().abs();
    timing.sort_by(|left, right| descending(size(left), size(right)));
    let timing = timing.into_iter().take(DIGEST_TIMING_TOP).map(|cell| {
        json!({
            "key": cell.key,
            "deviation_ms": cell.value,
            "mean_ms": cell.timing.map(|timing| timing.mean_ms),
            "sd_ms": cell.timing.map(|timing| timing.sd_ms),
            "fast_share": cell.timing.map(|timing| timing.fast_share),
            "notes": cell.notes,
        })
    });

    let mut context: Vec<&ProfileCell> = cells_of(&[WeaknessKind::BpContext, WeaknessKind::GaugeContext])
        .filter(|cell| cell.evidence != Evidence::Insufficient)
        .collect();
    context.sort_by(|left, right| {
        let is_weak = |cell: &ProfileCell| cell.evidence != Evidence::Strong;
        let by_value = descending(left.value.unwrap_or_default(), right.value.unwrap_or_default());
        is_weak(left).cmp(&is_weak(right)).then(by_value)
    });
    let context = context
        .into_iter()
        .take(DIGEST_CONTEXT_TOP)
        .map(|cell| json!({ "key": cell.key, "lift": cell.value, "notes": cell.notes, "evidence": cell.evidence }));

    let hands = cells_of(&[WeaknessKind::Hand]).map(|cell| {
        json!({
            "key": cell.key,
            "ex_residual": cell.value,
            "bp_rate": cell.bp_rate,
            "mean_ms": cell.timing.map(|timing| timing.mean_ms),
            "evidence": cell.evidence,
        })
    });

    Ok(json!({
        "window": { "key": "profile.window", "plays": window.plays, "charts": window.charts, "days": window.days },
        "density": {
            "key": "density:limit",
            "comfort_nps": density.comfort_nps,
            "limit_nps_ex": density.limit_nps_ex,
            "limit_nps_bp": density.limit_nps_bp,
            "max_seen_nps": density.max_seen_nps,
            "peak_seen_2s": density.peak_seen_2s,
            "evidence": density.evidence,
        },
        "sustained_minus_burst": {
            "key": "density:sustained",
            "value": sustained.value,
            "evidence": sustained.evidence,
            "sample_level": sustained.sample_level,
        },
        "weaknesses": weaknesses.collect::<Value>(),
        "strengths": strengths.collect::<Value>(),
        "timing": timing.collect::<Value>(),
        "context": context.collect::<Value>(),
        "uncertain_tags": tags_with(Evidence::Uncertain),
        "insufficient_tags": tags_with(Evidence::Insufficient),
        "hands": hands.collect::<Value>(),
        "notice": profile.notice,
    }))
}
