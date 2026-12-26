//! How much somebody played on each of the last days. A day begins at midnight in Korea.

use std::iter::once;

use chrono::{DateTime, Datelike};
use serde::Serialize;

use crate::{
    rbms::{Rbms, error::Result},
    time::Timestamp,
};

const MINUTE_MILLIS: i64 = 60_000;
const DAY_MILLIS: i64 = 86_400_000;
/// Korea has had no daylight saving time since 1988.
const KOREA_OFFSET_MILLIS: i64 = 9 * 3_600_000;
/// Runs that end no further apart than this belong together, and the later one took this long.
const MAX_GAP_MILLIS: i64 = 10 * MINUTE_MILLIS;
/// How long any other run took. The server is not told.
const DEFAULT_PLAY_MILLIS: i64 = 2 * MINUTE_MILLIS;
/// How many days the page of a player shows.
pub const MONTH: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlayDay {
    /// Such as `2026-01-31`.
    date: String,
    pub plays: i64,
    #[serde(rename = "play_ms")]
    pub play_millis: i64,
}

/// The last days, of which the last one is today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    today: i64,
    days: usize,
}

/// When somebody's runs in a window ended, in their order.
#[derive(Debug, Default)]
pub struct Runs {
    pub ends: Vec<i64>,
    /// When the last run before the window ended.
    pub previous_end: Option<i64>,
}

fn millis(days: usize) -> i64 {
    i64::try_from(days).unwrap_or(i64::MAX).saturating_mul(DAY_MILLIS)
}

impl Window {
    pub fn until(now: Timestamp, days: usize) -> Self {
        let today = (now.millis() + KOREA_OFFSET_MILLIS).div_euclid(DAY_MILLIS) * DAY_MILLIS - KOREA_OFFSET_MILLIS;
        Self { today, days }
    }

    /// The first instant of the window and the first one after it.
    pub fn range(self) -> (i64, i64) {
        let end = self.today + DAY_MILLIS;
        (end - millis(self.days), end)
    }

    /// Counts the runs of each day, and estimates how long they took from how far apart they ended.
    pub fn summarize(self, runs: &Runs) -> Vec<PlayDay> {
        let (from, _) = self.range();
        let day = |index| PlayDay {
            date: date_of(from + millis(index)),
            plays: 0,
            play_millis: 0,
        };
        let mut days: Vec<_> = (0..self.days).map(day).collect();
        let previous = once(runs.previous_end).chain(runs.ends.iter().copied().map(Some));
        for (end, previous) in runs.ends.iter().zip(previous) {
            let gap = previous.map(|previous| end - previous).filter(|gap| *gap <= MAX_GAP_MILLIS);
            let index = usize::try_from((end - from).div_euclid(DAY_MILLIS)).ok();
            if let Some(day) = index.and_then(|index| days.get_mut(index)) {
                day.plays += 1;
                day.play_millis += gap.unwrap_or(DEFAULT_PLAY_MILLIS);
            }
        }
        days
    }

    /// The days of this week until today. Weeks begin on Monday.
    pub fn this_week(self, days: &[PlayDay]) -> &[PlayDay] {
        let today = DateTime::from_timestamp_millis(self.today + KOREA_OFFSET_MILLIS).unwrap_or_default();
        let length = today.weekday().number_from_monday() as usize;
        &days[days.len().saturating_sub(length)..]
    }
}

/// The date in Korea of a day that begins at this instant.
fn date_of(day: i64) -> String {
    let day = DateTime::from_timestamp_millis(day + KOREA_OFFSET_MILLIS).unwrap_or_default();
    day.format("%Y-%m-%d").to_string()
}

/// On how many days in a row until today there was a run. Today is not over, so it does not have to be one of them.
pub fn current_streak(days: &[PlayDay]) -> usize {
    let days = match days {
        [days @ .., today] if today.plays == 0 => days,
        days => days,
    };
    days.iter().rev().take_while(|day| day.plays > 0).count()
}

/// The largest number of days in a row with a run.
pub fn best_streak(days: &[PlayDay]) -> usize {
    days.split(|day| day.plays == 0).map(<[_]>::len).max().unwrap_or_default()
}

pub fn active_days(days: &[PlayDay]) -> usize {
    days.iter().filter(|day| day.plays > 0).count()
}

pub fn total_plays(days: &[PlayDay]) -> i64 {
    days.iter().map(|day| day.plays).sum()
}

pub fn total_millis(days: &[PlayDay]) -> i64 {
    days.iter().map(|day| day.play_millis).sum()
}

impl Rbms {
    /// Finds out when the runs of a player ended, whether they count for the rankings or not.
    pub async fn runs_in(&self, account_id: &str, window: Window) -> Result<Runs> {
        let database = &self.services.database;
        let (from, end) = window.range();
        let ends = sqlx::query_scalar!(
            "SELECT played_at FROM rbms_score WHERE account_id = ? AND played_at >= ? AND played_at < ? ORDER BY played_at",
            account_id,
            from,
            end
        );
        let previous = sqlx::query_scalar!(
            "SELECT played_at FROM rbms_score WHERE account_id = ? AND played_at < ? ORDER BY played_at DESC LIMIT 1",
            account_id,
            from
        );
        let (ends, previous_end) = tokio::try_join!(ends.fetch_all(database), previous.fetch_optional(database))?;
        Ok(Runs { ends, previous_end })
    }
}
