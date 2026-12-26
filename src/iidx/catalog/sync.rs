use std::{
    str::{Utf8Error, from_utf8},
    sync::{Arc, Mutex, PoisonError},
};

use chrono::TimeDelta;
use reqwest::{StatusCode, header::USER_AGENT};
use sqlx::QueryBuilder;
use tokio::{sync::watch, try_join};

use super::{Catalog, CatalogSource, HARD_SHEET, INTRO_SHEET, NORMAL_SHEET, ParseError, SOURCE_ID, parse, read_source, sheet_url};
use crate::{
    domain::Domain,
    error::retry_locked,
    heavy::{self, Busy, Lane},
    iidx::Iidx,
    outbound,
    time::Timestamp,
};

const TASK: &str = "iidx-catalog";
const AGENT: &str = "hub-iidx/1.0";
const MAX_SHEET_BYTES: usize = 1_000_000;
/// How long after an attempt the next one has to wait, even if the first one failed.
const COOLDOWN: TimeDelta = TimeDelta::minutes(1);

type SyncResult = Result<CatalogSource, Arc<SyncError>>;

/// The synchronization that is going on, for everybody else who asks for one meanwhile.
#[derive(Clone, Default)]
pub struct Syncing(Arc<Mutex<Option<watch::Receiver<Option<SyncResult>>>>>);

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("최근에 원본 동기화가 수행되었습니다.")]
    Cooldown,
    #[error("원본 서버가 {0} 로 답했습니다.")]
    Status(StatusCode),
    #[error("원본 응답이 허용 크기를 넘었거나 중간에 끊겼습니다.")]
    Unreadable,
    #[error("원본 응답이 UTF-8 이 아닙니다.")]
    Encoding(#[from] Utf8Error),
    #[error("원본에 요청하지 못했습니다: {0}")]
    Request(#[from] reqwest::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error("원본을 해석할 차례가 오지 않았습니다.")]
    Busy,
    #[error("곡 목록을 저장하지 못했습니다: {0}")]
    Database(#[from] sqlx::Error),
    #[error("동기화가 중간에 끝났습니다.")]
    Interrupted,
}

impl From<Busy> for SyncError {
    fn from(_: Busy) -> Self {
        Self::Busy
    }
}

fn is_from_today(source: &CatalogSource) -> bool {
    let day = |instant: Timestamp| instant.utc().date_naive();
    source.fetched_at.map(day) == Some(day(Timestamp::now()))
}

impl Iidx {
    /// Fetches the tables unless that was done today already, in UTC.
    #[allow(dead_code, reason = "the scheduled job is not written yet")]
    pub async fn sync_catalog_daily(&self) -> SyncResult {
        let source = read_source(&self.services.database).await.map_err(|error| Arc::new(error.into()))?;
        if is_from_today(&source) {
            return Ok(source);
        }
        self.sync_catalog().await
    }

    /// Tells what [`Self::sync_catalog_daily`] would do now, without storing anything.
    #[allow(dead_code, reason = "the scheduled job is not written yet")]
    pub async fn preview_catalog_daily(&self) -> Result<CatalogSource, SyncError> {
        let source = read_source(&self.services.database).await?;
        if is_from_today(&source) {
            return Ok(source);
        }
        Ok(self.fetch_catalog().await?.source)
    }

    /// Fetches the tables and replaces the catalog. The previous one stays if anything goes wrong. It goes on without whoever asked.
    pub async fn sync_catalog(&self) -> SyncResult {
        let mut result = self.join_sync();
        let result = result.wait_for(Option::is_some).await;
        let result = result.ok().and_then(|result| result.clone());
        result.unwrap_or_else(|| Err(Arc::new(SyncError::Interrupted)))
    }

    fn join_sync(&self) -> watch::Receiver<Option<SyncResult>> {
        let mut current = self.catalog_sync.0.lock().unwrap_or_else(PoisonError::into_inner);
        // The sender is gone once the synchronization has ended.
        if let Some(running) = current.as_ref().filter(|running| running.has_changed().is_ok()) {
            return running.clone();
        }
        let (sender, receiver) = watch::channel(None);
        *current = Some(receiver.clone());
        let iidx = self.clone();
        self.services.background.spawn(TASK, async move {
            let result = iidx.replace_catalog().await;
            sender.send_replace(Some(result.map_err(Arc::new)));
        });
        receiver
    }

    async fn replace_catalog(&self) -> Result<CatalogSource, SyncError> {
        if !retry_locked(|| self.claim_sync(Timestamp::now())).await? {
            return Err(SyncError::Cooldown);
        }
        let catalog = self.fetch_catalog().await?;
        retry_locked(|| self.store_catalog(&catalog)).await?;
        Ok(catalog.source)
    }

    async fn fetch_catalog(&self) -> Result<Catalog, SyncError> {
        let (normal, hard, intro) = try_join!(
            self.fetch_sheet(NORMAL_SHEET),
            self.fetch_sheet(HARD_SHEET),
            self.fetch_sheet(INTRO_SHEET)
        )?;
        let fetched_at = Timestamp::now();
        let read = move || parse(&normal, &hard, &intro, fetched_at);
        Ok(heavy::run(Domain::Iidx, Lane::Shared, read).await??)
    }

    /// Notes the attempt, unless the last one was only just made.
    async fn claim_sync(&self, now: Timestamp) -> sqlx::Result<bool> {
        let mut transaction = self.services.database.begin().await?;
        sqlx::query!(
            "INSERT INTO iidx_catalog_source (id, url) VALUES (?, ?) ON DUPLICATE KEY UPDATE id = iidx_catalog_source.id",
            SOURCE_ID,
            sheet_url(NORMAL_SHEET)
        )
        .execute(&mut *transaction)
        .await?;
        let claimed = sqlx::query!(
            "UPDATE iidx_catalog_source SET last_attempt_at = ? WHERE id = ? AND (last_attempt_at IS NULL OR last_attempt_at < ?)",
            now,
            SOURCE_ID,
            now - COOLDOWN
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(claimed.rows_affected() > 0)
    }

    async fn fetch_sheet(&self, sheet: &str) -> Result<String, SyncError> {
        let request = self.services.outbound.get(sheet_url(sheet)).header(USER_AGENT, AGENT);
        let response = request.send().await?;
        if response.status() != StatusCode::OK {
            return Err(SyncError::Status(response.status()));
        }
        let content = outbound::read(response, MAX_SHEET_BYTES).await.ok_or(SyncError::Unreadable)?;
        Ok(from_utf8(&content)?.to_owned())
    }

    /// Charts that are not in the tables anymore are kept, because there are records of them.
    async fn store_catalog(&self, catalog: &Catalog) -> sqlx::Result<()> {
        let mut transaction = self.services.database.begin().await?;
        let source = &catalog.source;
        sqlx::query!(
            "
            UPDATE iidx_catalog_source
            SET updated_on = ?, fetched_at = ?, chart_count = ?, url = ?, revision = revision + 1, last_attempt_at = ?
            WHERE id = ?
            ",
            source.updated_at,
            source.fetched_at,
            i32::try_from(source.chart_count).expect("the sheets are too small for more"),
            source.url,
            source.fetched_at,
            SOURCE_ID
        )
        .execute(&mut *transaction)
        .await?;
        sqlx::query!("UPDATE iidx_chart SET is_active = FALSE")
            .execute(&mut *transaction)
            .await?;
        let mut insert = QueryBuilder::new(
            "INSERT INTO iidx_chart (id, title, difficulty, version, normal_rank, hard_rank, normal_personal, hard_personal) ",
        );
        insert.push_values(&catalog.charts, |mut row, chart| {
            row.push_bind(&chart.id)
                .push_bind(&chart.title)
                .push_bind(&chart.difficulty)
                .push_bind(&chart.version)
                .push_bind(&chart.normal_rank)
                .push_bind(&chart.hard_rank)
                .push_bind(chart.normal_personal)
                .push_bind(chart.hard_personal);
        });
        insert.push(
            " AS new ON DUPLICATE KEY UPDATE title = new.title, difficulty = new.difficulty, version = new.version,
            normal_rank = new.normal_rank, hard_rank = new.hard_rank, normal_personal = new.normal_personal,
            hard_personal = new.hard_personal, is_active = TRUE",
        );
        insert.build().execute(&mut *transaction).await?;
        transaction.commit().await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::{
        Router,
        body::{Body, Bytes},
        extract::{Query, State},
        http::HeaderMap,
        response::{IntoResponse, Response},
    };
    use futures_util::{StreamExt, stream};
    use serde_json::{Value, json};
    use tokio::{net::TcpListener, time::Instant};

    use super::*;
    use crate::{
        golden,
        iidx::testing::{ADMIN, IidxServer, OWNER, Request},
        outbound::Outbound,
        testing::{Actor, TestServer},
    };

    const NORMAL: &str = include_str!("../../../tools/compare/golden/iidx/catalog-normal.html");
    const HARD: &str = include_str!("../../../tools/compare/golden/iidx/catalog-hard.html");
    const INTRO: &str = include_str!("../../../tools/compare/golden/iidx/catalog-intro.html");

    #[derive(Clone, Copy, Debug, Default)]
    enum Mood {
        #[default]
        Healthy,
        Broken,
        Endless,
        Wrong,
        Garbled,
    }

    /// Answers like Google, or not.
    #[derive(Clone, Default)]
    struct Google {
        mood: Arc<Mutex<Mood>>,
        requests: Arc<AtomicUsize>,
    }

    impl Google {
        async fn start(self) -> url::Url {
            let router = Router::new().fallback(Self::answer).with_state(self);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(axum::serve(listener, router).into_future());
            address.parse().unwrap()
        }

        #[allow(clippy::unused_async, reason = "handlers are asynchronous")]
        async fn answer(State(google): State<Self>, Query(query): Query<Vec<(String, String)>>, headers: HeaderMap) -> Response {
            google.requests.fetch_add(1, Ordering::Relaxed);
            assert_eq!(headers[USER_AGENT], AGENT);
            assert_eq!(query[0], ("headers".to_owned(), "false".to_owned()));
            let sheet = match query[1].1.as_str() {
                NORMAL_SHEET => NORMAL,
                HARD_SHEET => HARD,
                INTRO_SHEET => INTRO,
                _ => return StatusCode::NOT_FOUND.into_response(),
            };
            let endless = |chunks: usize| {
                let chunk = Ok::<_, std::convert::Infallible>(Bytes::from(vec![b' '; 600_000]));
                Body::from_stream(stream::iter(vec![chunk; chunks]).chain(stream::pending()))
            };
            let mood = *google.mood.lock().unwrap();
            match mood {
                Mood::Healthy => sheet.into_response(),
                Mood::Broken => (StatusCode::INTERNAL_SERVER_ERROR, endless(0)).into_response(),
                Mood::Endless => endless(2).into_response(),
                Mood::Wrong => sheet.replace("666譜面", "667譜面").into_response(),
                Mood::Garbled => vec![0xff].into_response(),
            }
        }

        fn asked(&self) -> usize {
            self.requests.swap(0, Ordering::Relaxed)
        }
    }

    async fn start(name: &str) -> (TestServer, Iidx, Google) {
        let server = TestServer::start(name).await;
        server.switch("iidx", "on").await;
        let google = Google::default();
        let mut iidx = server.state.apps.iidx.clone();
        iidx.services.outbound = Outbound::new(Some(google.clone().start().await));
        (server, iidx, google)
    }

    async fn end_cooldown(server: &TestServer) {
        let reset = sqlx::query("UPDATE iidx_catalog_source SET last_attempt_at = last_attempt_at - INTERVAL 61 SECOND");
        reset.execute(&server.database).await.unwrap();
    }

    async fn read(server: &TestServer, path: &str) -> Value {
        let answer = server.get(Actor::Nobody, path).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert_eq!(answer.body["success"], true);
        answer.body["data"].clone()
    }

    #[tokio::test]
    async fn answers_with_the_catalog_of_the_original() {
        let (server, iidx, _) = start("iidx_catalog").await;
        let empty = read(&server, "/api/iidx/catalog").await;
        let source = json!({ "updatedAt": null, "fetchedAt": null, "chartCount": 0, "status": "empty", "url": sheet_url(NORMAL_SHEET) });
        assert_eq!(empty, json!({ "charts": [], "source": source }));
        assert_eq!(read(&server, "/api/iidx/catalog/state").await, json!({ "generation": "0:empty" }));

        sqlx::query("INSERT INTO iidx_chart VALUES ('chart-0', '빠진 곡', 'A', '1st', NULL, NULL, 0, 0, 1)")
            .execute(&server.database)
            .await
            .unwrap();
        let synced = iidx.sync_catalog().await.unwrap();
        let first = read(&server, "/api/iidx/catalog").await;
        let mut expected = golden::cases(include_str!("../../../tools/compare/golden/iidx/catalog.json"))
            .swap_remove(0)
            .1["catalog"]
            .take();
        expected["source"]["fetchedAt"] = json!(synced.fetched_at);
        let charts = expected["charts"].as_array_mut().unwrap();
        let place = |chart: &Value| {
            let difficulty = ["H", "A", "L"].iter().position(|difficulty| chart["difficulty"] == *difficulty);
            (difficulty, chart["id"].as_str().map(str::to_owned))
        };
        charts.sort_by_key(place);
        assert_eq!(first.to_string(), expected.to_string());
        assert_eq!(json!(synced), first["source"]);
        let generation =
            |revision: u8, source: &CatalogSource| json!({ "generation": format!("{revision}:{}", source.fetched_at.unwrap()) });
        assert_eq!(read(&server, "/api/iidx/catalog/state").await, generation(1, &synced));
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM iidx_chart")
            .fetch_one(&server.database)
            .await
            .unwrap();
        assert_eq!(kept, 667);

        end_cooldown(&server).await;
        let synced = iidx.sync_catalog().await.unwrap();
        assert_eq!(read(&server, "/api/iidx/catalog").await["charts"], first["charts"]);
        assert_eq!(read(&server, "/api/iidx/catalog/state").await, generation(2, &synced));
        server.stop().await;
    }

    #[tokio::test]
    async fn fetches_only_once_at_a_time() {
        let (server, iidx, google) = start("iidx_catalog_once").await;
        let (first, second) = tokio::join!(iidx.sync_catalog(), iidx.sync_catalog());
        assert_eq!(first.unwrap(), second.unwrap());
        assert_eq!(google.asked(), 3);

        assert!(matches!(&*iidx.sync_catalog().await.unwrap_err(), SyncError::Cooldown));
        assert_eq!(iidx.sync_catalog_daily().await.unwrap().chart_count, 666);
        assert_eq!(google.asked(), 0);

        end_cooldown(&server).await;
        sqlx::query("UPDATE iidx_catalog_source SET fetched_at = fetched_at - INTERVAL 1 DAY")
            .execute(&server.database)
            .await
            .unwrap();
        iidx.sync_catalog_daily().await.unwrap();
        assert_eq!(google.asked(), 3);

        // Whoever asked may leave. The next one gets the same result.
        end_cooldown(&server).await;
        drop(iidx.join_sync());
        iidx.sync_catalog().await.unwrap();
        assert_eq!(google.asked(), 3);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_the_catalog_when_something_goes_wrong() {
        let (server, iidx, google) = start("iidx_catalog_failure").await;
        iidx.sync_catalog().await.unwrap();
        let catalog = read(&server, "/api/iidx/catalog").await;
        for mood in [Mood::Broken, Mood::Endless, Mood::Wrong, Mood::Garbled] {
            *google.mood.lock().unwrap() = mood;
            end_cooldown(&server).await;
            let started_at = Instant::now();
            let error = iidx.sync_catalog().await.unwrap_err();
            let is_expected = match mood {
                Mood::Healthy => false,
                Mood::Broken => matches!(*error, SyncError::Status(StatusCode::INTERNAL_SERVER_ERROR)),
                Mood::Endless => matches!(*error, SyncError::Unreadable),
                Mood::Wrong => matches!(*error, SyncError::Parse(ParseError::WrongCount)),
                Mood::Garbled => matches!(*error, SyncError::Encoding(_)),
            };
            assert!(is_expected, "{mood:?}: {error}");
            assert!(started_at.elapsed().as_secs() < 5, "{mood:?}");
            assert_eq!(read(&server, "/api/iidx/catalog").await, catalog, "{mood:?}");
            // Attempts that failed count as well.
            assert!(matches!(&*iidx.sync_catalog().await.unwrap_err(), SyncError::Cooldown));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn previews_what_the_daily_job_would_do() {
        let (server, iidx, google) = start("iidx_catalog_preview").await;
        assert_eq!(iidx.preview_catalog_daily().await.unwrap().chart_count, 666);
        assert_eq!(google.asked(), 3);
        // Nothing was stored, and the next attempt does not have to wait.
        assert_eq!(read(&server, "/api/iidx/catalog/state").await, json!({ "generation": "0:empty" }));
        let synced = iidx.sync_catalog_daily().await.unwrap();
        assert_eq!(google.asked(), 3);
        assert_eq!(iidx.preview_catalog_daily().await.unwrap(), synced);
        assert_eq!(google.asked(), 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn only_administrators_ask_for_new_tables() {
        let google = Google::default();
        let server = IidxServer::start_beside("iidx_catalog_admin", google.clone().start().await).await;
        let (page, admin_page) = (server.sign_in(OWNER).await, server.sign_in(ADMIN).await);
        let request = || Request::post("/catalog/sync").on_page();
        for (request, expected) in [
            (
                request().header("origin", "https://evil.example.test").session("hub-admin"),
                (403, "ORIGIN_NOT_ALLOWED"),
            ),
            (Request::post("/catalog/sync").session("hub-admin"), (403, "ORIGIN_NOT_ALLOWED")),
            (request(), (401, "AUTH_REQUIRED")),
            (request().header("cookie", "__Host-rbms.session=hub-admin"), (401, "AUTH_REQUIRED")),
            (request().session(&page), (403, "ADMIN_REQUIRED")),
            (request().session(&admin_page), (403, "ADMIN_REQUIRED")),
            (request().session("hub-owner"), (403, "ADMIN_REQUIRED")),
            (request().session("hub-looking"), (403, "IMPERSONATING")),
            (request().session("hub-admin").header("x-viewer-id", OWNER), (409, "VIEWER_CHANGED")),
            // The daily job asked for this. It is no address any more.
            (Request::get("/catalog/sync").session("hub-admin"), (405, "METHOD_NOT_ALLOWED")),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected, "{request:?}");
        }
        assert_eq!(google.asked(), 0);

        let request = request().session("hub-admin").header("x-viewer-id", ADMIN);
        let answer = server.send(&request).await;
        let catalog = server.send(&Request::get("/catalog")).await;
        assert_eq!(
            (answer.status, &answer.body["data"]),
            (200, &json!({ "source": catalog.body["data"]["source"] }))
        );
        assert_eq!(answer.body["data"]["source"]["chartCount"], 666);
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (429, "SYNC_COOLDOWN"));
        *google.mood.lock().unwrap() = Mood::Broken;
        end_cooldown(&server.server).await;
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (503, "SYNC_FAILED"));
        assert_eq!(answer.body["error"]["message"], "곡 목록 동기화를 완료하지 못했습니다.");
        server.stop().await;
    }

    #[tokio::test]
    async fn says_that_the_catalog_is_unavailable() {
        let (server, _, _) = start("iidx_catalog_unavailable").await;
        sqlx::query("DROP TABLE iidx_catalog_source")
            .execute(&server.database)
            .await
            .unwrap();
        for path in ["/api/iidx/catalog", "/api/iidx/catalog/state"] {
            let answer = server.get(Actor::Nobody, path).await;
            assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE);
            let error = json!({ "code": "CATALOG_UNAVAILABLE", "message": "곡 목록을 불러오지 못했습니다." });
            assert_eq!(answer.body, json!({ "success": false, "error": error }));
        }
        server.stop().await;
    }
}
