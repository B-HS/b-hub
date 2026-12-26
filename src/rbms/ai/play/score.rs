use sqlx::FromRow;

use crate::rbms::{
    Rbms,
    error::{Code, RbmsError, Result},
};

/// A play of a player as its score tells of it, with the title of the chart.
#[derive(Clone, Debug, FromRow)]
#[cfg_attr(test, derive(serde::Deserialize), serde(rename_all = "camelCase"))]
pub struct PlayScore {
    pub score_id: String,
    pub played_at: i64,
    pub chart_sha256: String,
    pub chart_md5: Option<String>,
    pub title: String,
    pub artist: String,
    pub clear: i8,
    pub ex_score: i32,
    pub max_ex_score: i64,
    pub minbp: i32,
    pub random: String,
    pub gauge: i8,
    pub scratch_auto: bool,
    pub pgreat: i32,
    pub great: i32,
    pub good: i32,
    pub bad: i32,
    pub poor: i32,
}

impl Rbms {
    /// Finds a play of a player. That of somebody else is as missing as one that never was.
    pub(super) async fn play_score(&self, account_id: &str, score_id: &str) -> Result<PlayScore> {
        let score = sqlx::query_as!(
            PlayScore,
            r#"SELECT score.id AS score_id, score.played_at, score.chart_sha256, COALESCE(score.chart_md5, chart.md5) AS chart_md5,
                      COALESCE(chart.title, '') AS "title!", COALESCE(chart.artist, '') AS "artist!", score.clear, score.ex_score,
                      CAST(CASE WHEN score.max_ex_score > 0 THEN score.max_ex_score ELSE score.notes * 2 END AS SIGNED) AS "max_ex_score!: i64",
                      score.minbp, score.random, score.gauge, score.scratch_auto AS "scratch_auto: bool", score.pgreat, score.great,
                      score.good, score.bad, score.poor
               FROM rbms_score score LEFT JOIN rbms_chart chart ON chart.sha256 = score.chart_sha256
               WHERE score.id = ? AND score.account_id = ?"#,
            score_id,
            account_id
        );
        score
            .fetch_optional(&self.services.database)
            .await?
            .ok_or_else(|| RbmsError::from(Code::IrScoreNotFound).with_field("score_id"))
    }
}
