use axum::extract::State;

use crate::{
    iidx::{
        Checker, Iidx, Record, RecordInput, Result,
        extract::{IidxJson, IidxViewer, IidxWriter},
    },
    response::Success,
};

pub async fn list(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<Checker>> {
    Ok(Success(iidx.records(&viewer.account.id).await?))
}

pub async fn save(
    State(iidx): State<Iidx>,
    IidxWriter(viewer): IidxWriter,
    IidxJson(input): IidxJson<RecordInput>,
) -> Result<Success<Record>> {
    Ok(Success(iidx.save_record(&viewer.account.id, &input).await?))
}

/// The original kept copies of the records, which this address threw away. The pages still ask for it.
pub async fn refresh(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter) -> Result<Success<Checker>> {
    Ok(Success(iidx.records(&viewer.account.id).await?))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use sqlx::MySqlPool;

    use crate::{
        iidx::{
            RecordInput,
            testing::{ADMIN, EXTENSION, FREE, IidxServer, OWNER, Request, fill},
        },
        time::Timestamp,
    };

    const CHART: &str = "chart-11111111111111111111111111111111";
    const OTHER_CHART: &str = "chart-00000000000000000000000000000000";

    fn save(session: &str, body: Value) -> Request {
        Request::patch("/records").session(session).on_page().json(body)
    }

    fn refresh(session: &str) -> Request {
        Request::post("/cache/refresh").session(session).on_page()
    }

    async fn read(server: &IidxServer, session: &str) -> Value {
        let answer = server.send(&Request::get("/records").session(session)).await;
        assert_eq!(answer.status, 200);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        answer.body["data"].clone()
    }

    /// The results in the history of an account, from the first one.
    async fn history(database: &MySqlPool, account_id: &str) -> Vec<(String, Option<String>, Option<i64>, String)> {
        let rows = sqlx::query!(
            "SELECT lamp, score_grade, ex_score, source FROM iidx_record_history WHERE account_id = ? ORDER BY id",
            account_id
        );
        let rows = rows.fetch_all(database).await.unwrap().into_iter();
        rows.map(|row| (row.lamp, row.score_grade, row.ex_score, row.source)).collect()
    }

    async fn revision(database: &MySqlPool, account_id: &str) -> Option<(i32, Option<Timestamp>)> {
        let row = sqlx::query!(
            "SELECT revision, updated_at FROM iidx_record_revision WHERE account_id = ?",
            account_id
        );
        row.fetch_optional(database)
            .await
            .unwrap()
            .map(|row| (row.revision, row.updated_at))
    }

    #[tokio::test]
    async fn stores_what_somebody_enters() {
        let server = IidxServer::start("iidx_records").await;
        let page = server.sign_in(OWNER).await;
        assert_eq!(read(&server, &page).await, json!({ "userId": OWNER, "records": [] }));
        let body = json!({ "chartId": CHART, "lamp": "EASY", "memo": "연습 ", "scoreGrade": "AA", "exScore": 1, "source": "eamusement" });
        let answer = server.send(&save(&page, body)).await;
        assert_eq!(
            (answer.status, &answer.headers["cache-control"]),
            (200, &"private, no-store".parse().unwrap())
        );
        let first = answer.body["data"].clone();
        let expected = json!({
            "chartId": CHART, "lamp": "EASY", "scoreGrade": "AA", "exScore": null, "missCount": null, "source": "manual", "memo": "연습 ",
            "updatedAt": first["updatedAt"]
        });
        assert_eq!(first.to_string(), expected.to_string());
        assert_eq!(
            revision(server.database(), OWNER).await.unwrap().1.unwrap().to_string(),
            first["updatedAt"].as_str().unwrap()
        );

        // What is left out stays, and only `null` takes the grade away.
        let saved = server.send(&save(&page, json!({ "chartId": CHART, "lamp": "HARD" }))).await.body["data"].clone();
        assert_eq!(
            (&saved["lamp"], &saved["scoreGrade"], &saved["memo"]),
            (&json!("HARD"), &json!("AA"), &json!("연습 "))
        );
        let cleared = json!({ "chartId": CHART, "lamp": "HARD", "scoreGrade": null, "memo": "" });
        let saved = server.send(&save(&page, cleared)).await.body["data"].clone();
        assert_eq!((&saved["scoreGrade"], &saved["memo"]), (&Value::Null, &json!("")));
        let row = |lamp: &str, grade: Option<&str>| (lamp.to_owned(), grade.map(str::to_owned), None, "manual".to_owned());
        assert_eq!(
            history(server.database(), OWNER).await,
            [row("EASY", Some("AA")), row("HARD", Some("AA")), row("HARD", None)]
        );

        // Records are in the order of the ids, and belong to nobody else.
        let other = server
            .send(&save("hub-owner", json!({ "chartId": OTHER_CHART, "lamp": "NO_PLAY" })))
            .await;
        assert_eq!(other.status, 200);
        assert_eq!(
            read(&server, &page).await,
            json!({ "userId": OWNER, "records": [other.body["data"], saved] })
        );
        // Without a result there is no history, but the record is there.
        assert_eq!(history(server.database(), OWNER).await.len(), 3);
        assert_eq!(revision(server.database(), OWNER).await.unwrap().0, 4);
        assert_eq!(read(&server, "hub-admin").await, json!({ "userId": ADMIN, "records": [] }));
        assert_eq!(server.send(&refresh(&page)).await.body["data"], read(&server, &page).await);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_note_alone_leaves_the_result_as_it_was_imported() {
        let server = IidxServer::start("iidx_records_note").await;
        let page = server.sign_in(OWNER).await;
        server
            .run(
                "INSERT INTO iidx_record (account_id, chart_id, lamp, score_grade, ex_score, miss_count, source, updated_at) VALUES
                 ('0a000000-0000-4000-8000-000000000001', 'chart-11111111111111111111111111111111', 'HARD', 'AA', 3000, 0, 'eamusement', '2026-12-01')",
            )
            .await;
        let saved = server
            .send(&save(&page, json!({ "chartId": CHART, "lamp": "HARD", "memo": "메모" })))
            .await;
        let saved = &saved.body["data"];
        assert_eq!(
            (&saved["source"], &saved["exScore"], &saved["memo"]),
            (&json!("eamusement"), &json!(3000), &json!("메모"))
        );
        assert!(saved["updatedAt"].as_str().unwrap() > "2026-12-01T00:00:00.000Z");
        assert_eq!(history(server.database(), OWNER).await, []);
        assert_eq!(revision(server.database(), OWNER).await.unwrap().0, 1);

        let saved = server.send(&save(&page, json!({ "chartId": CHART, "lamp": "EX_HARD" }))).await;
        let saved = &saved.body["data"];
        assert_eq!(
            (&saved["source"], &saved["missCount"], &saved["memo"]),
            (&json!("manual"), &json!(0), &json!("메모"))
        );
        assert_eq!(read(&server, &page).await["records"], json!([saved]));
        let entry = ("EX_HARD".to_owned(), Some("AA".to_owned()), Some(3000), "manual".to_owned());
        assert_eq!(history(server.database(), OWNER).await, [entry]);
        server.stop().await;
    }

    /// The original stored one after another. Here, two requests could decide by the same record.
    #[tokio::test]
    async fn requests_at_the_same_time_lose_nothing() {
        let server = IidxServer::start("iidx_records_race").await;
        let page = server.sign_in(OWNER).await;
        let lamps = ["EASY", "CLEAR", "HARD", "EX_HARD"];
        let requests: Vec<_> = (0..20)
            .map(|number| match number {
                7 => save(&page, json!({ "chartId": CHART, "lamp": "HARD", "memo": "남을 메모" })),
                13 => save(&page, json!({ "chartId": CHART, "lamp": "HARD", "scoreGrade": "AAA" })),
                _ => save(&page, json!({ "chartId": CHART, "lamp": lamps[number % 4] })),
            })
            .collect();
        let answers = futures_util::future::join_all(requests.iter().map(|request| server.send(request))).await;
        assert!(answers.iter().all(|answer| answer.status == 200));

        let record = read(&server, &page).await["records"][0].clone();
        assert_eq!((&record["memo"], &record["scoreGrade"]), (&json!("남을 메모"), &json!("AAA")));
        let history = history(server.database(), OWNER).await;
        let results: Vec<_> = history.iter().map(|(lamp, grade, ..)| (lamp, grade)).collect();
        // Every entry differs from the one before, and the last one is what is recorded now.
        assert!(results.windows(2).all(|pair| pair[0] != pair[1]), "{results:?}");
        let (lamp, grade) = results.last().unwrap();
        assert_eq!((json!(lamp), json!(grade)), (record["lamp"].clone(), record["scoreGrade"].clone()));
        assert_eq!(revision(server.database(), OWNER).await.unwrap().0, 20);
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_nobody_may_store() {
        let server = IidxServer::start("iidx_records_refusals").await;
        let page = server.sign_in(OWNER).await;
        server
            .run("UPDATE iidx_chart SET is_active = FALSE WHERE id = 'chart-00000000000000000000000000000000'")
            .await;
        let body = json!({ "chartId": CHART, "lamp": "HARD" });
        for request in [save(&page, body.clone()), refresh(&page)] {
            for origin in ["https://evil.example.test", "null", "", EXTENSION] {
                let answer = server.send(&request.clone().header("origin", origin)).await;
                assert_eq!((answer.status, answer.code()), (403, "ORIGIN_NOT_ALLOWED"), "{origin}");
            }
            let answer = server.send(&request.clone().header("x-viewer-id", FREE)).await;
            assert_eq!((answer.status, answer.code()), (409, "VIEWER_CHANGED"));
            for cookie in [
                format!("__Host-rbms.session={page}"),
                "better-auth.session_token=hub-session-owner".to_owned(),
                "__Host-iidx.session=hub-other".to_owned(),
                "__Host-iidx.session=unknown".to_owned(),
            ] {
                let answer = server.send(&request.clone().header("cookie", &cookie)).await;
                assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"), "{cookie}");
            }
            let answer = server.send(&request.session("hub-looking")).await;
            assert_eq!((answer.status, answer.code()), (403, "IMPERSONATING"));
        }
        for session in ["unknown", "hub-other"] {
            let answer = server.send(&Request::get("/records").session(session)).await;
            assert_eq!((answer.status, answer.code()), (401, "AUTH_REQUIRED"));
        }
        for (body, code) in [
            (json!({ "chartId": CHART, "lamp": "NONE" }), "INVALID_INPUT"),
            (json!([body]), "INVALID_INPUT"),
            (
                json!({ "chartId": format!("chart-{}", "b".repeat(32)), "lamp": "HARD" }),
                "CHART_UNAVAILABLE",
            ),
            (json!({ "chartId": OTHER_CHART, "lamp": "HARD" }), "CHART_UNAVAILABLE"),
        ] {
            let answer = server.send(&save(&page, body)).await;
            assert_eq!((answer.status, answer.code()), (400, code));
        }
        let answer = server.send(&save(&page, body.clone()).text("{")).await;
        assert_eq!((answer.status, answer.code()), (400, "MALFORMED_JSON"));
        let answer = server.send(&save(&page, body.clone()).header("content-type", "text/plain")).await;
        assert_eq!((answer.status, answer.code()), (415, "UNSUPPORTED_MEDIA_TYPE"));
        let large = json!({ "chartId": CHART, "lamp": "HARD", "more": "a".repeat(4096) });
        let answer = server.send(&save(&page, large)).await;
        assert_eq!((answer.status, answer.code()), (413, "PAYLOAD_TOO_LARGE"));

        // The account was deleted after somebody was found to be signed in.
        let input: RecordInput = serde_json::from_value(body.clone()).unwrap();
        let refusal = server.iidx().save_record("0a000000-0000-4000-8000-00000000000f", &input).await;
        assert_eq!(refusal.unwrap_err().code(), "AUTH_REQUIRED");
        assert_eq!(read(&server, &page).await["records"], json!([]));
        assert_eq!(revision(server.database(), OWNER).await, None);
        let answer = server.send(&save(&page, body).header("x-viewer-id", OWNER)).await;
        assert_eq!(answer.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_nothing_when_something_goes_wrong() {
        let server = IidxServer::start("iidx_records_failure").await;
        let page = server.sign_in(OWNER).await;
        server.run("RENAME TABLE iidx_record_revision TO iidx_away").await;
        let request = save(&page, json!({ "chartId": CHART, "lamp": "HARD" }));
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
        assert_eq!(read(&server, &page).await["records"], json!([]));
        assert_eq!(history(server.database(), OWNER).await, []);
        server.run("RENAME TABLE iidx_away TO iidx_record_revision").await;

        // One value that nobody knows makes all of them unreadable, as in the original.
        fill(server.database(), OWNER).await;
        assert_eq!(read(&server, &page).await["records"][0]["chartId"], "chart-1");
        server.run("UPDATE iidx_record SET lamp = 'BEST'").await;
        let answer = server.send(&Request::get("/records").session(&page)).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));

        server.server.state.app_databases.iidx.close().await;
        for request in [request, refresh(&page), Request::get("/records").session(&page)] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), (503, "AUTH_UNAVAILABLE"));
        }
        server.stop().await;
    }
}
