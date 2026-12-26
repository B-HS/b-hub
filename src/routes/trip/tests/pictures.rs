use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Bytes,
    extract::{Request, State},
    http::{Method, StatusCode, header::CONTENT_TYPE},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, query_as, raw_sql};
use tokio::{net::TcpListener, sync::watch, time::sleep};
use url::Url;
use uuid::Uuid;

use super::{Person, Reply, Site, list, new_trip, sample, text};
use crate::{
    golden,
    storage::StorageConfig,
    trip::{PictureStorageConfig, TripConfig},
};

const HOST: &str = "account.r2.cloudflarestorage.com";
pub const PUBLIC_URL: &str = "https://images.example.test";
const BOUNDARY: &str = "boundary-of-the-tests";
const MEGABYTE: usize = 1024 * 1024;

/// Stands in for the storage of the pictures.
#[derive(Clone, Default)]
pub struct FakeStorage(Arc<Mutex<Storage>>, watch::Sender<bool>);

#[derive(Default)]
struct Storage {
    /// The method, the key and the type of every request.
    requests: Vec<String>,
    /// What the next requests are answered with. After those, all of them work.
    answers: Vec<StatusCode>,
}

impl FakeStorage {
    async fn start(&self) -> Url {
        let router = Router::new()
            .fallback(async |State(storage): State<Self>, request: Request| {
                let answer = storage.answer(&request);
                storage.1.subscribe().wait_for(|is_stalled| !is_stalled).await.unwrap();
                answer
            })
            .with_state(self.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        address.parse().unwrap()
    }

    fn answer(&self, request: &Request) -> StatusCode {
        let key = request.uri().path().strip_prefix(&format!("/{HOST}/bucket/")).unwrap().to_owned();
        let content_type = request.headers().get(CONTENT_TYPE).map_or("", |value| value.to_str().unwrap());
        let described = format!("{} {key} {content_type}", request.method());
        let mut storage = self.0.lock().unwrap();
        storage.requests.push(described.trim_end().to_owned());
        if storage.answers.is_empty() {
            StatusCode::OK
        } else {
            storage.answers.remove(0)
        }
    }

    fn fail(&self, answers: &[StatusCode]) {
        self.0.lock().unwrap().answers = answers.to_vec();
    }

    /// Keeps everybody waiting for answers until this is taken back.
    fn stall(&self, is_stalled: bool) {
        self.1.send_replace(is_stalled);
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().requests)
    }
}

pub async fn start(name: &str) -> (Site, FakeStorage) {
    start_configured(name, true).await
}

async fn start_configured(name: &str, deletes_pictures: bool) -> (Site, FakeStorage) {
    let storage = FakeStorage::default();
    let stand_in = storage.start().await;
    let site = Site::start_configured(name, |config| {
        config.stand_in = Some(stand_in);
        config.apps.trip = Ok(TripConfig {
            public_url: None,
            pictures: Some(Box::new(PictureStorageConfig {
                storage: StorageConfig {
                    endpoint: format!("https://{HOST}").parse().unwrap(),
                    access_key_id: "id".to_owned(),
                    secret_access_key: "secret".to_owned(),
                    bucket: "bucket".to_owned(),
                },
                public_url: PUBLIC_URL.to_owned(),
            })),
            deletes_pictures,
            encryption_key: None,
        });
    })
    .await;
    (site, storage)
}

/// A picture that the original was tried with.
pub fn picture(name: &str) -> Bytes {
    let cases = golden::cases(include_str!("../../../../tools/compare/golden/trip/image-size.json"));
    let (input, _) = cases.iter().find(|(input, _)| input["name"] == name).unwrap();
    BASE64_STANDARD.decode(input["content"].as_str().unwrap()).unwrap().into()
}

/// A picture that says it is this large, although there is not that much in it.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut content = picture("png").to_vec();
    content[16..20].copy_from_slice(&width.to_be_bytes());
    content[20..24].copy_from_slice(&height.to_be_bytes());
    content
}

/// A form as browsers send it.
#[derive(Default)]
pub struct Form(Vec<u8>);

impl Form {
    fn part(mut self, described: &str, content: &[u8]) -> Self {
        let head = format!("--{BOUNDARY}\r\ncontent-disposition: form-data; {described}\r\n\r\n");
        self.0.extend([head.as_bytes(), content, b"\r\n"].concat());
        self
    }

    fn text(self, name: &str, value: &str) -> Self {
        self.part(&format!("name=\"{name}\""), value.as_bytes())
    }

    fn send(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let body = [&self.0, format!("--{BOUNDARY}--\r\n").as_bytes()].concat();
        request
            .header(CONTENT_TYPE, format!("multipart/form-data; boundary={BOUNDARY}"))
            .body(body)
    }
}

pub fn form(content: impl AsRef<[u8]>, content_type: &str, purpose: &str) -> Form {
    let file = format!("name=\"file\"; filename=\"a.png\"\r\ncontent-type: {content_type}");
    Form::default().part(&file, content.as_ref()).text("purpose", purpose)
}

impl Site {
    pub async fn upload(&self, person: Person, form: Form) -> Reply {
        Self::reply(form.send(self.request(person, Method::POST, "/uploads"))).await
    }

    /// Adds a picture of the owner that is old enough to be deleted, and returns its id and address.
    async fn add_picture(&self, name: &str, hours: u32) -> (String, String) {
        let (id, key) = (Uuid::new_v4().to_string(), format!("uploads/post/2026/{name}.png"));
        let url = format!("{PUBLIC_URL}/{key}");
        self.run(&format!(
            "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size, created_at)
             VALUES ('{id}', '{}', 'post', '{key}', '{url}', 'image/png', 1, UTC_TIMESTAMP(3) - INTERVAL {hours} HOUR)",
            Person::Owner.id()
        ))
        .await;
        (id, url)
    }

    async fn names_of_pictures(&self) -> Vec<String> {
        let keys = sqlx::query_scalar("SELECT `key` FROM trip_upload ORDER BY `key`");
        let keys: Vec<String> = keys.fetch_all(&self.server.database).await.unwrap();
        keys.iter().map(|key| name_of(key)).collect()
    }
}

fn name_of(key: &str) -> String {
    let (_, name) = key.rsplit_once('/').unwrap();
    name.split('.').next().unwrap().to_owned()
}

#[tokio::test]
async fn stores_pictures_under_whose_they_are() {
    let (site, storage) = start("upload").await;
    for (name, extension) in [("jpeg", "jpg"), ("png", "png"), ("webp", "webp"), ("gif", "gif"), ("avif", "avif")] {
        let content = picture(name);
        let content_type = format!("image/{name}");
        let saved = site
            .upload(Person::Editor, form(content.clone(), &content_type, "booking"))
            .await
            .data();
        let requests = storage.take();
        let [request] = requests.as_slice() else {
            panic!("{requests:?}");
        };
        let key = request
            .strip_prefix("PUT ")
            .unwrap()
            .strip_suffix(&format!(" {content_type}"))
            .unwrap();
        assert!(
            key.starts_with("uploads/booking/20") && key.ends_with(&format!(".{extension}")),
            "{key}"
        );
        assert_eq!(key.len(), "uploads/booking/2026/".len() + 36 + 1 + extension.len(), "{key}");
        assert_eq!(saved["url"], format!("{PUBLIC_URL}/{key}"));
        let record = query_as("SELECT owner_id, kind, `key`, url, mime, size FROM trip_upload WHERE id = ?");
        let record: (String, String, String, String, String, i32) =
            record.bind(text(&saved["id"])).fetch_one(&site.server.database).await.unwrap();
        let expected = (
            Person::Editor.id().to_owned(),
            "booking".to_owned(),
            key.to_owned(),
            text(&saved["url"]),
            content_type,
            i32::try_from(content.len()).unwrap(),
        );
        assert_eq!(record, expected);
    }
    for purpose in ["avatar", "banner", "post"] {
        site.upload(Person::Editor, form(picture("png"), "image/png", purpose)).await.data();
    }
    // The first field of a name counts, as in a browser.
    let twice = form(picture("png"), "image/png", "avatar")
        .text("purpose", "other")
        .text("file", "text");
    site.upload(Person::Editor, twice).await.data();
    let capabilities = site.get(Person::Nobody, "/capabilities").await.data();
    assert_eq!(
        (&capabilities["uploads"], &capabilities["storageBaseUrl"]),
        (&json!(true), &json!(PUBLIC_URL))
    );
    site.stop().await;
}

#[tokio::test]
async fn refuses_everything_that_is_no_small_picture() {
    let (site, storage) = start("upload_refused").await;
    let invalid = "error.invalidInput";
    let mut large = picture("png").to_vec();
    large.resize(3 * MEGABYTE + 1, 0);
    for (name, form, message) in [
        ("empty", form("", "image/png", "avatar"), "validation.uploadEmpty"),
        ("large", form(large.clone(), "image/png", "avatar"), "validation.uploadTooLarge"),
        (
            "huge",
            form(vec![0; 4 * MEGABYTE], "image/png", "avatar"),
            "validation.uploadTooLarge",
        ),
        ("svg", form("<svg/>", "image/svg+xml", "avatar"), "validation.uploadUnsupportedType"),
        (
            "heic",
            form(picture("png"), "image/heic", "avatar"),
            "validation.uploadUnsupportedType",
        ),
        ("text", form("<svg/>", "image/png", "avatar"), "validation.uploadContentMismatch"),
        (
            "jpeg",
            form(picture("png"), "image/jpeg", "avatar"),
            "validation.uploadContentMismatch",
        ),
        (
            "damaged",
            form(picture("png").slice(..12), "image/png", "avatar"),
            "validation.uploadContentMismatch",
        ),
        (
            "pixels",
            form(png(30_000, 30_000), "image/png", "avatar"),
            "validation.uploadTooManyPixels",
        ),
        ("purpose", form(picture("png"), "image/png", "other"), invalid),
        ("capitals", form(picture("png"), "image/png", "Avatar"), invalid),
        ("no purpose", Form::default().text("file", "a"), invalid),
        ("no file", Form::default().text("purpose", "avatar"), "validation.uploadEmpty"),
        (
            "text as file",
            Form::default().text("purpose", "avatar").text("file", "a"),
            "validation.uploadEmpty",
        ),
    ] {
        let refused = site.upload(Person::Owner, form).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", message), "{name}");
    }
    let no_form = site.send(Person::Owner, Method::POST, "/uploads", &json!({})).await;
    assert_eq!(no_form.failure(), (400, "VALIDATION_ERROR", invalid));
    let torn = site.request(Person::Owner, Method::POST, "/uploads");
    let torn = torn
        .header(CONTENT_TYPE, "multipart/form-data; boundary=a")
        .body("--a\r\ncontent-disp");
    assert_eq!(Site::reply(torn).await.failure(), (400, "VALIDATION_ERROR", invalid));
    assert_eq!(storage.take(), [""; 0]);

    // The largest picture that is fine.
    large.truncate(3 * MEGABYTE);
    site.upload(Person::Owner, form(large, "image/png", "avatar")).await.data();
    site.upload(Person::Owner, form(png(10_000, 5_000), "image/png", "avatar"))
        .await
        .data();
    storage.take();

    let send = |person| site.upload(person, form(picture("png"), "image/png", "avatar"));
    assert_eq!(send(Person::Nobody).await.failure().0, 401);
    assert_eq!(send(Person::Newcomer).await.failure().1, "PROFILE_REQUIRED");
    for origin in [None, Some("https://evil.gumyo.net"), Some("null")] {
        let request = site.request(Person::Owner, Method::POST, "/uploads");
        let mut request = form(picture("png"), "image/png", "avatar").send(request).build().unwrap();
        request.headers_mut().remove("origin");
        if let Some(origin) = origin {
            request.headers_mut().insert("origin", origin.parse().unwrap());
        }
        let response = site.client.execute(request).await.unwrap();
        let reply = Reply {
            status: response.status().as_u16(),
            body: response.json().await.unwrap(),
        };
        assert_eq!(reply.failure(), (403, "ORIGIN_NOT_ALLOWED", "ORIGIN_NOT_ALLOWED"), "{origin:?}");
    }
    let limited = (429, "RATE_LIMITED", "error.uploadRateLimited");
    let add = "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size, created_at)
        SELECT UUID(), 'compare-user-normal', 'post', UUID(), '', '', 1, UTC_TIMESTAMP(3) - INTERVAL 59 MINUTE
        FROM information_schema.columns LIMIT 29";
    site.run(add).await;
    send(Person::Editor).await.data();
    assert_eq!(send(Person::Editor).await.failure(), limited);
    send(Person::Viewer).await.data();
    site.run("UPDATE trip_upload SET created_at = UTC_TIMESTAMP(3) - INTERVAL 61 MINUTE")
        .await;
    send(Person::Editor).await.data();
    assert_eq!(storage.take().len(), 3);
    site.stop().await;
}

#[tokio::test]
async fn keeps_files_and_records_together() {
    let (site, storage) = start("upload_failures").await;
    let unavailable = (503, "FILE_STORAGE_UNAVAILABLE", "error.fileStorageUnavailable");
    let send = || site.upload(Person::Owner, form(picture("png"), "image/png", "avatar"));
    let (busy, down) = (StatusCode::TOO_MANY_REQUESTS, StatusCode::BAD_GATEWAY);
    storage.fail(&[busy, down]);
    send().await.data();
    assert_eq!(storage.take().len(), 3);
    storage.fail(&[down, down, down]);
    assert_eq!(send().await.failure(), unavailable);
    assert_eq!(storage.take().len(), 3);
    storage.fail(&[StatusCode::FORBIDDEN]);
    assert_eq!(send().await.failure(), unavailable);
    assert_eq!(storage.take().len(), 1);
    assert_eq!(site.count("trip_upload").await, 1);

    // What cannot be recorded does not stay in the storage.
    site.run("DELETE FROM trip_upload; ALTER TABLE trip_upload MODIFY mime varchar(3) NOT NULL")
        .await;
    assert_eq!(send().await.failure(), (500, "INTERNAL_ERROR", "error.internal"));
    let requests = storage.take();
    let [stored, deleted] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    let key = stored.strip_prefix("PUT ").unwrap().strip_suffix(" image/png").unwrap();
    assert_eq!(deleted, &format!("DELETE {key}"));
    site.stop().await;

    let site = Site::start("upload_off").await;
    let refused = site.upload(Person::Owner, form("", "", "").text("a", "b")).await;
    assert_eq!(refused.failure(), (503, "UPLOAD_NOT_CONFIGURED", "error.uploadNotConfigured"));
    site.stop().await;
}

#[tokio::test]
async fn only_purges_old_pictures_that_nothing_shows() {
    let (site, storage) = start("purge").await;
    let trip = &site.server.state.apps.trip;
    let id = site.create(Person::Owner).await;
    let mut pictures = std::collections::BTreeMap::new();
    for name in [
        "attached",
        "linked",
        "banner",
        "bannerurl",
        "avatar",
        "body",
        "wrapped",
        "hidden",
        "unused",
        "second",
    ] {
        // The oldest one goes first.
        let hours = if name == "unused" { 26 } else { 25 };
        pictures.insert(name, site.add_picture(name, hours).await);
    }
    site.add_picture("fresh", 23).await;
    let (id_of, url_of) = (|name: &str| pictures[name].0.clone(), |name: &str| pictures[name].1.clone());
    let bookings = json!([{ "title": "A", "attachments": [
        { "url": "https://example.test/a", "uploadId": id_of("attached") },
        { "url": format!("{}?w=1", url_of("linked")) },
    ] }]);
    site.put(Person::Owner, &format!("/trips/{id}/bookings"), bookings).await.data();
    let image = |url: &str| json!({ "type": "doc", "content": [{ "type": "image", "attrs": { "src": url } }] });
    let wrapped = format!(
        "/_next/image?url={}&w=640",
        url_of("wrapped").replace(':', "%3A").replace('/', "%2F")
    );
    let post = |name: &str, body: Value, deleted_at: &str| {
        format!(
            "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, deleted_at)
             SELECT '{name}', id, '{}', '', '{body}', '', {deleted_at} FROM trip_board LIMIT 1;",
            Person::Viewer.id()
        )
    };
    site.run(&format!(
        "UPDATE trip_profile SET banner_upload_id = '{}', image = '{}' WHERE user_id = '{}';
         UPDATE trip_profile SET banner_url = '{}' WHERE user_id = '{}';
         {}{}{}",
        id_of("banner"),
        url_of("avatar"),
        Person::Owner.id(),
        url_of("bannerurl"),
        Person::Viewer.id(),
        post("a", image(&url_of("body")), "NULL"),
        post("b", image(&wrapped), "NULL"),
        post("c", image(&url_of("hidden")), "NOW()"),
    ))
    .await;

    let found = |is_preview: bool, names: &[&str]| {
        let keys: Vec<_> = names.iter().map(|name| format!("uploads/post/2026/{name}.png")).collect();
        json!({ "isPreview": is_preview, "scanned": keys.len(), "deleted": keys })
    };
    let written = |purged| serde_json::to_value(purged).unwrap();
    let preview = written(trip.preview_picture_purge().await.unwrap());
    assert_eq!(preview, found(true, &["unused", "second"]));
    assert_eq!((storage.take(), site.names_of_pictures().await.len()), (Vec::new(), 11));

    // A file that cannot be deleted keeps its record, so that the next run tries again.
    storage.fail(&[StatusCode::FORBIDDEN]);
    let purged = written(trip.purge_pictures().await.unwrap());
    let expected = json!({ "isPreview": false, "scanned": 2, "deleted": ["uploads/post/2026/second.png"] });
    assert_eq!(purged, expected);
    assert_eq!(
        storage.take(),
        ["DELETE uploads/post/2026/unused.png", "DELETE uploads/post/2026/second.png"]
    );
    // One that is gone already is fine.
    storage.fail(&[StatusCode::NOT_FOUND]);
    assert_eq!(written(trip.purge_pictures().await.unwrap()), found(false, &["unused"]));
    assert_eq!(written(trip.purge_pictures().await.unwrap()), found(false, &[]));
    let left = [
        "attached",
        "avatar",
        "banner",
        "bannerurl",
        "body",
        "fresh",
        "hidden",
        "linked",
        "wrapped",
    ];
    assert_eq!(site.names_of_pictures().await, left);
    site.stop().await;
}

impl Site {
    /// Stores the uploads and what shows them, instead of those of the case before.
    async fn arrange(&self, case: &Value) {
        let owner = Person::Owner.id();
        self.run(
            "DELETE FROM trip_post; DELETE FROM trip_trip;
             UPDATE trip_profile SET image = NULL, banner_url = NULL, banner_upload_id = NULL; DELETE FROM trip_upload;",
        )
        .await;
        for upload in list(&case["uploads"]) {
            for id in list(&upload["ids"]) {
                let sql = "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size, created_at)
                    VALUES (?, ?, 'post', ?, '', 'image/png', 1, UTC_TIMESTAMP(3) - INTERVAL ? HOUR)";
                let sql = sqlx::query(sql).bind(id.as_str()).bind(owner).bind(upload["key"].as_str());
                sql.bind(upload["hours"].as_i64()).execute(&self.server.database).await.unwrap();
            }
        }
        self.run(&format!(
            "INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date)
                VALUES ('trip', '{owner}', '', '', '2026-01-01', '2026-01-01');
             INSERT INTO trip_booking (id, trip_id, title) VALUES ('booking', 'trip', '');"
        ))
        .await;
        let references = &case["references"];
        for attachment in references["attachments"].as_array().into_iter().flatten() {
            let sql = "INSERT INTO trip_booking_attachment (id, booking_id, url, upload_id) VALUES (UUID(), 'booking', ?, ?)";
            let sql = sqlx::query(sql)
                .bind(attachment["url"].as_str())
                .bind(attachment["uploadId"].as_str());
            sql.execute(&self.server.database).await.unwrap();
        }
        let profile = &references["profile"];
        let sql = sqlx::query("UPDATE trip_profile SET image = ?, banner_url = ?, banner_upload_id = ? WHERE user_id = ?");
        let sql = sql.bind(profile["image"].as_str()).bind(profile["bannerUrl"].as_str());
        let sql = sql.bind(profile["bannerUploadId"].as_str()).bind(owner);
        sql.execute(&self.server.database).await.unwrap();
        for post in references["posts"].as_array().into_iter().flatten() {
            let sql = "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, deleted_at)
                SELECT UUID(), id, ?, '', ?, '', IF(?, NOW(), NULL) FROM trip_board LIMIT 1";
            let sql = sqlx::query(sql).bind(owner).bind(&post["body"]).bind(post["isHidden"].as_bool());
            sql.execute(&self.server.database).await.unwrap();
        }
    }
}

/// The original was asked to purge the same uploads.
#[tokio::test]
async fn purges_what_the_original_purges() {
    let (site, storage) = start("purge_original").await;
    let trip = &site.server.state.apps.trip;
    for (case, expected) in golden::cases(include_str!("../../../../tools/compare/golden/trip/unused-uploads.json")) {
        site.arrange(&case).await;
        let preview = serde_json::to_value(trip.preview_picture_purge().await.unwrap()).unwrap();
        assert_eq!(storage.take(), [""; 0]);
        let purged = serde_json::to_value(trip.purge_pictures().await.unwrap()).unwrap();
        let sorted = |purged: &Value| {
            let mut keys: Vec<_> = list(&purged["deleted"]).iter().map(text).collect();
            keys.sort_unstable();
            json!({ "scanned": purged["scanned"], "deleted": keys })
        };
        assert_eq!(sorted(&purged), expected, "{}", case["name"]);
        assert_eq!(preview["scanned"], expected["scanned"], "{}", case["name"]);
        // Two records never have the same file, but if they had, the preview would name it for both.
        if list(&expected["deleted"]).len() == usize::try_from(expected["scanned"].as_u64().unwrap()).unwrap() {
            assert_eq!(sorted(&preview), expected, "{}", case["name"]);
        }
        let deleted = list(&purged["deleted"]);
        let requests: Vec<_> = deleted.iter().map(|key| format!("DELETE {}", text(key))).collect();
        assert_eq!(storage.take(), requests, "{}", case["name"]);
    }
    site.stop().await;
}

/// The bookings of a trip that shows these.
fn show(pictures: &[&(String, String)]) -> Value {
    let attachments = pictures
        .iter()
        .map(|(id, url)| json!({ "kind": "image", "url": url, "uploadId": id }));
    json!([{ "title": "A", "attachments": attachments.collect::<Vec<_>>() }])
}

#[tokio::test]
async fn deletes_what_a_trip_stops_showing() {
    let (site, storage) = start("release").await;
    let id = site.create(Person::Owner).await;
    let other = site.create(Person::Owner).await;
    let (first, second, third) = (
        site.add_picture("first", 0).await,
        site.add_picture("second", 0).await,
        site.add_picture("third", 0).await,
    );
    let save = async |trip: &str, pictures: &[&(String, String)]| {
        site.put(Person::Owner, &format!("/trips/{trip}/bookings"), show(pictures))
            .await
            .data();
        site.settle().await;
    };
    save(&id, &[&first, &second, &third]).await;
    save(&other, &[&second]).await;
    assert_eq!(storage.take(), [""; 0]);
    save(&id, &[&third]).await;
    assert_eq!(storage.take(), ["DELETE uploads/post/2026/first.png"]);
    assert_eq!(site.names_of_pictures().await, ["second", "third"]);

    let mut template = sample();
    template["bookings"] = json!([]);
    site.put(Person::Owner, &format!("/trips/{id}/content"), template).await.data();
    site.settle().await;
    assert_eq!(storage.take(), ["DELETE uploads/post/2026/third.png"]);
    storage.fail(&[StatusCode::BAD_GATEWAY; 3]);
    site.delete(Person::Owner, &format!("/trips/{other}")).await.data();
    site.settle().await;
    assert_eq!(storage.take().len(), 3);
    assert_eq!(site.names_of_pictures().await, ["second"], "the scheduled purge tries again");

    // The files of a deleted user go with the user, wherever they were shown.
    let trip = text(&site.send(Person::Viewer, Method::POST, "/trips", &new_trip()).await.data()["id"]);
    let saved = site
        .upload(Person::Viewer, form(picture("png"), "image/png", "booking"))
        .await
        .data();
    let shown = (text(&saved["id"]), text(&saved["url"]));
    site.put(Person::Viewer, &format!("/trips/{trip}/bookings"), show(&[&shown]))
        .await
        .data();
    storage.take();
    site.administrate("remove-user", Person::Viewer).await;
    site.settle().await;
    let key = shown.1.strip_prefix(&format!("{PUBLIC_URL}/")).unwrap();
    assert_eq!(storage.take(), [format!("DELETE {key}")]);
    assert_eq!(site.names_of_pictures().await, ["second"]);
    site.stop().await;
}

#[tokio::test]
async fn answers_while_the_storage_does_not() {
    let (site, storage) = start("release_stalled").await;
    let mut bookings = Vec::new();
    for number in 0..8 {
        let picture = site.add_picture(&format!("picture{number}"), 0).await;
        let path = format!("/trips/{}/bookings", site.create(Person::Owner).await);
        site.put(Person::Owner, &path, show(&[&picture])).await.data();
        bookings.push(path);
    }
    storage.stall(true);
    for path in &bookings {
        site.put(Person::Owner, path, show(&[])).await.data();
    }
    let started = Instant::now();
    for _ in 0..5 {
        site.get(Person::Nobody, "/boards").await.data();
        sleep(Duration::from_millis(100)).await;
    }
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(storage.take().len(), 1, "one picture at a time");
    storage.stall(false);
    site.settle().await;
    assert_eq!(storage.take().len(), 7);
    assert_eq!(site.names_of_pictures().await, [""; 0]);
    site.stop().await;
}

#[tokio::test]
async fn keeps_all_files_unless_it_may_delete_them() {
    let (site, storage) = start_configured("release_off", false).await;
    let (shown, old) = (site.add_picture("shown", 0).await, site.add_picture("old", 25).await);
    let path = format!("/trips/{}/bookings", site.create(Person::Owner).await);
    site.put(Person::Owner, &path, show(&[&shown, &old])).await.data();
    site.put(Person::Owner, &path, show(&[])).await.data();
    let purged = site.server.state.apps.trip.purge_pictures().await.unwrap();
    let expected = json!({ "isPreview": true, "scanned": 1, "deleted": ["uploads/post/2026/old.png"] });
    assert_eq!(serde_json::to_value(purged).unwrap(), expected);
    site.settle().await;
    assert_eq!(site.names_of_pictures().await, ["old", "shown"]);

    site.upload(Person::Viewer, form(picture("png"), "image/png", "avatar"))
        .await
        .data();
    assert_eq!(storage.take().len(), 1);
    site.administrate("remove-user", Person::Viewer).await;
    site.settle().await;
    assert_eq!(storage.take(), [""; 0]);
    site.stop().await;
}

impl Site {
    /// Deletes a user the way the console of the blog does.
    async fn remove_from_blog(&self, person: Person) {
        let address = format!("http://{}/api/blog/admin/users/{}", self.server.address, person.id());
        let request = self.client.delete(address).header("cookie", self.cookie(Person::Owner).unwrap());
        let response = request.header("origin", "https://hub.example.test").send().await.unwrap();
        assert_eq!(response.status(), 200, "{:?}", response.text().await);
    }

    async fn remove(&self, person: Person, is_from_blog: bool) {
        if is_from_blog {
            self.remove_from_blog(person).await;
        } else {
            self.administrate("remove-user", person).await;
        }
    }

    async fn add_post(&self, id: &str) {
        self.run(&format!(
            "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt) SELECT '{id}', id, '{}', 'A', '{{}}', '' FROM trip_board LIMIT 1",
            Person::Owner.id()
        ))
        .await;
    }
}

/// Requests of the user that end while the user is being deleted.
#[tokio::test]
async fn forgets_what_a_user_adds_at_the_last_moment() {
    let (site, storage) = start("deleted_meanwhile").await;
    for (person, is_from_blog) in [(Person::Editor, false), (Person::Viewer, true)] {
        let (post, id) = (format!("post-{is_from_blog}"), person.id());
        site.add_post(&post).await;
        let mut request = site.server.database.begin().await.unwrap();
        for sql in [
            format!("UPDATE trip_post SET like_count = 1 WHERE id = '{post}'"),
            format!("INSERT INTO trip_post_like (user_id, post_id) VALUES ('{id}', '{post}')"),
            format!(
                "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size) VALUES (UUID(), '{id}', 'post', '{post}', '', '', 1)"
            ),
        ] {
            raw_sql(AssertSqlSafe(sql)).execute(&mut *request).await.unwrap();
        }
        let finish = async {
            sleep(Duration::from_millis(500)).await;
            request.commit().await.unwrap();
        };
        tokio::join!(site.remove(person, is_from_blog), finish);
        site.settle().await;
        assert_eq!(site.count(&format!("trip_post WHERE id = '{post}' AND like_count = 0")).await, 1);
        assert_eq!(storage.take(), [format!("DELETE {post}")]);
    }
    site.stop().await;
}

/// Requests lock the post first and the user second, which is the other way around.
#[tokio::test]
async fn deletes_a_user_whose_request_is_in_the_way() {
    let site = Site::start("deleted_deadlock").await;
    for (person, is_from_blog) in [(Person::Editor, false), (Person::Viewer, true)] {
        let (post, id) = (format!("post-{is_from_blog}"), person.id());
        site.add_post(&post).await;
        site.run(&format!("INSERT INTO trip_post_like (user_id, post_id) VALUES ('{id}', '{post}')"))
            .await;
        let mut request = site.server.database.begin().await.unwrap();
        // The database gives up the transaction that has changed less, which has to be the other one.
        let count = format!("UPDATE trip_post SET comment_count = comment_count + 1 WHERE id = '{post}';");
        raw_sql(AssertSqlSafe(count.repeat(100))).execute(&mut *request).await.unwrap();
        let finish = async {
            sleep(Duration::from_millis(500)).await;
            let comment = format!("INSERT INTO trip_comment (id, post_id, author_id, body) VALUES (UUID(), '{post}', '{id}', 'a')");
            raw_sql(AssertSqlSafe(comment)).execute(&mut *request).await.unwrap();
            request.commit().await.unwrap();
        };
        tokio::join!(site.remove(person, is_from_blog), finish);
        let left = format!("trip_post WHERE id = '{post}' AND like_count = 0 AND comment_count = 0");
        assert_eq!(site.count(&left).await, 1);
        assert_eq!(site.count(&format!("trip_profile WHERE user_id = '{id}'")).await, 0);
    }
    site.stop().await;
}
