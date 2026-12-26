//! The list of all players, and who is at which place.

use std::{cmp::Reverse, collections::HashMap, sync::Arc, time::Duration};

use garde::Validate;
use moka::{future::Cache, policy::EvictionPolicy};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool};
use strum::EnumString;

use super::{FIRST_CLEAR, first_page};
use crate::{
    background::Background,
    rbms::{
        Account, Paged, PlayerProfile, Rbms,
        course::play::by_name,
        dan::DisplayedDan,
        error::Result,
        number::serialize_plain,
        rating::{RankPoints, patiently},
        score::{
            input::offset,
            value::{deserialize_text_flag, deserialize_text_integer},
        },
    },
};

const DEFAULT_LIMIT: u32 = 50;
/// How long the players are kept. Counting what everybody has ever played takes a while.
const LIFETIME: Duration = Duration::from_mins(1);
/// How old the players can be when nobody can count them again.
const LONGEST_LIFETIME: Duration = Duration::from_hours(1);
const TASK: &str = "rbms leaderboard";

/// Everybody, in the order of their names. A chart that somebody has played with and without an automatic turntable counts once.
const SELECT_PLAYERS: &str = concat!(
    "SELECT ",
    patiently!(),
    " account.id, account.login_id, account.name, account.`rank`,
        COALESCE(runs.plays, 0) AS plays, COALESCE(runs.normal_plays, 0) AS normal_plays,
        COALESCE(results.played, 0) AS played, COALESCE(results.normal_played, 0) AS normal_played,
        COALESCE(results.cleared, 0) AS cleared, COALESCE(results.normal_cleared, 0) AS normal_cleared
    FROM rbms_account account LEFT JOIN (
        SELECT account_id, COUNT(*) AS plays, COUNT(IF(scratch_auto, NULL, 1)) AS normal_plays
        FROM rbms_score WHERE account_id IS NOT NULL GROUP BY account_id
    ) runs ON runs.account_id = account.id LEFT JOIN (
        SELECT account_id, COUNT(DISTINCT chart_sha256) AS played, COUNT(IF(scratch_auto, NULL, 1)) AS normal_played,
            COUNT(DISTINCT IF(clear >= ?, chart_sha256, NULL)) AS cleared, COUNT(IF(clear >= ? AND NOT scratch_auto, 1, NULL)) AS normal_cleared
        FROM rbms_chart_best GROUP BY account_id
    ) results ON results.account_id = account.id ORDER BY account.login_id"
);

/// What players are listed by. Two of these also have older names.
#[derive(Clone, Copy, Debug, Default, EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum PlayerSort {
    #[default]
    #[strum(serialize = "cleared", serialize = "rank_points")]
    Cleared,
    Rating,
    Played,
    #[strum(serialize = "plays", serialize = "total_plays")]
    Plays,
}

#[derive(Debug, Deserialize, Validate)]
pub struct LeaderboardQuery {
    #[serde(default, deserialize_with = "by_name")]
    #[garde(skip)]
    sort: PlayerSort,
    #[serde(default, deserialize_with = "deserialize_text_flag")]
    #[garde(skip)]
    include_scratch_auto: bool,
    #[serde(default = "first_page", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1))]
    page: u64,
    #[serde(default = "default_limit", deserialize_with = "deserialize_text_integer")]
    #[garde(range(min = 1, max = 100))]
    limit: u32,
}

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[derive(Debug, Serialize)]
pub struct ListedPlayer {
    #[serde(flatten)]
    profile: PlayerProfile,
    dans: Vec<DisplayedDan>,
    cleared_charts: i64,
    played_charts: i64,
    #[serde(serialize_with = "serialize_plain")]
    rating: f64,
}

/// Where a player is among everybody who has a result. Those who are equally good share a place, and those without a result have none.
#[derive(Debug, Serialize)]
pub struct Place {
    position: Option<usize>,
    total_players: usize,
}

#[derive(Debug, FromRow)]
struct Player {
    id: String,
    login_id: String,
    name: String,
    rank: String,
    plays: i64,
    /// Without an automatic turntable, like the others with such a name.
    normal_plays: i64,
    played: i64,
    normal_played: i64,
    cleared: i64,
    normal_cleared: i64,
}

/// What a player has reached.
#[derive(Clone, Copy, Debug)]
struct Counts {
    plays: i64,
    played: i64,
    cleared: i64,
}

/// Everybody and their points. New scores show after a minute at the latest. Counting again after each of them would never end while
/// somebody plays.
#[derive(Clone, Default)]
pub struct Leaderboard {
    players: Arc<Kept<Vec<Player>>>,
    points: Arc<Kept<HashMap<String, RankPoints>>>,
}

/// Something that takes long to read. It is only read once at a time and kept for a minute.
struct Kept<T> {
    current: Cache<(), Arc<T>>,
    /// What takes the place of the next one when that cannot be read.
    last: Cache<(), Arc<T>>,
}

impl<T: Send + Sync + 'static> Default for Kept<T> {
    fn default() -> Self {
        let cache = |lifetime| {
            let cache = Cache::builder().max_capacity(1).eviction_policy(EvictionPolicy::lru());
            cache.time_to_live(lifetime).build()
        };
        Self {
            current: cache(LIFETIME),
            last: cache(LONGEST_LIFETIME),
        }
    }
}

impl<T: Send + Sync + 'static> Kept<T> {
    /// Returns what is kept, or reads it to the end for the next one even when nobody waits for it anymore.
    async fn get(self: &Arc<Self>, background: &Background, read: impl Future<Output = Result<T>> + Send + 'static) -> Result<Arc<T>> {
        if let Some(current) = self.current.get(&()).await {
            return Ok(current);
        }
        let kept = self.clone();
        let read = async move {
            let read = async {
                match read.await {
                    Ok(value) => {
                        let value = Arc::new(value);
                        kept.last.insert((), value.clone()).await;
                        Ok(value)
                    }
                    Err(error) => {
                        let last = kept.last.get(&()).await.ok_or_else(|| error.clone())?;
                        tracing::error!(?error, "the leaderboard stays as it was");
                        Ok(last)
                    }
                }
            };
            kept.current.try_get_with((), read).await.map_err(Arc::unwrap_or_clone)
        };
        background.complete(TASK, Box::pin(read)).await
    }
}

#[cfg(test)]
impl Leaderboard {
    /// Makes the minute pass.
    pub async fn expire(&self) {
        self.players.current.invalidate(&()).await;
        self.points.current.invalidate(&()).await;
    }
}

impl Player {
    fn counts(&self, includes_scratch_auto: bool) -> Counts {
        if includes_scratch_auto {
            Counts {
                plays: self.plays,
                played: self.played,
                cleared: self.cleared,
            }
        } else {
            Counts {
                plays: self.normal_plays,
                played: self.normal_played,
                cleared: self.normal_cleared,
            }
        }
    }
}

impl Place {
    fn of(account_id: &str, players: &[Player]) -> Self {
        let key = |player: &Player| (player.cleared, player.played);
        let ranked = || players.iter().filter(|player| player.played > 0);
        let own = ranked().find(|player| player.id == account_id).map(key);
        Self {
            position: own.map(|own| ranked().filter(|player| key(player) > own).count() + 1),
            total_players: ranked().count(),
        }
    }
}

impl LeaderboardQuery {
    fn rating(&self, points: RankPoints) -> f64 {
        if self.include_scratch_auto { points.total } else { points.normal }
    }

    /// Takes the players of a page, the best ones first. Those who are equally good keep their order.
    fn pick<'a>(&self, players: &'a [Player], points: &HashMap<String, RankPoints>) -> Vec<(&'a Player, Counts)> {
        let counts = players.iter().map(|player| (player, player.counts(self.include_scratch_auto)));
        let mut sorted: Vec<_> = counts.collect();
        sorted.sort_by_key(|(_, counts)| {
            Reverse(match self.sort {
                PlayerSort::Cleared | PlayerSort::Rating => (counts.cleared, counts.played),
                PlayerSort::Played => (counts.played, counts.cleared),
                PlayerSort::Plays => (counts.plays, counts.cleared),
            })
        });
        if matches!(self.sort, PlayerSort::Rating) {
            let rating = |player: &Player| points.get(&player.id).map_or(0.0, |points| self.rating(*points));
            sorted.sort_by(|(left, _), (right, _)| rating(right).total_cmp(&rating(left)));
        }
        let skipped = usize::try_from(offset(self.page, self.limit)).unwrap_or(usize::MAX);
        sorted.into_iter().skip(skipped).take(self.limit as usize).collect()
    }
}

impl Rbms {
    /// Lists all players, also those who have not played anything.
    pub async fn list_players(&self, query: &LeaderboardQuery) -> Result<Paged<ListedPlayer>> {
        // Both read what everybody has played, which takes longer when it happens at once.
        let rbms = self.clone();
        let points = Box::pin(async move { rbms.rank_points().await });
        let points = self.leaderboard.points.get(&self.services.background, points).await?;
        let players = self.everybody().await?;
        let picked = query.pick(&players, &points);
        let ids: Vec<_> = picked.iter().map(|(player, _)| player.id.as_str()).collect();
        let mut dans = self.displayed_dans(&ids).await?;
        let items = picked.into_iter().map(|(player, counts)| {
            let points = points.get(&player.id).copied().unwrap_or_default();
            let account = Account {
                id: player.id.clone(),
                login_id: player.login_id.clone(),
                name: player.name.clone(),
                rank: player.rank.clone(),
            };
            ListedPlayer {
                profile: PlayerProfile::new(account, counts.plays, points, None),
                dans: dans.remove(&player.id).unwrap_or_default(),
                cleared_charts: counts.cleared,
                played_charts: counts.played,
                rating: query.rating(points),
            }
        });
        Ok(Paged {
            items: items.collect(),
            page: query.page,
            limit: query.limit,
            total: i64::try_from(players.len()).unwrap_or(i64::MAX),
        })
    }

    /// The place of a player on the list by cleared charts with all results.
    pub async fn place_of(&self, account_id: &str) -> Result<Place> {
        Ok(Place::of(account_id, &self.everybody().await?))
    }

    async fn everybody(&self) -> Result<Arc<Vec<Player>>> {
        let database = self.services.database.clone();
        let count = async move { Ok(count_everybody(&database).await?) };
        self.leaderboard.players.get(&self.services.background, count).await
    }
}

async fn count_everybody(database: &MySqlPool) -> sqlx::Result<Vec<Player>> {
    let players = sqlx::query_as(SELECT_PLAYERS).bind(FIRST_CLEAR.id()).bind(FIRST_CLEAR.id());
    players.fetch_all(database).await
}

#[cfg(test)]
mod tests;
