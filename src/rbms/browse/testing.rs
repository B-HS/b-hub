//! The players and runs with which the original server tests its dashboard.

use sqlx::{MySqlPool, mysql::MySqlPoolOptions, raw_sql};

use crate::{
    rbms::{score::play::Lamp, testing::GameServer},
    time::Timestamp,
};

pub const MINUTE: i64 = 60_000;
pub const DAY: i64 = 86_400_000;
/// Midnight in Korea on Thursday 2026-11-05.
pub const TODAY: i64 = 1_793_804_400_000;
const NOTES: i32 = 1000;

/// Whether a run is the best one of its player.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Best,
    /// The best one with an automatic turntable.
    AutomaticBest,
    Other,
    /// It does not count for the rankings.
    Unranked,
}

use Kind::{AutomaticBest, Best, Other, Unranked};

/// The id, the player, the chart, the lamp, the points, how many days ago it was, how many minutes after noon, and what it counts for.
type Run = (&'static str, &'static str, char, Lamp, i32, i64, i64, Kind);

const RUNS: [Run; 17] = [
    ("me1", "me", 'a', Lamp::Hard, 1800, 3, 0, Best),
    ("me7", "me", '9', Lamp::Easy, 1000, 3, 4, Best),
    ("me2", "me", 'b', Lamp::Failed, 600, 2, 0, Best),
    ("me3", "me", 'c', Lamp::Easy, 1000, 2, 5, Best),
    ("me4", "me", 'c', Lamp::FullCombo, 1500, 1, 0, AutomaticBest),
    ("me5", "me", 'd', Lamp::Normal, 1400, 1, 3, Best),
    ("me6", "me", 'a', Lamp::Normal, 900, 0, 0, Other),
    ("r1a", "r1", 'a', Lamp::Hard, 1700, 5, 0, Best),
    ("r1b", "r1", 'b', Lamp::Failed, 600, 4, 0, Best),
    ("r1c", "r1", 'c', Lamp::Hard, 1200, 3, 0, Best),
    ("r1x", "r1", '8', Lamp::Hard, 1000, 2, 0, Best),
    ("r1u", "r1", '8', Lamp::Easy, 100, 0, 9, Unranked),
    ("r2d", "r2", 'd', Lamp::Normal, 1000, 1, 0, Best),
    ("r2y", "r2", '7', Lamp::Hard, 1000, 0, 1, Best),
    ("r2z", "r2", '6', Lamp::Hard, 1000, 0, 2, Best),
    ("r2v", "r2", '5', Lamp::Failed, 100, 0, 3, Best),
    ("o1a", "o1", 'a', Lamp::Failed, 100, 0, 8, Best),
];

const OTHERS: &str = "
    INSERT INTO rbms_rival (account_id, rival_account_id) VALUES ('me', 'r2'), ('me', 'r1');
    INSERT INTO rbms_course (course_hash, name) VALUES ('first', '첫 코스'), ('second', '둘째 코스');
    INSERT INTO rbms_course_score (id, account_id, course_hash, clear, ex_score, played_at) VALUES
        ('cs1', 'me', 'first', 6, 3000, 3), ('cs2', 'me', 'second', 1, 1000, 4), ('cs3', 'me', 'first', 5, 2500, 5),
        ('cs4', 'o1', 'first', 10, 9000, 6), ('cs5', 'me', 'gone', 4, 1, 1), ('cs6', 'me', 'first', 0, 0, 2), ('cs7', 'me', 'first', 0, 0, 0);
    INSERT INTO rbms_course_best (course_hash, account_id, course_score_id, clear, ex_score, scratch_auto) VALUES
        ('first', 'me', 'cs1', 6, 3000, 0), ('second', 'me', 'cs2', 1, 1000, 0), ('second', 'me', 'cs2', 3, 900, 1);
    INSERT INTO rbms_course_source (id, kind) VALUES ('source', 'bundled');
    INSERT INTO rbms_course_group (id, source_id, name, position) VALUES ('group', 'source', '묶음', 0), ('old', 'source', '옛 묶음', 1);
    INSERT INTO rbms_course_group_member (group_id, course_hash, position, active) VALUES
        ('group', 'first', 0, 1), ('group', 'second', 1, 1), ('old', 'first', 0, 0);
    INSERT INTO rbms_replay (id, account_id, chart_sha256, score_id, data, created_at) VALUES
        ('rp1', 'me', REPEAT('a', 64), 'me1', REPEAT('x', 2048), '2026-01-01'), ('rp2', 'me', REPEAT('b', 64), NULL, '[]', '2026-01-02'),
        ('rp3', 'o1', REPEAT('a', 64), NULL, '[]', '2026-01-03'), ('rp4', 'me', REPEAT('4', 64), 'gone', '[]', '2025-01-01');
";

/// Twenty players with a thousand runs each, one on every chart.
const CROWD: &str = "
    CREATE TABLE number (n int PRIMARY KEY);
    INSERT INTO number WITH RECURSIVE numbers (n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM numbers WHERE n < 999) SELECT n FROM numbers;
    INSERT INTO rbms_account (id, login_id, name) SELECT CONCAT('crowd', n), CONCAT('crowd', n), '' FROM number WHERE n < 20;
    INSERT INTO rbms_chart (sha256, md5) SELECT SHA2(n, 256), LEFT(SHA2(n, 256), 32) FROM number;
    INSERT INTO rbms_score (id, account_id, chart_sha256, clear, notes, played_at)
        SELECT CONCAT(player.n, '-', chart.n), CONCAT('crowd', player.n), SHA2(chart.n, 256), 6, 1000, chart.n * 20 + player.n
        FROM number chart JOIN number player ON player.n < 20;
    INSERT INTO rbms_chart_best (account_id, score_id, chart_sha256, clear)
        SELECT account_id, id, chart_sha256, clear FROM rbms_score WHERE account_id LIKE 'crowd%';
    ANALYZE TABLE rbms_account, rbms_score, rbms_chart_best, rbms_chart;
";

pub async fn seed_crowd(database: &MySqlPool) {
    raw_sql(CROWD).execute(database).await.unwrap();
}

/// A connection that gives up every query after five milliseconds, unless the query asks for more.
pub async fn impatient(server: &GameServer) -> MySqlPool {
    let options = server.database().connect_options();
    let database = MySqlPoolOptions::new()
        .max_connections(1)
        .connect_with(options.as_ref().clone())
        .await
        .unwrap();
    raw_sql("SET SESSION max_execution_time = 5").execute(&database).await.unwrap();
    database
}

/// Some minutes after noon in Korea, so many days ago.
pub fn noon(days_ago: i64, minutes: i64) -> i64 {
    TODAY - days_ago * DAY + DAY / 2 + minutes * MINUTE
}

pub fn now() -> Timestamp {
    Timestamp::from_millis(noon(0, 30)).unwrap()
}

/// Stores the players `me`, `r1`, `r2`, `o1` and `none`, whose ids are also their names.
pub async fn seed(database: &MySqlPool) {
    for id in ["me", "r1", "r2", "o1", "none"] {
        let account = sqlx::query!(
            "INSERT INTO rbms_account (id, login_id, name) VALUES (?, ?, CONCAT('Name ', ?))",
            id,
            id,
            id
        );
        account.execute(database).await.unwrap();
    }
    for (id, account, chart, clear, ex_score, days_ago, minutes, kind) in RUNS {
        let sha256 = chart.to_string().repeat(64);
        sqlx::query!(
            "INSERT IGNORE INTO rbms_chart (sha256, md5, title, mode, notes, level) VALUES (?, LEFT(?, 32), CONCAT('곡 ', ?), 'BEAT_7K', ?, ?)",
            sha256,
            sha256,
            chart.to_string(),
            NOTES,
            (chart == 'a').then_some(12)
        )
        .execute(database)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO rbms_score (id, account_id, chart_sha256, clear, ex_score, notes, scratch_auto, ranked, played_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            account,
            sha256,
            clear.id(),
            ex_score,
            if id == "me5" { 0 } else { NOTES },
            kind == AutomaticBest,
            kind != Unranked,
            noon(days_ago, minutes)
        )
        .execute(database)
        .await
        .unwrap();
        if matches!(kind, Best | AutomaticBest) {
            sqlx::query!(
                "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, scratch_auto) VALUES (?, ?, ?, ?, ?, ?)",
                sha256,
                account,
                id,
                clear.id(),
                ex_score,
                kind == AutomaticBest
            )
            .execute(database)
            .await
            .unwrap();
        }
    }
    raw_sql(OTHERS).execute(database).await.unwrap();
}
