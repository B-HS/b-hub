use serde_json::{Value, json};
use sqlx::{query, raw_sql};

use super::{refresh::Reason, testing::Publisher, *};
use crate::{
    golden,
    rbms::{
        limits::Limit,
        testing::{FREE_TOKEN, GameServer, PUBLIC_URL, Request},
    },
    time::Timestamp,
};

/// What everybody can read of a table.
fn describe(table: &Table) -> Value {
    json!({
        "summary": table.summary(),
        "detail": table.detail(),
        "header": table.standard_header("https://rbms.example.test"),
        "data": std::str::from_utf8(&table.standard_data()).unwrap(),
        "etag": table.etag(),
    })
}

#[test]
fn shows_the_bundled_table_like_the_original() {
    let [(_, expected)] = golden::cases(include_str!("../../../tools/compare/golden/rbms/bundled-table.json"))
        .try_into()
        .unwrap();
    let mut described = describe(&INSANE1);
    described["detail"] = sha256(json::to_string(&described["detail"]).as_bytes()).into();
    described["data"] = sha256(described["data"].as_str().unwrap().as_bytes()).into();
    assert_eq!(json::to_string(&described), json::to_string(&expected));
}

#[test]
fn comes_with_the_table_as_it_was_published() {
    let source: Value = serde_json::from_str(include_str!("../../../assets/rbms/tables/insane1/source.json")).unwrap();
    for (file, name) in [(INSANE1_HEADER, "header_file_sha256"), (INSANE1_DATA, "data_file_sha256")] {
        assert_eq!(sha256(file.as_bytes()), source["snapshot"][name], "{name}");
    }
    assert_eq!(INSANE1.entries.len(), source["snapshot"]["entries"]);
}

#[test]
fn reads_headers_like_the_original() {
    let source = &REMOTE_TABLES[0];
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-header.json")) {
        let read = published::Header::read(input.as_str().unwrap().as_bytes()).and_then(|header| header.check(source));
        match read {
            Ok(address) => assert_eq!(json!({ "dataUrl": address.as_str() }), output, "{input}"),
            Err(reason) => assert_eq!(<&str>::from(reason), output, "{input}"),
        }
    }
    assert_eq!(published::Header::read(b"{\"name\":\"\xff\"}").err(), Some(Reason::NotJson));
}

#[test]
fn reads_entries_like_the_original() {
    let header = published::Header::read(br#"{ "name": "a", "symbol": "", "data_url": "x" }"#)
        .ok()
        .unwrap();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-entries.json")) {
        let read = published::read_entries(input.as_str().unwrap().as_bytes());
        let read = read.and_then(|entries| published::refuse_duplicates(&entries).map(|()| entries));
        let entries = match read {
            Ok(entries) => entries,
            Err(reason) => {
                assert_eq!(<&str>::from(reason), output, "{input}");
                continue;
            }
        };
        assert_eq!(json!(header.level_order(&entries)), output["levels"], "{input}");
        let expected: Vec<TableEntry> = serde_json::from_value(output["entries"].clone()).unwrap();
        assert_eq!(entries, expected, "{input}");
    }
}

#[test]
fn shows_copies_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-copy.json")) {
        let content = |name: &str| input[name].as_str().unwrap().as_bytes();
        let stored = copy::StoredCopy {
            version: CopyVersion {
                table_id: "stella-st".to_owned(),
                header_sha256: sha256(content("header")),
                data_sha256: sha256(content("data")),
                fetched_at: input["fetchedAt"].as_i64().unwrap(),
                checked_at: input["checkedAt"].as_i64().unwrap(),
            },
            header_gz: copy::compress(content("header")).unwrap(),
            data_gz: copy::compress(content("data")).unwrap(),
        };
        let described = copy::read(&REMOTE_TABLES[0], &stored).map_or(Value::Null, |table| describe(&table));
        assert_eq!(json::to_string(&described), json::to_string(&output));
    }
}

#[test]
fn shows_excluded_charts_like_the_original() {
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/blocked-table.json")) {
        let text = |chart: &Value, name: &str| chart[name].as_str().unwrap().to_owned();
        let charts = input["charts"].as_array().unwrap().iter().map(|chart| blocked::BlockedChart {
            md5: text(chart, "md5"),
            source_id: text(chart, "sourceId"),
            source_label: text(chart, "sourceLabel"),
            path: text(chart, "path"),
        });
        let charts: Vec<_> = charts.collect();
        let version = BlockedVersion {
            charts: i64::try_from(charts.len()).unwrap(),
            last_added_at: Timestamp::from_millis(input["lastAddedAt"].as_i64().unwrap()),
        };
        let described = blocked::table_of(charts, version).map_or(Value::Null, |table| describe(&table));
        assert_eq!(json::to_string(&described), json::to_string(&output));
    }
}

#[tokio::test]
async fn serves_tables_to_pages_and_games() {
    let server = GameServer::start("rbms_tables").await;
    let rbms = server.rbms();
    for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/rbms/table-search.json")) {
        assert_eq!(json!(rbms.search_tables(input.as_str().unwrap())), output, "{input}");
    }
    let first = &rbms.bundled_table().unwrap().entries[0];
    let text = ChartText {
        title: &first.title,
        artist: &first.artist,
    };
    assert_eq!(rbms.table_text(&first.md5), Some(text));
    assert_eq!(rbms.table_text(&"0".repeat(32)), None);

    let ids = async || {
        let answer = server.send(&Request::get("/fe/tables")).await;
        assert_eq!(
            answer.headers["cache-control"],
            "public, max-age=300, s-maxage=3600, stale-while-revalidate=86400"
        );
        let tables = answer.body["data"].as_array().unwrap().clone();
        let ids = tables.iter().map(|table| table["id"].as_str().unwrap().to_owned());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids().await, ["insane1"]);
    let publisher = Publisher::start().await;
    publisher
        .application(&server)
        .refresh_tables(RefreshOptions::default())
        .await
        .unwrap();
    raw_sql(
        "INSERT INTO rbms_chart_blocklist (sha256, md5, source_id, source_label, path, created_at) VALUES
             (REPEAT('1', 64), REPEAT('1', 32), 'b', 'B', 'x/b.bms', '2026-11-24'),
             (REPEAT('2', 64), REPEAT('2', 32), 'a', 'A', 'x/a.bms', '2026-11-25 23:59:59.999')",
    )
    .execute(server.database())
    .await
    .unwrap();
    assert_eq!(ids().await, ["insane1", "stella-st", "stella-sl", "blocked"]);

    for id in ["insane1", "stella-st", "stella-sl", "blocked"] {
        let table = rbms.table(id).await.unwrap().unwrap();
        let answer = server.send(&Request::get(&format!("/fe/tables/{id}"))).await;
        assert_eq!((answer.status, &answer.body["data"]), (200, &json!(table.detail())));
        let answer = server.send(&Request::get(&format!("/tables/{id}/header.json"))).await;
        assert_eq!(answer.body["data_url"], format!("{PUBLIC_URL}/tables/{id}/data.json"));
        for (name, value) in [
            ("content-type", "application/json; charset=utf-8"),
            ("cache-control", "public, max-age=3600, s-maxage=3600, stale-while-revalidate=86400"),
            ("access-control-allow-origin", "*"),
        ] {
            assert_eq!(answer.headers[name], value);
        }

        let address = format!("http://{}/api/rbms/tables/{id}/data.json", server.server.address);
        let answer = reqwest::get(&address).await.unwrap();
        let headers = answer.headers().clone();
        assert_eq!(headers["etag"], table.etag().as_str());
        assert_eq!(headers["content-type"], "application/json; charset=utf-8");
        assert_eq!(headers["access-control-allow-origin"], "*");
        assert_eq!(answer.bytes().await.unwrap(), table.standard_data());
        let unquoted = table.etag().replace('"', "");
        for (known, status) in [(table.etag(), 304), (format!("W/{}", table.etag()), 200), (unquoted, 200)] {
            let answer = reqwest::Client::new().get(&address).header("if-none-match", known).send();
            let answer = answer.await.unwrap();
            assert_eq!(answer.status(), status);
            assert_eq!(answer.headers()["etag"], table.etag().as_str());
            assert_eq!(answer.bytes().await.unwrap().is_empty(), status == 304);
        }
    }
    let blocked = rbms.table("blocked").await.unwrap().unwrap();
    assert_eq!(
        (blocked.last_update.as_str(), &blocked.levels),
        ("2026-11-25", &vec!["A".to_owned(), "B".to_owned()])
    );

    for path in [
        "/fe/tables/nothing",
        "/fe/tables/Insane1",
        "/fe/tables/-insane1",
        "/fe/tables/%ED%95%9C",
        "/tables/nothing/header.json",
        "/tables/nothing/data.json",
        "/tables/INSANE1/data.json",
    ] {
        let answer = server.send(&Request::get(path)).await;
        assert_eq!((answer.status, answer.code()), (404, "IR_TABLE_NOT_FOUND"), "{path}");
    }
    server.stop().await;
}

#[tokio::test]
async fn reads_a_copy_again_only_after_it_has_changed() {
    let server = GameServer::start("rbms_table_memory").await;
    let rbms = server.rbms();
    let publisher = Publisher::start().await;
    publisher
        .application(&server)
        .refresh_tables(RefreshOptions::default())
        .await
        .unwrap();
    let stella = async || rbms.table("stella-st").await.unwrap();
    let first = stella().await.unwrap();
    assert!(Arc::ptr_eq(&first, &stella().await.unwrap()));

    let checked = query!("UPDATE rbms_table_snapshot SET checked_at = checked_at + 5 WHERE table_id = 'stella-st'");
    checked.execute(server.database()).await.unwrap();
    let source = |table: &Table| json!(table.summary())["source"]["checked_at"].as_i64().unwrap();
    assert_eq!(source(&stella().await.unwrap()), source(&first) + 5);

    let broken = query!("UPDATE rbms_table_snapshot SET data_gz = 'broken', checked_at = 1 WHERE table_id = 'stella-st'");
    broken.execute(server.database()).await.unwrap();
    let ids: Vec<_> = rbms.tables().await.unwrap().iter().map(|table| table.id.clone()).collect();
    assert_eq!(ids, ["insane1", "stella-sl"]);
    raw_sql("DELETE FROM rbms_table_snapshot").execute(server.database()).await.unwrap();
    assert_eq!(rbms.tables().await.unwrap().len(), 1);
    server.stop().await;
}

#[tokio::test]
async fn shows_players_their_own_records() {
    let server = GameServer::start("rbms_table_records").await;
    let md5s: Vec<&str> = INSANE1.entries.iter().take(4).map(|entry| entry.md5.as_str()).collect();
    for (index, md5) in md5s.iter().enumerate() {
        let sha256 = format!("{index:064x}");
        let chart = query!("INSERT INTO rbms_chart (sha256, md5, notes) VALUES (?, ?, 100)", sha256, md5);
        chart.execute(server.database()).await.unwrap();
    }
    // The chart, whether the turntable was automatic, and then the lamp, the grade, the points and the misses.
    let bests: [(usize, &str, bool, i8, i8, i32, i32); 8] = [
        (0, "rbms-user-owner", false, 4, 0, 150, 5),
        (0, "rbms-user-owner", true, 3, 2, 199, 0),
        (1, "rbms-user-owner", false, 3, 0, 150, 5),
        (1, "rbms-user-owner", true, 3, 2, 100, 9),
        (2, "rbms-user-owner", false, 3, 2, 100, 5),
        (2, "rbms-user-owner", true, 3, 2, 100, 5),
        (3, "rbms-user-owner", true, 3, 2, 100, 4),
        (3, "rbms-user-free", false, 10, 0, 200, 0),
    ];
    for (index, (chart, account, scratch_auto, clear, grade, ex_score, minbp)) in bests.into_iter().enumerate() {
        let (chart, id) = (format!("{chart:064x}"), format!("sc_{index}"));
        query!(
            "INSERT INTO rbms_score (id, account_id, chart_sha256, notes, played_at) VALUES (?, ?, ?, 100, ?)",
            id,
            account,
            chart,
            1000 + i64::try_from(index).unwrap()
        )
        .execute(server.database())
        .await
        .unwrap();
        query!(
            "INSERT INTO rbms_chart_best (chart_sha256, account_id, score_id, clear, assist_grade, ex_score, minbp, max_combo, scratch_auto)
             VALUES (?, ?, ?, ?, ?, ?, ?, 77, ?)",
            chart,
            account,
            id,
            clear,
            grade,
            ex_score,
            minbp,
            scratch_auto
        )
        .execute(server.database())
        .await
        .unwrap();
    }
    let path = "/fe/tables/insane1/records";
    let session = server.sign_in("rbms-user-owner").await;
    for session in [session.as_str(), "hub-owner"] {
        let answer = server.send(&Request::get(path).session(session)).await;
        assert_eq!(
            (answer.status, &answer.headers["cache-control"]),
            (200, &"private, no-store".parse().unwrap())
        );
        assert_eq!(answer.body["data"]["table_id"], "insane1");
        let records = &answer.body["data"]["records"];
        assert_eq!(records.as_object().unwrap().len(), 4);
        assert_eq!(
            records[md5s[0]],
            json!({ "clear": "Easy", "assist_grade": 0, "ex_score": 150, "minbp": 5, "max_combo": 77, "total_notes": 100, "played_at": 1000, "scratch_auto": false })
        );
        let automatic: Vec<_> = md5s.iter().map(|md5| records[md5]["scratch_auto"].as_bool().unwrap()).collect();
        assert_eq!(automatic, [false, true, false, true]);
    }
    let other = server.send(&Request::get(path).session("hub-admin")).await;
    assert_eq!(other.body["data"]["records"], json!({}));

    let foreign_cookie = format!("__Host-iidx.session={session}; trip.session={session}");
    for (request, status, code) in [
        (Request::get(path), 401, "UNAUTHORIZED"),
        (Request::get(path).token(FREE_TOKEN), 401, "UNAUTHORIZED"),
        (Request::get(path).header("cookie", &foreign_cookie), 401, "UNAUTHORIZED"),
        (Request::get(path).session("hub-other"), 409, "GAME_ACCOUNT_REQUIRED"),
        (
            Request::get("/fe/tables/nothing/records").session("hub-owner"),
            404,
            "IR_TABLE_NOT_FOUND",
        ),
        (Request::get("/fe/tables/Nothing/records"), 401, "UNAUTHORIZED"),
    ] {
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (status, code));
    }
    server.stop().await;
}

#[tokio::test]
async fn limits_how_often_tables_are_read() {
    let server = GameServer::start("rbms_table_limits").await;
    let rbms = server.rbms();
    for _ in 0..30 {
        rbms.limits.count(Limit::TableRecords, "rbms-user-owner").unwrap();
    }
    let records = Request::get("/fe/tables/insane1/records");
    assert_eq!(server.send(&records.clone().session("hub-owner")).await.code(), "RATE_LIMITED");
    assert_eq!(server.send(&records.session("hub-admin")).await.status, 200);
    let visitor = Request::get("/fe/tables").of_client("203.0.113.9");
    for _ in 0..119 {
        rbms.limits.count(Limit::PublicRead, "203.0.113.9").unwrap();
    }
    assert_eq!(server.send(&visitor).await.status, 200);
    assert_eq!(server.send(&visitor).await.status, 429);
    // Other games read the standard files as often as they like.
    let standard = Request::get("/tables/insane1/header.json").of_client("203.0.113.9");
    assert_eq!(server.send(&standard).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn lets_administrators_store_tables() {
    let server = GameServer::start("rbms_registered").await;
    raw_sql(
        "INSERT INTO rbms_course (course_hash, name, lntype, `constraint`, trophy, extra) VALUES
             ('course-a', '코스', 1, '[\"grade\"]', '[{\"name\": \"gold\", \"scorerate\": 80.0, \"smissrate\": 1.5}]', '{\"b\": 1.0}'),
             ('course-b', '빈 코스', 0, NULL, NULL, NULL);
         INSERT INTO rbms_course_chart (course_hash, position, chart_sha256, md5) VALUES
             ('course-a', 1, REPEAT('ab', 32), ''), ('course-a', 0, '', REPEAT('cd', 16))",
    )
    .execute(server.database())
    .await
    .unwrap();
    let store = |body: Value| Request::post("/tables").session("hub-admin").on_page().json(body);
    let (known, unknown) = ("ab".repeat(32), "01".repeat(32));
    let table = json!({
        "id": "mine", "name": "내 표", "url": "https://example.test",
        "folders": [
            { "name": "2", "charts": [{ "sha256": known }, { "sha256": unknown, "md5": "ff" }, { "md5": "ee" }] },
            { "name": "1" },
        ],
        "courses": [{ "course_hash": "course-b" }, { "course_hash": "course-a" }, { "course_hash": "course-c" }],
        "extra": { "b": 2.0, "long": [1.5, null] },
    });
    let answer = server.send(&store(table)).await;
    let first = json!({
        "id": "mine", "name": "내 표", "url": "https://example.test",
        "folders": [
            { "name": "2", "charts": [{ "md5": "", "sha256": unknown }, { "md5": "ab".repeat(16), "sha256": known }] },
            { "name": "1", "charts": [] },
        ],
        "courses": [
            {
                "course_hash": "course-a", "name": "코스", "lntype": 1,
                "charts": [{ "md5": "cd".repeat(16), "sha256": "" }, { "md5": "ab".repeat(16), "sha256": known }],
                "constraint": ["grade"], "trophy": [{ "name": "gold", "scorerate": 80, "smissrate": 1.5 }], "extra": { "b": 1 },
            },
            { "course_hash": "course-b", "name": "빈 코스", "lntype": 0, "charts": [], "constraint": [], "trophy": [], "extra": {} },
        ],
        "extra": { "b": 2, "long": [1.5, null] },
    });
    assert_eq!((answer.status, &answer.body), (200, &first));
    assert_eq!(server.send(&Request::get("/tables/mine")).await.body, first);

    // A course that two tables have is in both of them twice when all are listed.
    let other = json!({ "id": "another", "courses": [{ "course_hash": "course-a" }] });
    assert_eq!(server.send(&store(other)).await.status, 200);
    let listed = server.send(&Request::get("/tables")).await.body;
    let hashes = |table: &Value| -> Vec<String> {
        let courses = table["courses"].as_array().unwrap().iter();
        courses.map(|course| course["course_hash"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!((&listed[0]["id"], &listed[1]["id"]), (&json!("another"), &json!("mine")));
    assert_eq!(hashes(&listed[0]), ["course-a", "course-a"]);
    assert_eq!(listed[0]["courses"][0], first["courses"][0]);
    assert_eq!(hashes(&listed[1]), ["course-a", "course-a", "course-b"]);

    let replaced = server
        .send(&store(json!({ "id": "mine", "folders": [{ "name": "새 폴더" }] })))
        .await;
    let expected = json!({
        "id": "mine", "name": "", "url": null, "folders": [{ "name": "새 폴더", "charts": [] }], "courses": [], "extra": {},
    });
    assert_eq!((replaced.status, replaced.body), (200, expected));

    // The original cannot store a chart twice either, and the name has changed by then.
    let twice = json!({ "id": "mine", "name": "두 번", "folders": [{ "charts": [{ "sha256": known }, { "sha256": known }] }] });
    assert_eq!(server.send(&store(twice)).await.code(), "INTERNAL_ERROR");
    let kept = server.send(&Request::get("/tables/mine")).await.body;
    assert_eq!((&kept["name"], &kept["folders"][0]["name"]), (&json!("두 번"), &json!("새 폴더")));
    let answer = server.send(&Request::get("/tables/nothing")).await;
    assert_eq!((answer.status, answer.code()), (404, "IR_TABLE_NOT_FOUND"));
    assert_eq!(
        server.send(&Request::get("/fe/tables")).await.body["data"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    server.stop().await;
}

#[tokio::test]
async fn nobody_else_stores_tables() {
    let server = GameServer::start("rbms_registered_guard").await;
    let body = json!({ "id": "mine" });
    let store = || Request::post("/tables").on_page().json(body.clone());
    let page = server.sign_in("rbms-user-admin").await;
    let long = json!({ "id": "mine", "extra": { "a": "a".repeat(5 * 1024 * 1024) } });
    for (request, status, code) in [
        (store(), 401, "UNAUTHORIZED"),
        (store().session("hub-owner"), 403, "FORBIDDEN"),
        (store().session(&page), 403, "FORBIDDEN"),
        (store().token("rbms_token-of-the-admin"), 401, "UNAUTHORIZED"),
        (store().token("hub-admin"), 401, "UNAUTHORIZED"),
        (store().header("cookie", "__Host-iidx.session=hub-admin"), 401, "UNAUTHORIZED"),
        (
            store().session("hub-admin").header("origin", "https://evil.example.test"),
            403,
            "FORBIDDEN",
        ),
        (store().session("hub-admin").text("{"), 400, "VALIDATION_ERROR"),
        (store().session("hub-admin").json(json!({ "id": "" })), 400, "VALIDATION_ERROR"),
        (store().session("hub-admin").json(long), 413, "IR_PAYLOAD_TOO_LARGE"),
    ] {
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (status, code));
    }
    assert_eq!(server.send(&Request::get("/tables")).await.body, json!([]));
    server.stop().await;
}
