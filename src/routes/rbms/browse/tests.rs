use serde_json::{Value, json};
use sqlx::raw_sql;

use crate::rbms::testing::{Answer, GameServer, Request};

const MD5: &str = "abababababababababababababababab";
/// Two charts whose text is only in the table that comes with the server, and one that has everything.
const CHARTS: &str = r#"
    INSERT INTO rbms_chart (sha256, md5, title, artist, genre, level, total, mode, notes, has_ln, url, extra, created_at) VALUES
        (REPEAT('1', 64), '0ff509c4af2533d1e7e458c8d5985c0b', '', '', '', NULL, NULL, 'BEAT_7K', 900, 0, NULL, 'null', NOW() + INTERVAL 1 DAY),
        (REPEAT('2', 64), NULL, '100% _\\', 'Nobody', 'TRANCE', 0, 300, 'BEAT_14K', 5, 1, 'https://a.example.test', '{"a": [1.0, 1.5]}', NOW() + INTERVAL 2 DAY);
"#;

async fn get(server: &GameServer, path: &str) -> Answer {
    server.send(&Request::get(path)).await
}

fn titles(answer: &Answer) -> Vec<&str> {
    let charts = answer.body["data"].as_array().unwrap();
    charts.iter().map(|chart| chart["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn finds_charts() {
    let server = GameServer::start("rbms_browse_search").await;
    raw_sql(CHARTS).execute(server.database()).await.unwrap();
    let table = server.rbms().bundled_table().unwrap();
    let listed = table
        .entries
        .iter()
        .find(|entry| entry.md5 == "0ff509c4af2533d1e7e458c8d5985c0b")
        .unwrap();
    let other = "100% _\\";
    for (query, expected) in [
        ("", vec![listed.title.as_str(), other, "첫 곡"]),
        ("?sort=level", vec![&listed.title, other, "첫 곡"]),
        ("?sort=notes", vec!["첫 곡", &listed.title, other]),
        ("?sort=recent&limit=2", vec![other, &listed.title]),
        ("?limit=1&page=2", vec![other]),
        ("?page=9007199254740991", vec![]),
        ("?q=", vec![&listed.title, other, "첫 곡"]),
        ("?q=%25", vec![other]),
        ("?q=_%5C", vec![other]),
        ("?q=trance", vec![other]),
        ("?q=nobody", vec![other]),
        ("?mode=BEAT_7K", vec![&listed.title, "첫 곡"]),
        ("?mode=", vec![&listed.title, other, "첫 곡"]),
        ("?level=0", vec![other]),
        ("?level=", vec![other]),
        ("?level=9007199254740991", vec![]),
        ("?q=%EC%9E%91%EA%B3%A1&level=12&mode=BEAT_7K", vec!["첫 곡"]),
    ] {
        let answer = get(&server, &format!("/fe/charts/search{query}")).await;
        assert_eq!(answer.status, 200, "{query}");
        assert_eq!(titles(&answer), expected, "{query}");
    }
    // The title is only known to the table.
    let words = url::form_urlencoded::byte_serialize(listed.title.as_bytes()).collect::<String>();
    let answer = get(&server, &format!("/fe/charts/search?q={words}")).await;
    assert_eq!(titles(&answer), [listed.title.as_str()]);
    assert_eq!(answer.body["data"][0]["artist"], listed.artist);
    assert_eq!(answer.body["data"][0]["extra"], json!({}));
    assert_eq!(
        answer.body["pagination"],
        json!({ "page": 1, "limit": 50, "total": 1, "totalPages": 1 })
    );
    let answer = get(&server, "/fe/charts/search?level=0").await;
    let expected = json!({
        "md5": "", "sha256": "2".repeat(64), "title": other, "subtitle": "", "genre": "TRANCE", "artist": "Nobody", "subartist": "", "level": 0,
        "total": 300, "mode": "BEAT_14K", "lntype": 0, "judge": 0, "minbpm": 0, "maxbpm": 0, "notes": 5, "has_ln": true, "has_cn": false,
        "has_hcn": false, "has_mine": false, "has_random": false, "has_stop": false, "url": "https://a.example.test", "appendurl": null,
        "extra": { "a": [1, 1.5] },
    });
    assert_eq!(answer.body["data"][0], expected);
    for (query, field) in [
        ("sort=", "sort"),
        ("sort=Title", "sort"),
        ("level=-1", "level"),
        ("level=1.5", "level"),
        ("level=a", "level"),
        ("page=0", "page"),
        ("limit=0", "limit"),
        ("limit=101", "limit"),
        ("mode=12345678901234567", "mode"),
    ] {
        let answer = get(&server, &format!("/fe/charts/search?{query}")).await;
        assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{query}");
        assert_eq!(answer.body["error"]["details"]["field"], field, "{query}");
    }
    let length = async |text: String| get(&server, &format!("/fe/charts/search?q={text}")).await.status;
    assert_eq!((length("a".repeat(255)).await, length("a".repeat(256)).await), (200, 400));
    // An emoji is one character, although JavaScript counts two.
    assert_eq!(
        (length("%F0%9F%98%80".repeat(255)).await, length("%F0%9F%98%80".repeat(256)).await),
        (200, 400)
    );
    server.stop().await;
}

#[tokio::test]
async fn shows_a_chart_with_its_tables() {
    let server = GameServer::start("rbms_browse_chart").await;
    raw_sql(CHARTS).execute(server.database()).await.unwrap();
    raw_sql(
        "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, scratch_auto) VALUES
             (REPEAT('ab', 32), 'rbms-user-owner', 'sc_seed-owner-2', 6, 1800, 0);
         INSERT INTO rbms_score (id, account_id, chart_sha256, clear, ex_score, scratch_auto, played_at) VALUES
             ('auto', 'rbms-user-free', REPEAT('ab', 32), 7, 1000, 1, 1);
         INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, ex_score, scratch_auto) VALUES
             (REPEAT('ab', 32), 'rbms-user-free', 'auto', 7, 1000, 1);",
    )
    .execute(server.database())
    .await
    .unwrap();
    let show = async |path: &str| get(&server, &format!("/fe/charts/{path}")).await;
    let players = |answer: &Answer| -> Vec<Value> {
        let ranking = answer.body["data"]["ranking"].as_array().unwrap();
        ranking
            .iter()
            .map(|result| json!([result["rank"], result["player"]["id"]]))
            .collect()
    };
    for hash in [MD5.to_owned(), MD5.repeat(2)] {
        let answer = show(&format!("{hash}/leaderboard")).await;
        assert_eq!(answer.body["data"]["chart"]["title"], "첫 곡");
        assert_eq!(answer.body["data"]["tables"], json!([]));
        assert_eq!(players(&answer), [json!([1, "owner"])]);
        let answer = show(&format!("{hash}/leaderboard?include_scratch_auto=true")).await;
        assert_eq!(players(&answer), [json!([1, "Kuro_neko"]), json!([2, "owner"])]);
        // The game asks for the same list.
        let ranking = server
            .send(&Request::get(&format!("/charts/{hash}/ranking?include_scratch_auto=true")))
            .await;
        assert_eq!(answer.body["data"]["ranking"], ranking.body);
    }

    let table = server.rbms().bundled_table().unwrap();
    let entry = &table.entries[0];
    let listed = |level: &str| table.levels.iter().position(|other| other == level).unwrap();
    let answer = show(&format!("{}/leaderboard", entry.md5)).await;
    let listing = json!({
        "table_id": "insane1", "name": table.name, "symbol": table.symbol, "level": entry.level, "level_index": listed(&entry.level),
    });
    assert_eq!(answer.body["data"], json!({ "chart": null, "ranking": [], "tables": [listing] }));
    // A chart that was played is found in the table by either hash.
    let answer = show(&format!("{}/leaderboard", "1".repeat(64))).await;
    assert_eq!(answer.body["data"]["tables"][0]["table_id"], "insane1");
    let answer = show(&format!("{}/leaderboard", "2".repeat(64))).await;
    assert_eq!(answer.body["data"]["tables"], json!([]));

    for (path, code) in [
        ("x/leaderboard", "IR_CHART_NOT_FOUND"),
        ("ABABABABABABABABABABABABABABABAB/leaderboard", "IR_CHART_NOT_FOUND"),
    ] {
        let answer = show(path).await;
        assert_eq!((answer.status, answer.code()), (404, code), "{path}");
    }
    let answer = show("x/leaderboard?include_scratch_auto=1").await;
    assert_eq!(
        (answer.status, answer.body["error"]["details"]["field"].as_str()),
        (400, Some("include_scratch_auto"))
    );
    server.stop().await;
}

#[tokio::test]
async fn shows_players_to_everybody() {
    let server = GameServer::start("rbms_browse_players").await;
    raw_sql("UPDATE rbms_score SET ranked = FALSE WHERE id = 'sc_seed-owner-1'")
        .execute(server.database())
        .await
        .unwrap();
    // Runs of guests belong to nobody, and those on a chart that is gone still count.
    raw_sql(
        "INSERT INTO rbms_score (id, account_id, guest_name, chart_sha256, clear, gauge, played_at) VALUES
             ('guest', NULL, 'guest', REPEAT('ab', 32), 6, 0, 1867225700000), ('gone', 'rbms-user-free', NULL, REPEAT('9', 64), 3, 3, 1767225600001)",
    )
    .execute(server.database())
    .await
    .unwrap();
    let answer = get(&server, "/fe/activity/recent").await;
    let ids = |answer: &Answer| -> Vec<String> {
        let runs = answer.body["data"].as_array().unwrap();
        runs.iter().map(|run| run["score_id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids(&answer), ["sc_seed-owner-2", "gone"]);
    let gone = json!({
        "score_id": "gone", "player": { "id": "Kuro_neko" }, "player_name": "黒猫", "clear": "LightAssistEasy", "assist_grade": 3,
        "ex_score": 0, "minbp": 0, "max_combo": 0, "played_at": 1_767_225_600_001_i64, "scratch_auto": false,
        "chart": { "md5": "", "sha256": "9".repeat(64), "title": "", "artist": "", "level": null },
    });
    assert_eq!(answer.body["data"][1], gone);
    let answer = get(&server, "/fe/players/OWNER/recent?limit=1&page=2").await;
    assert_eq!(ids(&answer), ["sc_seed-owner-1"]);
    assert_eq!(
        answer.body["pagination"],
        json!({ "page": 2, "limit": 1, "total": 2, "totalPages": 2 })
    );
    let answer = get(&server, "/fe/players/owner/recent?page=9007199254740991").await;
    assert_eq!(
        (ids(&answer).len(), &answer.body["pagination"]["page"]),
        (0, &json!(9_007_199_254_740_991_i64))
    );

    let answer = get(&server, "/fe/stats/summary").await;
    assert_eq!(
        answer.body,
        json!({ "success": true, "data": { "charts": 1, "players": 3, "scores": 4 } })
    );
    let answer = get(&server, "/fe/players/owner/stats").await;
    assert_eq!(answer.body["data"]["total_plays"], 2);
    let answer = get(&server, "/fe/players/owner/play-days").await;
    assert_eq!(answer.body["data"]["days"].as_array().unwrap().len(), 30);
    let answer = get(&server, "/fe/players/owner/rating").await;
    assert_eq!(
        (&answer.body["data"]["total"], &answer.body["data"]["chart_limit"]),
        (&json!(0), &json!(30))
    );
    let answer = get(&server, "/fe/leaderboards/players?limit=1").await;
    let expected = json!({
        "id": "admin", "name": "관리자", "total_plays": 0, "rank_points": 0, "extra": { "rank": "", "normal_rank_points": 0 }, "dans": [],
        "cleared_charts": 0, "played_charts": 0, "rating": 0,
    });
    assert_eq!(answer.body["data"], json!([expected]));

    for part in ["recent", "stats", "rating", "play-days"] {
        for id in ["nobody", "%FF"] {
            let answer = get(&server, &format!("/fe/players/{id}/{part}")).await;
            assert_eq!(answer.status, 404, "{id} {part}");
        }
        assert_eq!(
            get(&server, &format!("/fe/players/nobody/{part}")).await.code(),
            "IR_PLAYER_NOT_FOUND"
        );
    }
    for path in [
        "/fe/activity/recent?limit=101",
        "/fe/activity/recent?limit=",
        "/fe/players/nobody/recent?page=0",
        "/fe/leaderboards/players?sort=x",
        "/fe/leaderboards/players?limit=101",
        "/fe/leaderboards/players?include_scratch_auto=",
        "/fe/leaderboards/players?page=1.5",
    ] {
        let answer = get(&server, path).await;
        assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{path}");
    }
    server.stop().await;
}

#[tokio::test]
async fn counts_everything_that_a_visitor_reads_together() {
    let server = GameServer::start("rbms_browse_limit").await;
    let paths = [
        "/fe/charts/search",
        "/fe/charts/search?page=0",
        "/fe/charts/x/leaderboard",
        "/fe/activity/recent",
        "/fe/stats/summary",
        "/fe/leaderboards/players",
        "/fe/players/owner/recent",
        "/fe/players/owner/stats",
        "/fe/players/owner/rating",
        "/fe/players/nobody/play-days",
    ];
    let send = async |address: &str, path: &str| server.send(&Request::get(path).of_client(address)).await.status;
    // Requests that are refused count as well.
    for number in 0..120 {
        assert_ne!(send("203.0.113.1", paths[number % paths.len()]).await, 429, "{number}");
    }
    for path in paths {
        assert_eq!(send("203.0.113.1", path).await, 429, "{path}");
        assert_ne!(send("203.0.113.2", path).await, 429, "{path}");
    }
    server.stop().await;
}
