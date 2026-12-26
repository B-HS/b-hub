use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, MySqlExecutor, MySqlPool, query, query_as};

use crate::error::retry_locked;

/// Stands for the number of a result that the database has not given one yet.
pub const NOT_STORED: i32 = 0;

/// The result of a draw. The names are read as those of the columns, which the former database shares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct LuckResult {
    pub id: i32,
    pub episode_id: i32,
    pub num1: i8,
    pub num2: i8,
    pub num3: i8,
    pub num4: i8,
    pub num5: i8,
    pub num6: i8,
    pub bonus_num: i8,
    pub draw_date: String,
    pub rank1_winners: i32,
    pub rank1_prize: i64,
    pub rank1_total_prize: i64,
    pub rank2_winners: i32,
    pub rank2_prize: i64,
    pub rank2_total_prize: i64,
    pub rank3_winners: i32,
    pub rank3_prize: i64,
    pub rank3_total_prize: i64,
    pub rank4_winners: i32,
    pub rank4_prize: i64,
    pub rank4_total_prize: i64,
    pub rank5_winners: i32,
    pub rank5_prize: i64,
    pub rank5_total_prize: i64,
    pub total_sales: i64,
    pub related_sales: i64,
    pub win_type0: Option<i32>,
    pub win_type1: Option<i32>,
    pub win_type2: Option<i32>,
    pub win_type3: Option<i32>,
    pub total_winners: Option<i32>,
    pub game_seq_no: Option<i32>,
}

/// A draw, whether or not its result is known.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Episode {
    pub id: i32,
    pub draw_date: Option<String>,
    pub is_drawn: bool,
}

/// The stored results of the draws from one to another, the latest first.
pub async fn results(database: impl MySqlExecutor<'_>, first: i32, last: i32) -> sqlx::Result<Vec<LuckResult>> {
    query_as!(
        LuckResult,
        "SELECT id, episode_id, num1, num2, num3, num4, num5, num6, bonus_num, draw_date, rank1_winners,
                rank1_prize, rank1_total_prize, rank2_winners, rank2_prize, rank2_total_prize, rank3_winners,
                rank3_prize, rank3_total_prize, rank4_winners, rank4_prize, rank4_total_prize, rank5_winners,
                rank5_prize, rank5_total_prize, total_sales, related_sales, win_type0, win_type1, win_type2,
                win_type3, total_winners, game_seq_no
         FROM luck_results WHERE episode_id BETWEEN ? AND ? ORDER BY episode_id DESC",
        first,
        last
    )
    .fetch_all(database)
    .await
}

/// Stores a result and marks its draw as drawn. A result that is there already stays as it is and is returned instead.
pub async fn save(database: &MySqlPool, result: &LuckResult) -> sqlx::Result<LuckResult> {
    retry_locked(|| save_once(database, result)).await
}

async fn save_once(database: &MySqlPool, result: &LuckResult) -> sqlx::Result<LuckResult> {
    let mut transaction = database.begin().await?;
    query!(
        "INSERT INTO luck_episodes (id, draw_date, is_drawn) VALUES (?, ?, TRUE) AS new
         ON DUPLICATE KEY UPDATE draw_date = new.draw_date, is_drawn = TRUE",
        result.episode_id,
        result.draw_date
    )
    .execute(&mut *transaction)
    .await?;
    insert_result(&mut transaction, result).await?;
    let saved = results(&mut *transaction, result.episode_id, result.episode_id).await?.pop();
    transaction.commit().await?;
    saved.ok_or(sqlx::Error::RowNotFound)
}

/// Adds a result, unless there is one of the same draw. The database numbers it if it has no number.
pub async fn insert_result(connection: &mut MySqlConnection, result: &LuckResult) -> sqlx::Result<()> {
    query!(
        "INSERT INTO luck_results (
             id, episode_id, num1, num2, num3, num4, num5, num6, bonus_num, draw_date, rank1_winners,
             rank1_prize, rank1_total_prize, rank2_winners, rank2_prize, rank2_total_prize, rank3_winners,
             rank3_prize, rank3_total_prize, rank4_winners, rank4_prize, rank4_total_prize, rank5_winners,
             rank5_prize, rank5_total_prize, total_sales, related_sales, win_type0, win_type1, win_type2,
             win_type3, total_winners, game_seq_no
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE episode_id = luck_results.episode_id",
        result.id,
        result.episode_id,
        result.num1,
        result.num2,
        result.num3,
        result.num4,
        result.num5,
        result.num6,
        result.bonus_num,
        result.draw_date,
        result.rank1_winners,
        result.rank1_prize,
        result.rank1_total_prize,
        result.rank2_winners,
        result.rank2_prize,
        result.rank2_total_prize,
        result.rank3_winners,
        result.rank3_prize,
        result.rank3_total_prize,
        result.rank4_winners,
        result.rank4_prize,
        result.rank4_total_prize,
        result.rank5_winners,
        result.rank5_prize,
        result.rank5_total_prize,
        result.total_sales,
        result.related_sales,
        result.win_type0,
        result.win_type1,
        result.win_type2,
        result.win_type3,
        result.total_winners,
        result.game_seq_no
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Lists draws, the latest first.
pub async fn episodes(database: impl MySqlExecutor<'_>, limit: u32, offset: u32) -> sqlx::Result<Vec<Episode>> {
    query_as!(
        Episode,
        r#"SELECT id, draw_date, is_drawn AS "is_drawn: bool" FROM luck_episodes ORDER BY id DESC LIMIT ? OFFSET ?"#,
        limit,
        offset
    )
    .fetch_all(database)
    .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{luck::testing::result, testing::TestServer};

    async fn listed(database: &MySqlPool) -> serde_json::Value {
        json!(episodes(database, 10, 0).await.unwrap())
    }

    #[tokio::test]
    async fn stores_a_result_and_marks_its_draw() {
        let server = TestServer::start("luck_store").await;
        let database = &server.database;
        sqlx::query("INSERT INTO luck_episodes (id) VALUES (1212)")
            .execute(database)
            .await
            .unwrap();
        assert_eq!(listed(database).await, json!([{ "id": 1212, "drawDate": null, "isDrawn": false }]));

        let saved = save(database, &result(1212)).await.unwrap();
        assert_eq!(
            saved,
            LuckResult {
                id: saved.id,
                ..result(1212)
            }
        );
        assert_ne!(saved.id, NOT_STORED);
        assert_eq!(
            listed(database).await,
            json!([{ "id": 1212, "drawDate": "20260207", "isDrawn": true }])
        );

        let other = LuckResult { num1: 2, ..result(1212) };
        assert_eq!(save(database, &other).await.unwrap(), saved);
        assert_eq!(results(database, 1212, 1212).await.unwrap(), [saved]);
        assert_eq!(results(database, 9999, 9999).await.unwrap(), []);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_the_draw_out_when_the_result_cannot_be_stored() {
        let server = TestServer::start("luck_store_failure").await;
        sqlx::query("DROP TABLE luck_results").execute(&server.database).await.unwrap();
        save(&server.database, &result(1210)).await.unwrap_err();
        assert_eq!(listed(&server.database).await, json!([]));
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_a_result_once_when_two_servers_have_it() {
        let server = TestServer::start("luck_store_race").await;
        let database = &server.database;
        let results = futures_util::future::try_join_all((1..=8).map(async |number| {
            let result = LuckResult {
                num1: number,
                ..result(1210)
            };
            save(database, &result).await
        }));
        let results = results.await.unwrap();
        assert!(results.iter().all(|result| *result == results[0]), "{results:?}");
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_the_latest_first() {
        let server = TestServer::start("luck_store_order").await;
        for episode in [8, 10, 9, 11] {
            save(&server.database, &result(episode)).await.unwrap();
        }
        let found = results(&server.database, 8, 10).await.unwrap();
        assert_eq!(found.iter().map(|result| result.episode_id).collect::<Vec<_>>(), [10, 9, 8]);
        let found = episodes(&server.database, 2, 1).await.unwrap();
        assert_eq!(found.iter().map(|episode| episode.id).collect::<Vec<_>>(), [10, 9]);
        server.stop().await;
    }
}
