//! What a player has reached, and how much they play.

use serde::Serialize;
use sqlx::FromRow;

use super::{
    FIRST_CLEAR,
    play_days::{MONTH, PlayDay, Window, total_millis, total_plays},
};
use crate::{
    rbms::{Rbms, error::Result, score::play::Lamp},
    time::Timestamp,
};

const SELECT_LAMPS: &str = concat!(
    "SELECT best.clear, best.assist_grade, best.scratch_auto, COUNT(*) AS charts FROM rbms_chart_best best WHERE best.account_id = ? AND ",
    is_better_result!("rbms_chart_best", "best", "chart_sha256"),
    " GROUP BY best.clear, best.assist_grade, best.scratch_auto"
);

#[derive(Debug, Serialize)]
pub struct PlayerStats {
    total_plays: i64,
    cleared: i64,
    lamps: Vec<LampCount>,
    /// On how many charts the best result was played with an automatic turntable.
    scratch_auto_charts: i64,
}

/// On how many charts somebody has a lamp. Those with assistance also differ by how hard the gauge was.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct LampCount {
    pub clear: Lamp,
    pub assist_grade: i8,
    pub count: i64,
}

#[derive(Debug, Serialize)]
pub struct PlayDays {
    days: Vec<PlayDay>,
    total_plays: i64,
    #[serde(rename = "total_ms")]
    total_millis: i64,
}

#[derive(FromRow)]
struct LampRow {
    clear: i8,
    assist_grade: i8,
    scratch_auto: bool,
    charts: i64,
}

impl PlayerStats {
    fn new(total_plays: i64, rows: &[LampRow]) -> Self {
        let count = |is_counted: fn(&LampRow) -> bool| rows.iter().filter(|row| is_counted(row)).map(|row| row.charts).sum();
        let mut lamps: Vec<LampCount> = Vec::new();
        for row in rows {
            let clear = Lamp::from_id(row.clear);
            match lamps
                .iter_mut()
                .find(|lamp| (lamp.clear, lamp.assist_grade) == (clear, row.assist_grade))
            {
                Some(lamp) => lamp.count += row.charts,
                None => lamps.push(LampCount {
                    clear,
                    assist_grade: row.assist_grade,
                    count: row.charts,
                }),
            }
        }
        Self {
            total_plays,
            cleared: count(|row| row.clear >= FIRST_CLEAR.id()),
            lamps,
            scratch_auto_charts: count(|row| row.scratch_auto),
        }
    }
}

impl Rbms {
    pub async fn player_stats(&self, account_id: &str) -> Result<PlayerStats> {
        let lamps = sqlx::query_as(SELECT_LAMPS).bind(account_id);
        let (runs, lamps) = tokio::try_join!(self.count_runs(account_id), lamps.fetch_all(&self.services.database))?;
        Ok(PlayerStats::new(runs, &lamps))
    }

    pub async fn player_play_days(&self, account_id: &str, now: Timestamp) -> Result<PlayDays> {
        let window = Window::until(now, MONTH);
        let days = window.summarize(&self.runs_in(account_id, window).await?);
        Ok(PlayDays {
            total_plays: total_plays(&days),
            total_millis: total_millis(&days),
            days,
        })
    }
}
