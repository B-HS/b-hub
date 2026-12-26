//! Whom players compare themselves with, and who has overtaken them.

use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap},
};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder};

use super::{
    Account, PlayerProfile, Rbms,
    error::{Code, Result},
    score::input::check_length,
};
use crate::{error::retry_locked, extract::Reason, time::Timestamp};

const MAX_ID_LENGTH: usize = 64;
/// How long ago somebody may have been overtaken.
const OVERTAKE_WINDOW_MILLIS: i64 = 30 * 86_400_000;
const MAX_OVERTAKES: usize = 50;
/// How many of the charts that rivals played last are looked at.
const MAX_CANDIDATES: u32 = 200;

/// The ids of everybody whom a player wants to compare themselves with.
#[derive(Debug, Deserialize, Validate)]
pub struct NewRivals {
    #[garde(length(max = 100), inner(custom(check_id)))]
    pub rivals: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Overtake {
    player: OvertakingPlayer,
    chart: OvertakenChart,
    ex_score: i32,
    your_ex_score: i32,
    scratch_auto: bool,
    /// In milliseconds.
    overtaken_at: i64,
}

#[derive(Debug, Serialize)]
struct OvertakingPlayer {
    id: String,
    name: String,
}

#[derive(Debug, Serialize)]
struct OvertakenChart {
    md5: String,
    sha256: String,
    title: String,
    artist: String,
}

/// A chart that both a player and a rival have ranked runs of, and that the rival has played lately.
struct SharedChart {
    rival_id: String,
    login_id: String,
    name: String,
    chart_sha256: String,
    md5: Option<String>,
    title: String,
    artist: String,
    scratch_auto: bool,
}

#[derive(Clone, Copy, Debug)]
struct Play {
    ex_score: i32,
    played_at: i64,
}

#[derive(FromRow)]
struct RankedPlay {
    account_id: String,
    chart_sha256: String,
    scratch_auto: bool,
    ex_score: i32,
    played_at: i64,
}

/// How a rival went past a player.
#[derive(Debug, PartialEq, Eq)]
struct Passing {
    own_ex_score: i32,
    rival_ex_score: i32,
    at: i64,
}

fn check_id(id: &str, (): &()) -> garde::Result {
    if id.is_empty() {
        return Err(Reason::TooShort.with_limit(1));
    }
    check_length(Some(id), MAX_ID_LENGTH)
}

/// Finds out when a rival went past the best score of a player. Somebody who was ahead before the player got there did not. The scores
/// are the highest ones of all runs, not those of the best results, which are the runs with the best lamps.
fn find_passing(own: &[Play], rival: &[Play]) -> Option<Passing> {
    let best = |plays: &[Play]| plays.iter().map(|play| play.ex_score).max().unwrap_or_default();
    let own_ex_score = best(own);
    let set_at = own
        .iter()
        .filter(|play| play.ex_score == own_ex_score)
        .map(|play| play.played_at)
        .min()?;
    let at = rival
        .iter()
        .filter(|play| play.ex_score > own_ex_score)
        .map(|play| play.played_at)
        .min()?;
    (at > set_at).then(|| Passing {
        own_ex_score,
        rival_ex_score: best(rival),
        at,
    })
}

impl Rbms {
    /// Finds a player by the id that others see. The database takes letters in any case for the same.
    pub async fn find_player(&self, login_id: &str) -> Result<Option<Account>> {
        let account = sqlx::query_as!(
            Account,
            "SELECT id, login_id, name, `rank` FROM rbms_account WHERE login_id = ?",
            login_id
        );
        Ok(account.fetch_optional(&self.services.database).await?)
    }

    pub async fn player(&self, login_id: &str) -> Result<Account> {
        self.find_player(login_id).await?.ok_or_else(|| Code::IrPlayerNotFound.into())
    }

    pub async fn rivals(&self, account_id: &str) -> Result<Vec<PlayerProfile>> {
        let rivals = sqlx::query!(
            r#"SELECT account.id AS "id!", account.login_id AS "login_id!", account.name AS "name!", account.`rank` AS "rank!",
                    (SELECT COUNT(*) FROM rbms_score score WHERE score.account_id = account.id) AS "plays!"
             FROM rbms_rival rival JOIN rbms_account account ON account.id = rival.rival_account_id WHERE rival.account_id = ?"#,
            account_id
        );
        let rivals = rivals.fetch_all(&self.services.database).await?;
        let ids: Vec<_> = rivals.iter().map(|rival| rival.id.as_str()).collect();
        let points = self.rank_points_of(&ids).await?;
        let profiles = rivals.into_iter().map(|rival| {
            let points = points.get(&rival.id).copied().unwrap_or_default();
            let account = Account {
                id: rival.id,
                login_id: rival.login_id,
                name: rival.name,
                rank: rival.rank,
            };
            PlayerProfile::new(account, rival.plays, points, None)
        });
        Ok(profiles.collect())
    }

    /// Replaces all rivals of a player. Nobody is asked, and ids of nobody and of the player are left out.
    pub async fn replace_rivals(&self, account_id: &str, login_ids: &[String]) -> Result<()> {
        let mut rivals: Vec<String> = Vec::new();
        if !login_ids.is_empty() {
            let mut query = QueryBuilder::new("SELECT id FROM rbms_account WHERE id <> ");
            query.push_bind(account_id).push(" AND login_id IN (");
            push_list(&mut query, login_ids);
            rivals = query.build_query_scalar().fetch_all(&self.services.database).await?;
        }
        retry_locked(async || {
            let mut transaction = self.services.database.begin().await?;
            sqlx::query!("DELETE FROM rbms_rival WHERE account_id = ?", account_id)
                .execute(&mut *transaction)
                .await?;
            if !rivals.is_empty() {
                let mut query = QueryBuilder::new("INSERT INTO rbms_rival (account_id, rival_account_id) ");
                query.push_values(&rivals, |mut row, rival| {
                    row.push_bind(account_id).push_bind(rival);
                });
                query.build().execute(&mut *transaction).await?;
            }
            transaction.commit().await
        })
        .await?;
        Ok(())
    }

    /// Lists the charts on which rivals went past the best score of a player lately. Nothing is stored about it, so an overtake is
    /// gone once the player has taken the chart back.
    pub async fn overtakes(&self, account_id: &str, now: Timestamp) -> Result<Vec<Overtake>> {
        let since = now.millis() - OVERTAKE_WINDOW_MILLIS;
        let charts = sqlx::query_as!(
            SharedChart,
            r#"SELECT rival.rival_account_id AS rival_id, account.login_id, account.name, score.chart_sha256, chart.md5, chart.title,
                      chart.artist, score.scratch_auto AS "scratch_auto: bool"
               FROM rbms_rival rival
               JOIN rbms_account account ON account.id = rival.rival_account_id
               JOIN rbms_score score ON score.account_id = rival.rival_account_id AND score.played_at >= ? AND score.ranked = TRUE
               JOIN rbms_chart_best best ON best.account_id = rival.account_id AND best.chart_sha256 = score.chart_sha256
                    AND best.scratch_auto = score.scratch_auto
               JOIN rbms_chart chart ON chart.sha256 = score.chart_sha256
               WHERE rival.account_id = ?
               GROUP BY rival.rival_account_id, account.login_id, account.name, score.chart_sha256, chart.md5, chart.title, chart.artist,
                        score.scratch_auto
               ORDER BY MAX(score.played_at) DESC, score.chart_sha256 DESC
               LIMIT ?"#,
            since,
            account_id,
            MAX_CANDIDATES
        );
        let charts = charts.fetch_all(&self.services.database).await?;
        if charts.is_empty() {
            return Ok(Vec::new());
        }
        let accounts: BTreeSet<_> = charts.iter().map(|chart| chart.rival_id.as_str()).chain([account_id]).collect();
        let hashes: BTreeSet<_> = charts.iter().map(|chart| chart.chart_sha256.as_str()).collect();
        let mut query = QueryBuilder::new(
            "SELECT account_id, chart_sha256, scratch_auto, ex_score, played_at FROM rbms_score WHERE ranked = TRUE AND account_id IN (",
        );
        push_list(&mut query, accounts);
        query.push(" AND chart_sha256 IN (");
        push_list(&mut query, hashes);
        let rows: Vec<RankedPlay> = query.build_query_as().fetch_all(&self.services.database).await?;
        let mut plays: HashMap<_, Vec<Play>> = HashMap::new();
        for row in &rows {
            let key = (row.account_id.as_str(), row.chart_sha256.as_str(), row.scratch_auto);
            plays.entry(key).or_default().push(Play {
                ex_score: row.ex_score,
                played_at: row.played_at,
            });
        }
        let plays_of = |chart, account_id| plays_of(&plays, chart, account_id);
        let mut overtakes: Vec<_> = charts
            .iter()
            .filter_map(|chart| Some((chart, find_passing(plays_of(chart, account_id), plays_of(chart, &chart.rival_id))?)))
            .filter(|(_, passing)| passing.at >= since)
            .collect();
        overtakes.sort_by_key(|(_, passing)| Reverse(passing.at));
        overtakes.truncate(MAX_OVERTAKES);
        Ok(overtakes
            .into_iter()
            .map(|(chart, passing)| self.describe_overtake(chart, &passing))
            .collect())
    }

    fn describe_overtake(&self, chart: &SharedChart, passing: &Passing) -> Overtake {
        let md5 = chart.md5.clone().unwrap_or_default();
        let (title, artist) = self.fill_chart_text(&md5, chart.title.clone(), chart.artist.clone());
        Overtake {
            player: OvertakingPlayer {
                id: chart.login_id.clone(),
                name: chart.name.clone(),
            },
            chart: OvertakenChart {
                md5,
                sha256: chart.chart_sha256.clone(),
                title,
                artist,
            },
            ex_score: passing.rival_ex_score,
            your_ex_score: passing.own_ex_score,
            scratch_auto: chart.scratch_auto,
            overtaken_at: passing.at,
        }
    }
}

/// The runs of somebody that can be compared with those of a rival on the same chart.
fn plays_of<'a>(plays: &'a HashMap<(&str, &str, bool), Vec<Play>>, chart: &'a SharedChart, account_id: &'a str) -> &'a [Play] {
    let key = (account_id, chart.chart_sha256.as_str(), chart.scratch_auto);
    plays.get(&key).map_or_default(Vec::as_slice)
}

/// Adds the values of a list and closes its parenthesis.
fn push_list<T: AsRef<str>>(query: &mut QueryBuilder<sqlx::MySql>, values: impl IntoIterator<Item = T>) {
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value.as_ref().to_owned());
    }
    list.push_unseparated(")");
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_000_000_000;

    fn play(ex_score: i32, hours_ago: i64) -> Play {
        Play {
            ex_score,
            played_at: NOW - hours_ago * 3_600_000,
        }
    }

    #[test]
    fn tells_when_a_rival_went_past_for_the_first_time() {
        let own = [play(1500, 10), play(1400, 20)];
        let passing = Passing {
            own_ex_score: 1500,
            rival_ex_score: 1512,
            at: NOW - 5 * 3_600_000,
        };
        assert_eq!(find_passing(&own, &[play(1400, 12), play(1505, 5), play(1512, 1)]), Some(passing));
        // They were ahead before the player got there.
        assert_eq!(find_passing(&[play(1500, 2)], &[play(1512, 5)]), None);
        assert_eq!(find_passing(&[play(1500, 5)], &[play(1500, 1)]), None);
        assert_eq!(find_passing(&[], &[play(1512, 1)]), None);
        assert_eq!(find_passing(&own, &[]), None);
    }
}
