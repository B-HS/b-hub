use axum::extract::State;

use crate::{
    iidx::{
        Iidx, Import, ImportStatus, Imported, Result,
        extract::{IidxViewer, Importer, LargeIidxJson},
    },
    response::Success,
};

pub async fn records(
    State(iidx): State<Iidx>,
    importer: Importer,
    LargeIidxJson(import): LargeIidxJson<Import>,
) -> Result<Success<Imported>> {
    let imported = iidx.import_records(&importer.account.id, importer.channel, import).await?;
    Ok(Success(imported))
}

pub async fn status(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<ImportStatus>> {
    Ok(Success(iidx.import_status(&viewer.account.id).await?))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use sqlx::QueryBuilder;

    use crate::iidx::testing::{EXTENSION, FREE, IidxServer, OWNER, Request};

    const CHARTS: usize = 250;
    const GENERATED_AT: &str = "2026-12-20T00:00:00.000Z";

    fn chart_id(index: usize) -> String {
        format!("chart-{index:032x}")
    }

    fn chart(index: usize) -> Value {
        json!({
            "chartId": chart_id(index), "title": format!("곡 {index}"), "difficulty": "A", "level": 12, "lamp": "HARD", "scoreGrade": "AA",
            "exScore": 3000, "missCount": 12
        })
    }

    fn player() -> Value {
        json!({ "djName": "TEST", "iidxId": "0000-0000", "danRank": "10", "djPoint": 1.5, "playCountSp": 3, "playCountDp": 0 })
    }

    fn body(charts: &[Value]) -> Value {
        json!({
            "version": 2, "kind": "iidx-rank-import", "generatedAt": GENERATED_AT, "gameVersion": 33, "style": 0, "player": player(),
            "notesRadar": null, "charts": charts
        })
    }

    fn with(name: &str, value: Value) -> Value {
        let mut body = body(&[chart(0)]);
        body[name] = value;
        body
    }

    fn send(session: &str, body: Value) -> Request {
        Request::post("/import/records").session(session).on_page().json(body)
    }

    async fn start(name: &str) -> (IidxServer, String) {
        let server = IidxServer::start(name).await;
        let mut insert = QueryBuilder::new("INSERT INTO iidx_chart (id, title, difficulty, version, normal_personal, hard_personal) ");
        insert.push_values(0..CHARTS, |mut row, index| {
            row.push_bind(chart_id(index))
                .push_bind(format!("곡 {index}"))
                .push("'A', '1', 0, 0");
        });
        insert.push(" ON DUPLICATE KEY UPDATE title = VALUES(title)");
        insert.build().execute(server.database()).await.unwrap();
        let page = server.sign_in(OWNER).await;
        (server, page)
    }

    async fn end_cooldown(server: &IidxServer) {
        server
            .run("UPDATE iidx_import SET created_at = created_at - INTERVAL 10 SECOND")
            .await;
    }

    async fn status(server: &IidxServer, session: &str) -> Value {
        let answer = server.send(&Request::get("/import/status").session(session)).await;
        assert_eq!(answer.status, 200);
        answer.body["data"]["latest"].clone()
    }

    /// How many records, entries of the history, imports and accounts with a revision there are.
    async fn rows(server: &IidxServer) -> [i64; 4] {
        let rows = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM iidx_record) AS "records!", (SELECT COUNT(*) FROM iidx_record_history) AS "history!",
                      (SELECT COUNT(*) FROM iidx_import) AS "imports!", (SELECT COUNT(*) FROM iidx_record_revision) AS "revisions!""#
        );
        let rows = rows.fetch_one(server.database()).await.unwrap();
        [rows.records, rows.history, rows.imports, rows.revisions]
    }

    #[tokio::test]
    async fn stores_everything_that_is_new() {
        let (server, page) = start("iidx_import").await;
        server
            .run(
                "INSERT INTO iidx_record (account_id, chart_id, lamp, memo, updated_at) VALUES
                 ('0a000000-0000-4000-8000-000000000001', 'chart-00000000000000000000000000000000', 'EASY', '메모', '2026-12-01'),
                 ('0a000000-0000-4000-8000-000000000002', 'chart-00000000000000000000000000000000', 'EASY', '메모', '2026-12-01'),
                 ('0a000000-0000-4000-8000-000000000001', 'chart-00000000000000000000000000000001', 'FAILED', '', '2026-12-20 00:00:00.001')",
            )
            .await;
        let mut charts: Vec<_> = (0..CHARTS).map(chart).collect();
        // The title of a chart decides when its id is unknown.
        charts[2]["chartId"] = json!(format!("chart-{}", "f".repeat(32)));
        charts.push(json!({
            "chartId": format!("chart-{}", "e".repeat(32)), "title": "없는 곡", "difficulty": "L", "level": 12, "lamp": "HARD", "scoreGrade": null,
            "exScore": null, "missCount": null
        }));
        let answer = server.send(&send(&page, body(&charts))).await;
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        let imported = answer.body["data"].clone();
        let changed = CHARTS - 1;
        assert_eq!(imported["changes"].as_array().unwrap().len(), changed);
        let expected = json!({
            "receivedCount": CHARTS + 1, "matchedCount": CHARTS, "changedCount": changed, "importId": 1, "channel": "file",
            "importedAt": imported["importedAt"], "changes": imported["changes"],
            "unmatched": [{ "title": "없는 곡", "difficulty": "L" }]
        });
        assert_eq!(imported.to_string(), expected.to_string());
        let change = |index: usize, previous: Option<&str>| json!({ "chartId": chart_id(index), "previousLamp": previous, "lamp": "HARD", "scoreGrade": "AA", "exScore": 3000 });
        assert_eq!(imported["changes"][0].to_string(), change(0, Some("EASY")).to_string());
        assert_eq!(imported["changes"][1], change(2, None));

        let changed = i64::try_from(changed).unwrap();
        assert_eq!(rows(&server).await, [changed + 2, changed, 1, 1]);
        let records = server.send(&Request::get("/records").session(&page)).await.body["data"]["records"].clone();
        assert_eq!(
            records[0],
            json!({ "chartId": chart_id(0), "lamp": "HARD", "scoreGrade": "AA", "exScore": 3000, "missCount": 12, "source": "eamusement", "memo": "메모", "updatedAt": GENERATED_AT })
        );
        // What was entered after the game was asked stays.
        assert_eq!((&records[1]["lamp"], &records[1]["source"]), (&json!("FAILED"), &json!("manual")));
        let foreign = sqlx::query!("SELECT lamp, source FROM iidx_record WHERE account_id = ?", FREE);
        let foreign = foreign.fetch_one(server.database()).await.unwrap();
        assert_eq!((foreign.lamp.as_str(), foreign.source.as_str()), ("EASY", "manual"));
        let entry = sqlx::query!("SELECT lamp, miss_count, source, import_id, recorded_at FROM iidx_record_history ORDER BY id LIMIT 1");
        let entry = entry.fetch_one(server.database()).await.unwrap();
        assert_eq!(
            (entry.lamp.as_str(), entry.miss_count, entry.source.as_str(), entry.import_id),
            ("HARD", Some(12), "eamusement", Some(1))
        );
        assert_eq!(entry.recorded_at.to_string(), imported["importedAt"].as_str().unwrap());

        // The same again is noted, but changes nothing.
        end_cooldown(&server).await;
        let answer = server.send(&send(&page, body(&charts))).await;
        assert_eq!(
            (&answer.body["data"]["changedCount"], &answer.body["data"]["changes"]),
            (&json!(0), &json!([]))
        );
        assert_eq!(rows(&server).await, [changed + 2, changed, 2, 1]);
        let revision = sqlx::query_scalar!("SELECT revision FROM iidx_record_revision");
        assert_eq!(revision.fetch_one(server.database()).await.unwrap(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_file_from_the_future_is_as_old_as_the_request() {
        let (server, page) = start("iidx_import_future").await;
        let answer = server
            .send(&send(&page, with("generatedAt", json!("9999-12-31T23:59:59.9999Z"))))
            .await;
        let records = server.send(&Request::get("/records").session(&page)).await;
        assert_eq!(records.body["data"]["records"][0]["updatedAt"], answer.body["data"]["importedAt"]);
        let generated_at = sqlx::query_scalar!("SELECT generated_at FROM iidx_import");
        let generated_at = generated_at.fetch_one(server.database()).await.unwrap();
        assert_eq!(generated_at.to_string(), "9999-12-31T23:59:59.999Z");
        server.stop().await;
    }

    #[tokio::test]
    async fn notes_which_way_the_records_came() {
        let (server, page) = start("iidx_import_channel").await;
        let request = || send(&page, body(&[chart(0)]));
        for (request, channel) in [
            (request(), "file"),
            (request().header("x-import-channel", "web"), "file"),
            (
                request().header("x-import-channel", "extension").header("x-viewer-id", OWNER),
                "extension",
            ),
            (request().header("origin", EXTENSION), "extension"),
            (request().session("hub-owner"), "file"),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, &answer.body["data"]["channel"]), (200, &json!(channel)));
            assert_eq!(status(&server, &page).await["channel"], channel);
            end_cooldown(&server).await;
        }
        // An extension is bound by everything else.
        for (request, expected) in [
            (request().session("unknown"), (401, "AUTH_REQUIRED")),
            (request().header("x-viewer-id", FREE), (409, "VIEWER_CHANGED")),
            (request().session("hub-looking"), (403, "IMPERSONATING")),
        ] {
            let answer = server.send(&request.header("origin", EXTENSION)).await;
            assert_eq!((answer.status, answer.code()), expected);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn waits_between_imports() {
        let (server, page) = start("iidx_import_cooldown").await;
        let (request, other) = (send(&page, body(&[chart(0)])), server.sign_in(FREE).await);
        let (first, second, other) = (request.clone(), request.clone(), send(&other, body(&[])));
        let (first, second, other) = tokio::join!(server.send(&first), server.send(&second), server.send(&other));
        let (stored, refused) = if first.status == 200 { (first, second) } else { (second, first) };
        assert_eq!((stored.status, other.status), (200, 200));
        assert_eq!((refused.status, refused.code()), (429, "IMPORT_COOLDOWN"));
        assert_eq!(refused.body["error"]["message"], "잠시 후 다시 시도해 주세요.");
        assert_eq!(rows(&server).await, [1, 1, 2, 1]);
        server
            .run("UPDATE iidx_import SET created_at = created_at - INTERVAL 5 SECOND")
            .await;
        assert_eq!(server.send(&request).await.code(), "IMPORT_COOLDOWN");
        end_cooldown(&server).await;
        assert_eq!(server.send(&request).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_nothing_when_something_goes_wrong() {
        let (server, page) = start("iidx_import_failure").await;
        let charts: Vec<_> = (0..CHARTS).map(chart).collect();
        let request = send(&page, body(&charts));
        server
            .run("ALTER TABLE iidx_record_history ADD CONSTRAINT reject_last CHECK (chart_id <> 'chart-000000000000000000000000000000f9')")
            .await;
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
        assert_eq!(rows(&server).await, [0; 4]);
        server.run("ALTER TABLE iidx_record_history DROP CONSTRAINT reject_last").await;
        assert_eq!(server.send(&request).await.status, 200);

        let read = Request::get("/import/status").session(&page);
        server.run("RENAME TABLE iidx_import TO iidx_away").await;
        let answer = server.send(&read).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
        server.server.state.app_databases.iidx.close().await;
        for request in [request, read] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (503, "AUTH_UNAVAILABLE"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_about_the_last_import() {
        let (server, page) = start("iidx_import_status").await;
        assert_eq!(status(&server, &page).await, Value::Null);
        let unknown = json!({ "djName": null, "iidxId": null, "danRank": null, "djPoint": null, "playCountSp": null, "playCountDp": null });
        let request = send(&page, with("player", unknown.clone())).header("x-import-channel", "extension");
        let first = server.send(&request).await;
        let latest = status(&server, &page).await;
        let expected = json!({
            "receivedCount": 1, "matchedCount": 1, "changedCount": 1, "importedAt": first.body["data"]["importedAt"], "channel": "extension",
            "player": unknown, "notesRadar": null
        });
        assert_eq!(latest.to_string(), expected.to_string());

        end_cooldown(&server).await;
        let radar = json!({ "NOTES": 128.45, "CHORD": null, "PEAK": 118.9, "CHARGE": 142.5, "SCRATCH": 0.1, "SOF-LAN": 124.1 });
        assert_eq!(server.send(&send(&page, with("notesRadar", radar.clone()))).await.status, 200);
        end_cooldown(&server).await;
        let mut empty = body(&[]);
        empty["player"] = Value::Null;
        assert_eq!(server.send(&send(&page, empty)).await.status, 200);
        // An import that could not read who played does not hide what an older one knew.
        let latest = status(&server, "hub-owner").await;
        assert_eq!((&latest["receivedCount"], &latest["channel"]), (&json!(0), &json!("file")));
        assert_eq!(latest["player"].to_string(), player().to_string());
        assert_eq!(latest["notesRadar"].to_string(), radar.to_string());
        assert_eq!(status(&server, "hub-admin").await, Value::Null);
        // Only the last of those that changed nothing stays, next to the one that knew the player.
        end_cooldown(&server).await;
        assert_eq!(server.send(&send(&page, body(&[]))).await.status, 200);
        let before = rows(&server).await[2];
        for _ in 0..2 {
            end_cooldown(&server).await;
            assert_eq!(server.send(&send(&page, body(&[]))).await.status, 200);
        }
        assert_eq!(rows(&server).await[2], before);
        for session in ["unknown", "hub-other"] {
            let answer = server.send(&Request::get("/import/status").session(session)).await;
            assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_everything_else() {
        let (server, page) = start("iidx_import_refusals").await;
        let request = send(&page, body(&[chart(0)]));
        let foreign = "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        for origin in ["https://evil.example.test", "null", "", foreign] {
            let answer = server.send(&request.clone().header("origin", origin)).await;
            assert_eq!((answer.status, answer.code()), (403, "ORIGIN_NOT_ALLOWED"), "{origin}");
        }
        for cookie in [
            format!("__Host-rbms.session={page}"),
            "better-auth.session_token=hub-session-owner".to_owned(),
            "__Host-iidx.session=hub-other".to_owned(),
        ] {
            let answer = server.send(&request.clone().header("cookie", &cookie)).await;
            assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"), "{cookie}");
        }
        for (request, expected) in [
            (request.clone().header("x-viewer-id", FREE), (409, "VIEWER_CHANGED")),
            (request.clone().session("hub-looking"), (403, "IMPERSONATING")),
            (
                request.clone().header("content-type", "text/plain"),
                (415, "UNSUPPORTED_MEDIA_TYPE"),
            ),
            (request.clone().text("{"), (400, "MALFORMED_JSON")),
            (send(&page, with("version", json!(1))), (400, "INVALID_INPUT")),
            (send(&page, with("style", json!(1))), (400, "UNSUPPORTED_STYLE")),
            (
                send(&page, with("memo", json!("a".repeat(2 * 1024 * 1024)))),
                (413, "PAYLOAD_TOO_LARGE"),
            ),
            (
                send(&page, with("memo", json!("a".repeat(2 * 1024 * 1024 - 1024)))),
                (400, "INVALID_INPUT"),
            ),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected);
        }
        assert_eq!(rows(&server).await, [0; 4]);
        server.stop().await;
    }
}
