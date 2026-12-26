use sqlx::{MySqlPool, Row, mysql::MySqlRow, raw_sql};

use super::*;
use crate::rbms::{browse::testing::seed_crowd, testing::GameServer};

/// Which table MySQL reads first, and with which index.
async fn plan(database: &MySqlPool) -> (Option<String>, Option<String>) {
    let explain = format!("EXPLAIN FORMAT=TRADITIONAL {SELECT_LATEST}");
    let plan = sqlx::query(sqlx::AssertSqlSafe(explain)).bind(20);
    let plan: Vec<MySqlRow> = plan.fetch_all(database).await.unwrap();
    (plan[0].get("table"), plan[0].get("key"))
}

#[tokio::test]
async fn reads_only_the_latest_runs() {
    let server = GameServer::start("rbms_browse_latest").await;
    let database = server.database();
    seed_crowd(database).await;
    let runs = server.rbms().latest_activity(3).await.unwrap();
    let ids: Vec<_> = runs.iter().map(|run| run.score_id.as_str()).collect();
    assert_eq!(ids, ["sc_seed-owner-2", "sc_seed-owner-1", "19-999"]);
    let (table, index) = plan(database).await;
    assert_eq!((table.as_deref(), index.as_deref()), (Some("score"), Some("rbms_score_recent_idx")));

    // MySQL would now begin with the only player, as it does when players have many runs each.
    raw_sql("DELETE FROM rbms_account WHERE id <> 'crowd1'; ANALYZE TABLE rbms_account;")
        .execute(database)
        .await
        .unwrap();
    assert_eq!(plan(database).await.0.as_deref(), Some("score"));
    server.stop().await;
}
