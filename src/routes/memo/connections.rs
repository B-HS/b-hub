//! What the user has connected pages to. Tokens for memos do not open this, because it shows what is in the calendar.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, post},
};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{CurrentUser, Id, Permitted, ValidJson},
    memo::{BlogDraft, CalendarUse, Clip, ConnectedPage, Connection, ConnectionQuery, Memo, NewBlogDraft, NewClip, NewConnection},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changes = Router::new()
        .route("/pages/{id}/connections", post(add))
        .route("/connections/{id}", delete(remove))
        .route("/clips", post(clip))
        .route("/pages/{id}/blog-draft", post(send_to_blog))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/calendar", get(calendar))
        .route("/pages/{id}/connections", get(list))
        .route("/connections/query", post(query))
        .merge(changes)
}

async fn calendar(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<CalendarUse>> {
    memo.calendar_use(&user.id).await.map(Success)
}

async fn list(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Vec<Connection>>> {
    memo.connections(&user.id, page_id).await.map(Success)
}

async fn add(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewConnection>,
) -> Result<(StatusCode, Success<Connection>)> {
    Ok((StatusCode::CREATED, Success(memo.connect(&user.id, page_id, new).await?)))
}

async fn remove(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.disconnect(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clip(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewClip>,
) -> Result<(StatusCode, Success<Clip>)> {
    Ok((StatusCode::CREATED, Success(memo.clip(&user.id, new).await?)))
}

/// Only for those who may write there anyway. Nothing of it becomes public here.
async fn send_to_blog(
    _: Permitted<resource::Post, action::Write>,
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewBlogDraft>,
) -> Result<Success<BlogDraft>> {
    memo.send_to_blog(&user.id, page_id, new).await.map(Success)
}

async fn query(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(query): ValidJson<ConnectionQuery>,
) -> Result<Success<Vec<ConnectedPage>>> {
    memo.connected_pages(&user.id, &query).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, io::Cursor, time::Duration};

    use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
    use futures_util::StreamExt;
    use image::{DynamicImage, ImageFormat};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use tokio::time::timeout;

    use crate::{
        iidx::testing::FakeStorage,
        routes::memo::tests::{create, id, post, read, refusal, refused, send, start, start_with},
        testing::{Actor, TestServer},
    };

    /// The user whose requests the tests send.
    const USER_ID: &str = "compare-user-normal";
    const OTHER_ID: &str = "compare-user-admin";

    async fn calendar(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let headers = HeaderMap::from_iter([
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::ORIGIN, HeaderValue::from_static("https://memo.example.test")),
        ]);
        let path = format!("/api/calendar/events{path}");
        let answer = server
            .request_with(method, Actor::User, &path, headers, body.to_string().into_bytes())
            .await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    /// Meets every day from the 4th to the 10th of January 2027.
    async fn meeting(server: &TestServer) -> String {
        let event = json!({
            "title": "회의", "startDate": "2027-01-04", "endDate": "2027-01-04", "startTime": "10:00", "endTime": "11:00",
            "rrule": { "freq": "DAILY", "count": 7 },
        });
        uid(&calendar(server, Method::POST, "/create", event).await)
    }

    fn uid(event: &Value) -> String {
        event["uid"].as_str().unwrap().to_owned()
    }

    async fn connect(server: &TestServer, page: &str, event: &str, date: Option<&str>) -> Value {
        let new = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": date });
        post(server, &format!("/pages/{page}/connections"), new).await
    }

    /// The events of a page with the days on which they begin.
    async fn events(server: &TestServer, page: &str) -> Vec<(String, Option<String>, Option<String>)> {
        let found = read(server, &format!("/pages/{page}/connections")).await;
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let mut events: Vec<_> = found
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (uid(one), text(&one["occurrenceDate"]), text(&one["detail"]["startDate"])))
            .collect();
        events.sort();
        events
    }

    fn on(event: &str, date: &str) -> (String, Option<String>, Option<String>) {
        (event.to_owned(), Some(date.to_owned()), Some(date.to_owned()))
    }

    #[tokio::test]
    async fn connects_pages_with_events() {
        let server = start("memo_connection").await;
        let page = create(&server, json!({ "title": "회의록" })).await;
        let event = meeting(&server).await;
        let new = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": "2027-01-05" });
        let path = format!("/pages/{page}/connections");
        let made = post(&server, &path, new.clone()).await;
        assert_eq!(made["title"], "회의");
        assert_eq!(made["kind"], "event");
        assert_eq!(made["detail"]["startDate"], "2027-01-05");
        assert_eq!(made["detail"]["startTime"], "10:00");
        assert_eq!(made["detail"]["isRecurring"], true);
        assert_eq!(post(&server, &path, new).await["id"], made["id"], "the same request again");
        assert_eq!(
            connect(&server, &page, &event, Some("2027-01-05")).await["id"],
            made["id"],
            "already there"
        );

        let wrong = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": "2027-02-01" });
        let missing = refused(404, "CALENDAR_EVENT_NOT_FOUND");
        assert_eq!(
            refusal(&server, Method::POST, &path, wrong).await,
            missing,
            "nothing happens on that day"
        );
        let nothing = json!({ "id": id(), "kind": "event", "uid": "nothing" });
        assert_eq!(refusal(&server, Method::POST, &path, nothing).await, missing);

        let query = json!({ "kind": "event", "targets": [event, "nothing"] });
        let pages = post(&server, "/connections/query", query.clone()).await;
        assert_eq!(pages.as_array().unwrap().len(), 1);
        assert_eq!(pages[0]["page"]["title"], "회의록");
        assert_eq!(pages[0]["occurrenceDate"], "2027-01-05");

        calendar(&server, Method::DELETE, &format!("/{event}"), json!({})).await;
        let left = read(&server, &path).await;
        assert_eq!(left[0]["title"], "회의", "still says what it was");
        assert_eq!(left[0]["detail"], Value::Null);

        let connection = format!("/connections/{}", made["id"].as_str().unwrap());
        let removed = send(&server, Method::DELETE, Actor::User, &connection, &json!({})).await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT);
        let gone = refused(404, "MEMO_CONNECTION_NOT_FOUND");
        assert_eq!(refusal(&server, Method::DELETE, &connection, json!({})).await, gone);
        assert_eq!(post(&server, "/connections/query", query).await, json!([]));
        server.stop().await;
    }

    #[tokio::test]
    async fn follows_events_that_change() {
        let server = start("memo_connection_moves").await;
        let page = create(&server, json!({})).await;
        let event = meeting(&server).await;
        for date in ["2027-01-05", "2027-01-06", "2027-01-08"] {
            connect(&server, &page, &event, Some(date)).await;
        }
        let whole = (event.clone(), None, Some("2027-01-04".to_owned()));
        connect(&server, &page, &event, None).await;

        // One of them becomes an event of its own on another day.
        let path = format!("/{event}");
        let change = json!({ "scope": "one", "occurrenceDate": "2027-01-05", "startDate": "2027-01-20", "endDate": "2027-01-20" });
        let single = uid(&calendar(&server, Method::PATCH, &path, change).await);
        let mut expected = vec![
            whole.clone(),
            on(&event, "2027-01-06"),
            on(&event, "2027-01-08"),
            (single.clone(), None, Some("2027-01-20".to_owned())),
        ];
        expected.sort();
        assert_eq!(events(&server, &page).await, expected);

        // Those from one day on become another event, a day later.
        let change = json!({ "scope": "following", "occurrenceDate": "2027-01-08", "startDate": "2027-01-09", "endDate": "2027-01-09" });
        let rest = uid(&calendar(&server, Method::PATCH, &path, change).await);
        let mut expected = vec![
            whole,
            on(&event, "2027-01-06"),
            on(&rest, "2027-01-09"),
            (rest.clone(), None, Some("2027-01-09".to_owned())),
            (single.clone(), None, Some("2027-01-20".to_owned())),
        ];
        expected.sort();
        assert_eq!(events(&server, &page).await, expected);

        // All of them two days later.
        let change = json!({ "scope": "all", "occurrenceDate": "2027-01-04", "startDate": "2027-01-06", "endDate": "2027-01-06" });
        calendar(&server, Method::PATCH, &path, change).await;
        assert!(events(&server, &page).await.contains(&on(&event, "2027-01-08")));

        // The first ones are left out, and the others stay where they are.
        let change = json!({ "startDate": "2027-01-08", "endDate": "2027-01-08" });
        calendar(&server, Method::PATCH, &path, change).await;
        assert!(events(&server, &page).await.contains(&on(&event, "2027-01-08")));
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_connections_to_nobody_else() {
        let server = start("memo_connection_private").await;
        let page = create(&server, json!({ "title": "함께 보는 회의록" })).await;
        let event = meeting(&server).await;
        let made = connect(&server, &page, &event, None).await;
        sqlx::query("INSERT INTO memo_grant (page_id, user_id, role, granted_by) VALUES (?, ?, 'manager', ?)")
            .bind(&page)
            .bind(OTHER_ID)
            .bind(USER_ID)
            .execute(&server.state.database)
            .await
            .unwrap();
        let path = format!("/pages/{page}/connections");
        let seen = server.get(Actor::Admin, &format!("/api/memo{path}")).await;
        assert_eq!((seen.status, &seen.body["data"]), (StatusCode::OK, &json!([])));
        let query = json!({ "kind": "event", "targets": [event] });
        let found = send(&server, Method::POST, Actor::Admin, "/connections/query", &query).await;
        assert_eq!(found.body["data"], json!([]));
        let connection = format!("/connections/{}", made["id"].as_str().unwrap());
        let removed = send(&server, Method::DELETE, Actor::Admin, &connection, &json!({})).await;
        assert_eq!(removed.status, StatusCode::NOT_FOUND);
        // The event of somebody else is not there for them either.
        let new = json!({ "id": id(), "kind": "event", "uid": event });
        let refused = send(&server, Method::POST, Actor::Admin, &path, &new).await;
        assert_eq!(refused.body["error"]["code"], "CALENDAR_EVENT_NOT_FOUND");
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_only_those_who_have_never_had_an_event() {
        let server = start("memo_calendar_use").await;
        for table in ["calendar_event", "deleted_calendar_event", "calendar_subscription"] {
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE user_id = ?")))
                .bind(USER_ID)
                .execute(&server.state.database)
                .await
                .unwrap();
        }
        let state = async || read(&server, "/calendar").await["state"].clone();
        assert_eq!(state().await, "ask");
        assert!(read(&server, "/calendar").await["timeZone"].is_string());
        let choose = |shows: bool| json!({ "showsCalendar": shows });
        send(&server, Method::PATCH, Actor::User, "/settings", &choose(true)).await;
        assert_eq!(state().await, "on");
        send(&server, Method::PATCH, Actor::User, "/settings", &choose(false)).await;
        meeting(&server).await;
        assert_eq!(state().await, "off", "having events does not count more than what the user says");
        sqlx::query("UPDATE memo_space SET settings = '{}'")
            .execute(&server.state.database)
            .await
            .unwrap();
        assert_eq!(state().await, "on");
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_devices_that_the_calendar_has_changed() {
        let server = start("memo_calendar_live").await;
        let page = create(&server, json!({})).await;
        let events = server
            .state
            .memo
            .events(USER_ID, HashSet::new(), None, || async { true })
            .await
            .unwrap();
        let mut events = Box::pin(events);
        let mut next = async || {
            let event = timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
            json!([event.name(), event])
        };
        assert_eq!(next().await[0], "changed");
        let event = meeting(&server).await;
        assert_eq!(next().await, json!(["calendar", {}]));
        connect(&server, &page, &event, None).await;
        assert_eq!(next().await, json!(["connected", { "pageId": page }]));
        server.stop().await;
    }

    async fn markdown(server: &TestServer, page: &str) -> String {
        let found = read(server, &format!("/pages/{page}/markdown")).await;
        found["markdown"].as_str().unwrap().trim_end().to_owned()
    }

    #[tokio::test]
    async fn makes_pages_of_messages_and_articles() {
        let server = start("memo_clip").await;
        let new = json!({ "page": { "id": id() }, "target": { "kind": "mail", "messageId": 1 }, "isTask": true });
        let clip = post(&server, "/clips", new.clone()).await;
        let page = clip["page"]["id"].as_str().unwrap().to_owned();
        assert_eq!(clip["page"]["title"], "회의 안내 메일입니다");
        assert_eq!(clip["connection"]["messageId"], 1);
        assert_eq!(clip["connection"]["detail"]["from"]["name"], "김철수");
        assert_eq!(
            markdown(&server, &page).await,
            "- [ ] 회의 안내 메일입니다",
            "the text of the message stays there"
        );
        let again = post(&server, "/clips", new).await;
        assert_eq!(again["connection"]["id"], clip["connection"]["id"], "the same request again");

        let new = json!({ "page": { "id": id(), "title": "답장" }, "target": { "kind": "mail", "messageId": 2 }, "includesText": true });
        let clip = post(&server, "/clips", new).await;
        assert_eq!(clip["page"]["title"], "답장");
        let text = markdown(&server, clip["page"]["id"].as_str().unwrap()).await;
        assert!(text.starts_with("> 회의에 참석합니다") && text.contains("<이영희>"), "{text}");

        let new = json!({ "page": { "id": id() }, "target": { "kind": "article", "articleId": 1 } });
        let clip = post(&server, "/clips", new).await;
        assert_eq!(clip["page"]["title"], "첫 기사");
        assert_eq!(clip["connection"]["detail"]["url"], "https://news.example.test/1");
        let text = markdown(&server, clip["page"]["id"].as_str().unwrap()).await;
        assert!(
            text.starts_with("> 첫 본문") && text.ends_with("(https://news.example.test/1)"),
            "{text}"
        );
        assert!(!text.contains("alert"), "{text}");
        server.stop().await;
    }

    #[tokio::test]
    async fn finds_what_has_another_number_now() {
        let server = start("memo_connection_kinds").await;
        let page = create(&server, json!({})).await;
        let path = format!("/pages/{page}/connections");
        let add = async |target: Value| {
            let mut new = target;
            new["id"] = json!(id());
            post(&server, &path, new).await
        };
        let file = add(json!({ "kind": "file", "assetId": 2 })).await;
        assert_eq!(file["title"], "photo.png");
        assert_eq!(file["detail"]["mimeType"], "image/png");
        add(json!({ "kind": "mail", "messageId": 1 })).await;

        // Whoever reads the mailbox again gives the messages other numbers.
        let mut connection = server.state.database.acquire().await.unwrap();
        sqlx::query("SET foreign_key_checks = 0").execute(&mut *connection).await.unwrap();
        sqlx::query("UPDATE mail_messages SET id = 9001 WHERE id = 1")
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query("UPDATE cloud_assets SET upload_status = 'deleted' WHERE id = 2")
            .execute(&mut *connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        let found = read(&server, &path).await;
        assert_eq!(found[0]["detail"], Value::Null, "the file is gone");
        assert_eq!(found[0]["title"], "photo.png");
        assert_eq!(found[1]["messageId"], 9001);
        assert_eq!(found[1]["detail"]["from"]["name"], "김철수");

        // What belongs to somebody else is not there.
        for (target, code) in [
            (
                json!({ "id": id(), "kind": "mail", "messageId": 424_242 }),
                "MAIL_MESSAGE_NOT_FOUND",
            ),
            (json!({ "id": id(), "kind": "file", "assetId": 424_242 }), "DRIVE_ASSET_NOT_FOUND"),
            (
                json!({ "id": id(), "kind": "article", "articleId": 424_242 }),
                "TRENDER_ARTICLE_NOT_FOUND",
            ),
        ] {
            assert_eq!(refusal(&server, Method::POST, &path, target).await, refused(404, code));
        }
        let of_blog = json!({ "id": id(), "kind": "post", "postId": 1 });
        assert_eq!(refusal(&server, Method::POST, &path, of_blog).await.0, 400);
        server.stop().await;
    }

    /// Puts a file into the memos of the editor, as if it had been sent. Returns its id.
    async fn put_file(server: &TestServer, storage: &FakeStorage, name: &str, mime_type: &str, content: Vec<u8>) -> String {
        let hash = hex::encode(Sha256::digest(&content));
        let new = json!({ "id": id(), "name": name, "mimeType": mime_type, "sizeBytes": content.len(), "fileHash": hash });
        let prepared = send(server, Method::POST, Actor::Editor, "/files/prepare", &new).await;
        let (file, upload) = (&prepared.body["data"]["file"], &prepared.body["data"]["upload"]);
        storage.put(upload["s3Key"].as_str().unwrap(), mime_type, content);
        sqlx::query("UPDATE cloud_assets SET upload_status = 'ready', storage_tiers = 'L1', upload_token = NULL WHERE id = ?")
            .bind(upload["assetId"].as_i64().unwrap())
            .execute(&server.state.database)
            .await
            .unwrap();
        file["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn sends_files_to_the_blog_as_open_copies() {
        let storage = FakeStorage::default();
        let config = storage.start().await;
        let server = start_with("memo_blog_files", |hub| hub.storage = Some(config)).await;
        let database = &server.state.database;
        let mut photo = Vec::new();
        DynamicImage::new_rgb8(40, 20)
            .write_to(&mut Cursor::new(&mut photo), ImageFormat::Jpeg)
            .unwrap();
        // A camera writes where a picture was taken after the first two bytes.
        photo.splice(2..2, *b"\xff\xe1\x00\x0eExif\0\0secret");
        let photo = put_file(&server, &storage, "바다.jpg", "image/jpeg", photo).await;
        let plan = put_file(&server, &storage, "일정 1.PDF", "application/pdf", b"%PDF plan".to_vec()).await;
        let other = put_file(&server, &storage, "비밀.txt", "text/plain", b"secret".to_vec()).await;
        let broken = put_file(&server, &storage, "깨짐.png", "image/png", b"no picture".to_vec()).await;
        let large = put_file(&server, &storage, "큰 그림.png", "image/png", b"large".to_vec()).await;
        let private = storage.stored().len();
        let grow = "UPDATE cloud_assets SET size_bytes = 200000000 WHERE original_name = '큰 그림.png'";
        sqlx::query(grow).execute(database).await.unwrap();
        // What the blog shows takes no room of the writer.
        sqlx::query("UPDATE user SET storage_quota_bytes = 1")
            .execute(database)
            .await
            .unwrap();

        let as_editor = async |method: Method, path: &str, body: Value| send(&server, method, Actor::Editor, path, &body).await;
        let text = format!(
            "![파도](/app/f/{photo})\n\n![](/app/f/{photo})\n\n[일정](/app/f/{plan})\n\n![](/app/f/{broken})\n\n![](/app/f/{large})\n\n![](/app/f/{})\n",
            id()
        );
        let page = as_editor(Method::POST, "/pages", json!({ "title": "여행", "markdown": text })).await;
        let path = format!("/pages/{}/blog-draft", page.body["data"]["id"].as_str().unwrap());
        let sent = as_editor(Method::POST, &path, json!({ "id": id() })).await;
        assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
        let missing = json!([{ "name": "깨짐.png", "reason": "unreadable" }, { "name": "큰 그림.png", "reason": "tooLarge" }]);
        assert_eq!(sent.body["data"]["missingFiles"], missing);
        assert_eq!(sent.body["data"]["missingFileCount"], 3, "one file is nowhere");

        let opened: Vec<_> = storage.stored().into_iter().filter(|(key, ..)| key.starts_with("files/")).collect();
        assert_eq!(opened.len(), 2, "only what the page shows is open, and only once");
        let find = |ending: &str| opened.iter().find(|(key, ..)| key.ends_with(ending)).unwrap();
        let ((picture, picture_type, content), (document, document_type, copy)) = (find(".webp"), find(".pdf"));
        assert_eq!(
            (&**picture_type, &**document_type, &copy[..]),
            ("image/webp", "application/pdf", &b"%PDF plan"[..])
        );
        assert!(
            !content.windows(6).any(|part| part == b"secret"),
            "nobody hears where the picture was taken"
        );
        assert_eq!(storage.stored().len(), private + 2, "the files themselves stay where they were");
        let post_id = sent.body["data"]["connection"]["postId"].as_i64().unwrap();
        let description = async || {
            let text = sqlx::query_scalar::<_, String>("SELECT description FROM posts WHERE postId = ?").bind(post_id);
            text.fetch_one(database).await.unwrap()
        };
        let address = |key: &str| server.state.storage.public_url(key);
        let (picture, document) = (address(picture), address(document));
        let first = description().await;
        assert!(first.contains(&format!("![파도]({picture})\n\n![]({picture})")), "{first}");
        assert!(first.contains(&format!("[일정]({document})")), "{first}");
        assert!(!first.contains("/app/f/") && !first.contains(&other), "{first}");

        // Nothing is stored again, and the blog keeps what it has when the memo is gone.
        let again = as_editor(Method::POST, &path, json!({ "id": id() })).await;
        assert_eq!(again.status, StatusCode::OK, "{}", again.body);
        assert_eq!((description().await, storage.stored().len()), (first, private + 2));
        for file in [&photo, &plan] {
            as_editor(Method::DELETE, &format!("/files/{file}"), json!({})).await;
        }
        let left: Vec<_> = storage.stored().into_iter().map(|(key, ..)| key).collect();
        assert_eq!(left.iter().filter(|key| key.starts_with("files/")).count(), 2, "{left:?}");
        assert_eq!(left.len(), private);
        server.stop().await;
    }

    #[tokio::test]
    async fn sends_pages_to_the_blog_as_drafts() {
        let server = start("memo_blog_draft").await;
        let as_editor = async |method: Method, path: &str, body: Value| send(&server, method, Actor::Editor, path, &body).await;
        let other = as_editor(Method::POST, "/pages", json!({ "title": "비밀" })).await.body["data"]["id"].clone();
        let secret = other.as_str().unwrap();
        let text = format!("# 머리\n\n글 [비밀](/app/p/{secret})\n\n![그림](/app/f/{})\n", id());
        let page = as_editor(Method::POST, "/pages", json!({ "title": "글감", "markdown": text }))
            .await
            .body["data"]["id"]
            .clone();
        let path = format!("/pages/{}/blog-draft", page.as_str().unwrap());
        assert_eq!(
            refusal(&server, Method::POST, &path, json!({ "id": id() })).await.0,
            403,
            "only writers of the blog"
        );

        let new = json!({ "id": id() });
        let sent = as_editor(Method::POST, &path, new.clone()).await;
        assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
        let connection = &sent.body["data"]["connection"];
        assert_eq!(connection["detail"]["status"], "draft");
        let post_id = connection["postId"].as_i64().unwrap();
        let stored = async || {
            let post = sqlx::query_as::<_, (String, String, bool)>("SELECT title, description, isPublished FROM posts WHERE postId = ?");
            post.bind(post_id).fetch_one(&server.state.database).await.unwrap()
        };
        let (title, description, is_published) = stored().await;
        assert_eq!((&*title, is_published), ("글감", false));
        assert!(
            description.contains("# 머리") && !description.contains(secret) && !description.contains("/app/f/"),
            "{description}"
        );

        // The same post is written again, unless somebody has changed it there.
        as_editor(
            Method::PATCH,
            &format!("/pages/{}", page.as_str().unwrap()),
            json!({ "title": "글감 2" }),
        )
        .await;
        let again = as_editor(Method::POST, &path, json!({ "id": id() })).await;
        assert_eq!(again.body["data"]["connection"]["postId"], post_id, "{}", again.body);
        assert_eq!(stored().await.0, "글감 2");
        sqlx::query("UPDATE posts SET revision = revision + 1, title = '블로그에서 고침' WHERE postId = ?")
            .bind(post_id)
            .execute(&server.state.database)
            .await
            .unwrap();
        let refused = as_editor(Method::POST, &path, json!({ "id": id() })).await;
        assert_eq!(refused.body["error"]["code"], "BLOG_POST_CONFLICT", "{}", refused.body);
        assert_eq!(stored().await.0, "블로그에서 고침");
        as_editor(Method::POST, &path, json!({ "id": id(), "overwrites": true })).await;
        assert_eq!(stored().await.0, "글감 2");
        let other = as_editor(Method::POST, &path, json!({ "id": id(), "isNew": true })).await;
        assert_ne!(other.body["data"]["connection"]["postId"], post_id);

        // What visitors see stays as it is.
        let publish = "UPDATE posts SET isPublished = TRUE, published_at = '2026-01-01', categoryId = 1 WHERE postId = ?";
        sqlx::query(publish).bind(post_id).execute(&server.state.database).await.unwrap();
        as_editor(
            Method::PATCH,
            &format!("/pages/{}", page.as_str().unwrap()),
            json!({ "title": "글감 3" }),
        )
        .await;
        let first = json!({ "id": new["id"], "overwrites": true });
        let sent = as_editor(Method::POST, &path, first).await;
        assert_eq!(sent.body["data"]["connection"]["detail"]["status"], "published", "{}", sent.body);
        assert_eq!(stored().await.0, "글감 2");
        let aside = sqlx::query_scalar::<_, String>("SELECT title FROM post_drafts WHERE post_id = ?").bind(post_id);
        assert_eq!(aside.fetch_one(&server.state.database).await.unwrap(), "글감 3");
        server.stop().await;
    }
}
