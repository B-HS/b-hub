//! What others see of a player.

use serde::Serialize;

use super::{Account, Rbms, dan::DisplayedDan, error::Result, number::serialize_plain, rating::RankPoints};

#[derive(Debug, Serialize)]
pub struct PlayerProfile {
    /// The id that the player signs in with. The other one never leaves the server, except in a ticket.
    pub id: String,
    pub name: String,
    pub total_plays: i64,
    #[serde(serialize_with = "serialize_plain")]
    pub rank_points: f64,
    pub extra: ProfileExtra,
}

#[derive(Debug, Serialize)]
pub struct ProfileExtra {
    pub rank: String,
    #[serde(serialize_with = "serialize_plain")]
    pub normal_rank_points: f64,
    /// Lists of players leave this out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dans: Option<Vec<DisplayedDan>>,
}

impl PlayerProfile {
    pub fn new(account: Account, total_plays: i64, points: RankPoints, dans: Option<Vec<DisplayedDan>>) -> Self {
        Self {
            id: account.login_id,
            name: account.name,
            total_plays,
            rank_points: points.total,
            extra: ProfileExtra {
                rank: account.rank,
                normal_rank_points: points.normal,
                dans,
            },
        }
    }
}

impl Rbms {
    /// Describes a single player, with the dans that they show.
    pub async fn profile(&self, account: Account) -> Result<PlayerProfile> {
        let ids = [account.id.as_str()];
        let plays = async {
            let plays = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_score WHERE account_id = ?", account.id);
            Ok(plays.fetch_one(&self.services.database).await?)
        };
        let (plays, mut dans, points) = tokio::try_join!(plays, self.displayed_dans(&ids), self.rank_points_of(&ids))?;
        let dans = dans.remove(&account.id).unwrap_or_default();
        let points = points.get(&account.id).copied().unwrap_or_default();
        Ok(PlayerProfile::new(account, plays, points, Some(dans)))
    }
}
