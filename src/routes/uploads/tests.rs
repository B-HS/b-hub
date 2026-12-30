use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{DefaultBodyLimit, Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_REQUEST_HEADERS, ACCESS_CONTROL_REQUEST_METHOD, CONTENT_LENGTH, CONTENT_TYPE,
            COOKIE, ORIGIN, RETRY_AFTER,
        },
    },
    response::{IntoResponse, Response},
};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{query, query_as, query_scalar, raw_sql};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    time::{sleep, timeout},
};
use uuid::Uuid;

use super::{SMALL_BODY, is_drive_key};
use crate::{
    auth::ProviderCredentials,
    drive::MAX_PICTURE_BYTES,
    storage::StorageConfig,
    testing::{Actor, Answer, TestServer},
};

const BOUNDARY: &str = "boundary-of-the-tests";
const MISSING: &str = "Missing assetId, s3Key, or uploadToken";
const OBJECTS: &str = "/r2.example.test/files/";
const DRIVE_FILES: &str = "/www.googleapis.com/drive/v3/files";
const DRIVE_UPLOADS: &str = "/www.googleapis.com/upload/drive/v3/files";
const MIB: usize = 1024 * 1024;
const MAX_BYTES: usize = 120 * MIB;

/// Stands in for object storage and Google.
#[derive(Clone, Default)]
struct Cloud {
    kept: Arc<Mutex<Kept>>,
    is_stalled: watch::Sender<bool>,
}

#[derive(Default)]
struct Kept {
    /// The types and contents of objects by their keys.
    objects: BTreeMap<String, (String, Bytes)>,
    /// The metadata of the files and folders on the drive. Their numbers are their places.
    drive: Vec<Value>,
    /// The types and contents of the files there.
    contents: Vec<(String, Bytes)>,
    /// The numbers of the files there that were deleted.
    deleted: Vec<String>,
    /// How many uploads are still going to fail there.
    failing_objects: usize,
    failing_files: usize,
}

impl Cloud {
    async fn start(&self) -> String {
        let answer = async |State(cloud): State<Self>, request: Request| {
            let is_upload = request.uri().path() == DRIVE_UPLOADS;
            let answer = cloud.answer(request).await;
            if is_upload {
                cloud.is_stalled.subscribe().wait_for(|is_stalled| !is_stalled).await.unwrap();
            }
            answer
        };
        let router = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::disable())
            .with_state(self.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        address
    }

    async fn answer(&self, request: Request) -> Response {
        let (head, body) = request.into_parts();
        let content = to_bytes(body, usize::MAX).await.unwrap();
        let content_type = head
            .headers
            .get(CONTENT_TYPE)
            .map_or("", |value| value.to_str().unwrap())
            .to_owned();
        let path = head.uri.path().to_owned();
        let mut kept = self.kept.lock().unwrap();
        if let Some(key) = path.strip_prefix(OBJECTS) {
            let key = percent_encoding::percent_decode_str(key).decode_utf8().unwrap().into_owned();
            return match head.method {
                Method::PUT if kept.failing_objects > 0 => {
                    kept.failing_objects -= 1;
                    StatusCode::SERVICE_UNAVAILABLE.into_response()
                }
                Method::PUT => {
                    assert!(head.headers.contains_key(CONTENT_LENGTH), "the storage needs the length");
                    kept.objects.insert(key, (content_type, content));
                    StatusCode::OK.into_response()
                }
                Method::DELETE => {
                    kept.objects.remove(&key);
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => match kept.objects.get(&key) {
                    Some((content_type, _)) => [(CONTENT_TYPE, content_type.clone())].into_response(),
                    None => StatusCode::NOT_FOUND.into_response(),
                },
            };
        }
        let number = kept.drive.len();
        let answer = match (head.method, path.as_str()) {
            (_, "/oauth2.googleapis.com/token") => json!({ "access_token": "access", "expires_in": 3600 }),
            (Method::GET, DRIVE_FILES) => {
                let query = url::form_urlencoded::parse(head.uri.query().unwrap().as_bytes());
                let query = query.into_owned().find(|(name, _)| name == "q").unwrap().1;
                let is_wanted = |file: &Value| {
                    let quoted = |value: &Value| format!("'{}'", value.as_str().unwrap());
                    query.starts_with(&format!(
                        "{} in parents and name={} and",
                        quoted(&file["parents"][0]),
                        quoted(&file["name"])
                    ))
                };
                let found = kept
                    .drive
                    .iter()
                    .position(is_wanted)
                    .map(|number| json!({ "id": number.to_string() }));
                json!({ "files": Vec::from_iter(found) })
            }
            (Method::POST, DRIVE_FILES) => {
                kept.drive.push(serde_json::from_slice(&content).unwrap());
                json!({ "id": number.to_string() })
            }
            (Method::POST, DRIVE_UPLOADS) if kept.failing_files > 0 => {
                kept.failing_files -= 1;
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            (Method::POST, DRIVE_UPLOADS) => {
                assert_eq!(head.headers["authorization"], "Bearer access");
                let boundary = content_type.strip_prefix("multipart/related; boundary=").unwrap();
                let (metadata, file) = parts_of(&content, boundary);
                kept.drive.push(serde_json::from_slice(&metadata.1).unwrap());
                kept.contents.push(file);
                json!({ "id": number.to_string() })
            }
            (Method::DELETE, path) => {
                kept.deleted.push(path.rsplit('/').next().unwrap().to_owned());
                return StatusCode::NO_CONTENT.into_response();
            }
            (method, path) => panic!("nobody expected {method} {path}"),
        };
        axum::Json(answer).into_response()
    }

    fn fail(&self, objects: usize, files: usize) {
        let mut kept = self.kept.lock().unwrap();
        (kept.failing_objects, kept.failing_files) = (objects, files);
    }

    fn objects(&self) -> BTreeMap<String, (String, Bytes)> {
        self.kept.lock().unwrap().objects.clone()
    }

    /// The paths of everything on the drive.
    fn paths(&self) -> Vec<String> {
        let kept = self.kept.lock().unwrap();
        let path = |file: &Value| {
            let mut file = file.clone();
            let mut path = file["name"].as_str().unwrap().to_owned();
            while let Ok(parent) = file["parents"][0].as_str().unwrap().parse::<usize>() {
                file = kept.drive[parent].clone();
                path = format!("{}/{path}", file["name"].as_str().unwrap());
            }
            path
        };
        kept.drive.iter().map(path).collect()
    }
}

type Part = (String, Bytes);

/// Reads the two parts of what is sent to Google: their types and contents.
fn parts_of(content: &Bytes, boundary: &str) -> (Part, Part) {
    let find = |from: usize, text: &str| {
        from + content[from..]
            .windows(text.len())
            .position(|part| part == text.as_bytes())
            .unwrap()
    };
    let head_of = |start: usize| {
        let end = find(start, "\r\n\r\n");
        let head = str::from_utf8(&content[start..end]).unwrap();
        (head.trim().strip_prefix("Content-Type: ").unwrap().to_owned(), end + 4)
    };
    let separator = format!("\r\n--{boundary}");
    let (metadata_type, start) = head_of(boundary.len() + 2);
    let end = find(start, &separator);
    let (file_type, file_start) = head_of(end + separator.len());
    let file_end = content.len() - separator.len() - 2;
    assert_eq!(content[file_end..], *format!("{separator}--").as_bytes());
    (
        (metadata_type, content.slice(start..end)),
        (file_type, content.slice(file_start..file_end)),
    )
}

/// Reads how an answer begins.
async fn read_status(connection: &mut TcpStream) -> String {
    let mut answer = [0; 12];
    timeout(Duration::from_secs(20), connection.read_exact(&mut answer))
        .await
        .expect("there is an answer soon")
        .unwrap();
    String::from_utf8(answer.to_vec()).unwrap()
}

/// A server that takes files, next to the places where it stores them.
struct Site {
    server: Box<TestServer>,
    cloud: Cloud,
    folder: PathBuf,
}

/// What the hub hands out for a file.
#[derive(Clone)]
struct Ticket {
    asset_id: String,
    s3_key: String,
    upload_token: String,
}

/// A form as browsers send it.
#[derive(Default)]
struct Form(Vec<u8>);

impl Form {
    fn text(mut self, name: &str, value: &str) -> Self {
        let head = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");
        self.0.extend(head.as_bytes());
        self
    }

    fn file(mut self, name: &str, mime_type: &str, content: &[u8]) -> Self {
        let head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {mime_type}\r\n\r\n"
        );
        self.0.extend([head.as_bytes(), content, b"\r\n"].concat());
        self
    }

    fn ticket(self, ticket: &Ticket) -> Self {
        self.text("assetId", &ticket.asset_id)
            .text("s3Key", &ticket.s3_key)
            .text("uploadToken", &ticket.upload_token)
    }

    fn end(mut self) -> Vec<u8> {
        self.0.extend(format!("--{BOUNDARY}--\r\n").as_bytes());
        self.0
    }
}

fn form(ticket: &Ticket, mime_type: &str, content: &[u8]) -> Vec<u8> {
    Form::default().file("a.bin", mime_type, content).ticket(ticket).end()
}

fn headers(origin: &'static str) -> HeaderMap {
    let content_type = format!("multipart/form-data; boundary={BOUNDARY}");
    HeaderMap::from_iter([
        (CONTENT_TYPE, content_type.parse().unwrap()),
        (ORIGIN, HeaderValue::from_static(origin)),
    ])
}

fn failure(answer: &Answer) -> (u16, &str) {
    assert_eq!(answer.body["success"], false, "{}", answer.body);
    assert_eq!(answer.headers[ACCESS_CONTROL_ALLOW_ORIGIN], "https://storage.gumyo.net");
    (answer.status.as_u16(), answer.body["error"].as_str().unwrap())
}

impl Site {
    async fn start(name: &str) -> Self {
        Self::start_with(name, true).await
    }

    async fn start_with(name: &str, has_drive: bool) -> Self {
        let cloud = Cloud::default();
        let stand_in = cloud.start().await;
        let folder = std::env::temp_dir().join(format!("hub-uploads-{}", Uuid::new_v4()));
        let upload_directory = folder.clone();
        let server = TestServer::start_configured(name, move |config| {
            config.stand_in = Some(stand_in.parse().unwrap());
            config.storage = Some(StorageConfig {
                endpoint: "https://r2.example.test".parse().unwrap(),
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
            config.google = has_drive.then(|| ProviderCredentials {
                client_id: "id".to_owned(),
                client_secret: "secret".to_owned(),
                scopes: Vec::new(),
            });
            config.google_drive_root_folder_id = "root-folder".to_owned();
            config.upload_server_secret = Some("test-upload-secret".to_owned());
            config.max_upload_bytes = MAX_BYTES as u64;
            config.upload_disk_bytes = 200 * MIB as u64;
            config.upload_directory = upload_directory;
        });
        let server = Box::new(Box::pin(server).await);
        let grow = "UPDATE user SET storage_quota_bytes = 1 << 40";
        raw_sql(grow).execute(&server.database).await.unwrap();
        Self { server, cloud, folder }
    }

    async fn prepare(&self, name: &str, mime_type: &str, size: usize) -> Ticket {
        let body = json!({ "originalName": name, "mimeType": mime_type, "sizeBytes": size, "folderId": null, "fileHash": "" });
        let headers = HeaderMap::from_iter([(CONTENT_TYPE, HeaderValue::from_static("application/json"))]);
        let answer = self
            .server
            .request_with(
                Method::POST,
                Actor::User,
                "/api/drive/assets/prepare",
                headers,
                body.to_string().into(),
            )
            .await;
        assert_eq!(
            answer.body["data"]["uploadUrl"], "https://hub.example.test/upload",
            "{}",
            answer.body
        );
        Ticket::read(&answer)
    }

    async fn prepare_image(&self) -> Ticket {
        let answer = self.server.request(Method::POST, Actor::Editor, "/api/blog/images/prepare").await;
        assert_eq!(answer.body["data"]["uploadUrl"], "https://hub.example.test/upload?kind=picture");
        Ticket::read(&answer)
    }

    async fn send(&self, body: Vec<u8>) -> Answer {
        self.server.post("/upload", headers("https://storage.gumyo.net"), body).await
    }

    async fn send_image(&self, body: Vec<u8>) -> Answer {
        self.server
            .post("/upload?kind=picture", headers("https://storage.gumyo.net"), body)
            .await
    }

    /// The status, the tiers, the size, the hash and whether the token is still there.
    async fn record(&self, ticket: &Ticket) -> (String, String, i64, String, bool) {
        query_as("SELECT upload_status, storage_tiers, size_bytes, file_hash, upload_token IS NOT NULL FROM cloud_assets WHERE id = ?")
            .bind(&ticket.asset_id)
            .fetch_one(&self.server.database)
            .await
            .unwrap()
    }

    async fn status(&self, ticket: &Ticket) -> String {
        self.record(ticket).await.0
    }

    /// Begins to send a form and leaves the connection open.
    async fn begin(&self, path: &str, length: usize, start: &[u8]) -> TcpStream {
        let mut connection = TcpStream::connect(self.server.address).await.unwrap();
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: hub\r\ncontent-type: multipart/form-data; boundary={BOUNDARY}\r\ncontent-length: {length}\r\n\r\n"
        );
        connection.write_all(head.as_bytes()).await.unwrap();
        connection.write_all(start).await.unwrap();
        connection
    }

    async fn wait_for<T: PartialEq>(&self, read: impl AsyncFn() -> T, expected: T) {
        let is_reached = async {
            while read().await != expected {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(20), is_reached).await.expect("this happens soon");
    }

    async fn stop(self) {
        self.server.stop().await;
        fs::remove_dir(&self.folder).expect("no file is left");
    }
}

impl Ticket {
    fn read(answer: &Answer) -> Self {
        let data = &answer.body["data"];
        let text = |name: &str| data[name].as_str().map_or_else(|| data[name].to_string(), str::to_owned);
        Self {
            asset_id: text("assetId"),
            s3_key: text("s3Key"),
            upload_token: text("uploadToken"),
        }
    }
}

#[test]
fn accepts_only_keys_of_the_drive() {
    for key in ["users/u1/2f0c6d5e/hello.txt", "users/u1/2f0c6d5e/보고서 v2.pdf"] {
        assert!(is_drive_key(key), "{key}");
    }
    for key in [
        "a1b2c3.webp",
        "mail/attachments/1/2/a.pdf",
        "users/u1/../../a1b2c3.webp",
        "users/u1/2f0c6d5e/",
        "users/u1/../a.txt",
        "users\\u1\\2f0c6d5e\\a.txt",
        "",
    ] {
        assert!(!is_drive_key(key), "{key}");
    }
}

#[tokio::test]
async fn stores_a_file_in_both_places() {
    let site = Site::start("uploads_both").await;
    let content = "안녕".repeat(100_000).into_bytes();
    let ticket = site.prepare("보고서 1.txt", "text/plain", content.len()).await;
    let answer = site.send(form(&ticket, "text/html", &content)).await;
    assert_eq!(
        (answer.status.as_u16(), &answer.body),
        (200, &json!({ "success": true, "message": "Uploaded to L1,L3" }))
    );
    let hash = hex::encode(Sha256::digest(&content));
    let size = i64::try_from(content.len()).unwrap();
    assert_eq!(
        site.record(&ticket).await,
        ("ready".to_owned(), "L1,L3".to_owned(), size, hash, false)
    );

    // The type is the one that the hub knows, not the one in the form.
    let expected = ("text/plain".to_owned(), Bytes::from(content));
    assert_eq!(site.cloud.objects(), BTreeMap::from([(ticket.s3_key.clone(), expected.clone())]));
    assert_eq!(site.cloud.kept.lock().unwrap().contents, [expected]);
    assert_eq!(site.cloud.paths().last(), Some(&ticket.s3_key));
    let google_drive_id: String = query_scalar("SELECT gdrive_file_id FROM cloud_assets WHERE id = ?")
        .bind(&ticket.asset_id)
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    assert_eq!(google_drive_id, "3");

    // The folders of the user are there already, and a ticket is only good for one file.
    let second = site.prepare("b.txt", "text/plain", 3).await;
    let odd_name = Form::default().file("b\\", "text/plain", b"abc").ticket(&second).end();
    assert_eq!(site.send(odd_name).await.status, 200);
    let paths = site.cloud.paths();
    assert_eq!((paths.len(), paths.last()), (6, Some(&second.s3_key)));
    assert_eq!(
        failure(&site.send(form(&second, "text/plain", b"abc")).await),
        (401, "Upload not authorized")
    );
    site.stop().await;
}

#[tokio::test]
async fn keeps_large_files_on_google_drive_alone() {
    let site = Site::start("uploads_large").await;
    let content = vec![7; 100 * MIB + 1];
    let ticket = site.prepare("a.bin", "application/octet-stream", content.len()).await;
    let answer = site.send(form(&ticket, "application/octet-stream", &content)).await;
    assert_eq!(answer.body, json!({ "success": true, "message": "Uploaded to L3" }));
    assert_eq!(site.record(&ticket).await.1, "L3");
    assert!(site.cloud.objects().is_empty());
    assert!(site.cloud.kept.lock().unwrap().contents[0].1 == content);
    site.stop().await;
}

#[tokio::test]
async fn stores_files_wherever_it_can() {
    let site = Site::start("uploads_failures").await;
    for (objects, files, tiers) in [(1, 1, "L1,L3"), (2, 0, "L3"), (0, 2, "L1")] {
        site.cloud.fail(objects, files);
        let content = format!("{objects} {files}");
        let ticket = site.prepare("a.txt", "text/plain", content.len()).await;
        let answer = site.send(form(&ticket, "text/plain", content.as_bytes())).await;
        assert_eq!(answer.body["message"], format!("Uploaded to {tiers}"));
        assert_eq!(site.record(&ticket).await.1, tiers);
    }
    site.cloud.fail(2, 2);
    let ticket = site.prepare("a.txt", "text/plain", 4).await;
    let answer = site.send(form(&ticket, "text/plain", b"lost")).await;
    assert_eq!(failure(&answer), (500, "All storage tiers failed"));
    let (status, tiers, .., has_token) = site.record(&ticket).await;
    assert_eq!((status.as_str(), tiers.as_str(), has_token), ("failed", "", false));
    site.server.settle().await;
    let recorded: Vec<String> = query_scalar("SELECT error_code FROM log_events WHERE service = 'b-hub-drive'")
        .fetch_all(&site.server.database)
        .await
        .unwrap();
    assert_eq!(recorded, ["UPLOAD_NOT_STORED"]);
    site.stop().await;
}

#[tokio::test]
async fn works_without_google_drive() {
    let site = Site::start_with("uploads_no_drive", false).await;
    let mut png = Cursor::new(Vec::new());
    RgbaImage::new(300, 150).write_to(&mut png, ImageFormat::Png).unwrap();
    let ticket = site.prepare("a.png", "image/png", png.get_ref().len()).await;
    let answer = site.send(form(&ticket, "image/png", png.get_ref())).await;
    assert_eq!(answer.body["message"], "Uploaded to L1");
    let preview: Vec<u8> = query_scalar("SELECT thumbnail_blob FROM cloud_assets WHERE id = ?")
        .bind(&ticket.asset_id)
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    let preview = image::load_from_memory(&preview).unwrap();
    assert_eq!((preview.width(), preview.height()), (100, 50));
    site.stop().await;
}

#[tokio::test]
async fn words_mistakes_like_the_server_before() {
    let site = Site::start("uploads_mistakes").await;
    let ticket = site.prepare("a.txt", "text/plain", 3).await;
    let with = |change: fn(&mut Ticket)| {
        let mut ticket = ticket.clone();
        change(&mut ticket);
        form(&ticket, "text/plain", b"abc")
    };
    for (body, status, message) in [
        (Form::default().ticket(&ticket).end(), 400, "No file provided"),
        (Form::default().text("file", "abc").ticket(&ticket).end(), 400, "No file provided"),
        (b"{}".to_vec(), 400, "The form could not be read"),
        (with(|ticket| ticket.upload_token.clear()), 400, MISSING),
        (with(|ticket| ticket.asset_id = "abc".to_owned()), 400, MISSING),
        (with(|ticket| ticket.asset_id = "0".to_owned()), 400, MISSING),
        (with(|ticket| ticket.asset_id = "1.5".to_owned()), 400, "Invalid assetId"),
        (with(|ticket| ticket.s3_key = "a1b2c3.webp".to_owned()), 500, "Invalid s3Key"),
        (with(|ticket| ticket.upload_token.push('a')), 401, "Upload not authorized"),
        (with(|ticket| ticket.asset_id = "999999".to_owned()), 401, "Upload not authorized"),
        (with(|ticket| ticket.s3_key.push('a')), 401, "Upload not authorized"),
    ] {
        assert_eq!(failure(&site.send(body).await), (status, message));
    }
    assert_eq!(site.status(&ticket).await, "preparing");

    // Nothing is stored that has another size than the hub was told.
    let answer = site.send(form(&ticket, "text/plain", b"abcd")).await;
    assert_eq!((answer.status.as_u16(), &answer.body["code"]), (400, &json!("VALIDATION_ERROR")));
    assert_eq!(site.status(&ticket).await, "failed");
    assert!(site.cloud.objects().is_empty() && site.cloud.paths().is_empty());

    site.server.settle().await;
    let errors: i64 = query_scalar("SELECT COUNT(*) FROM log_events WHERE severity >= 40 AND service = 'b-hub-drive'")
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    assert_eq!(errors, 0, "strangers must not fill the log of failures");
    site.stop().await;
}

#[tokio::test]
async fn reads_large_files_only_when_somebody_expects_them() {
    let site = Site::start("uploads_expected").await;
    let size = 5 * MIB;
    let content = vec![1; size];
    let stranger = Ticket {
        asset_id: "1".to_owned(),
        s3_key: "users/a/b/c".to_owned(),
        upload_token: "guess".to_owned(),
    };
    let length = form(&stranger, "text/plain", &content).len();
    for (length, status) in [(length, "HTTP/1.1 401"), (MAX_BYTES + MIB, "HTTP/1.1 413")] {
        let mut connection = site.begin("/upload", length, b"").await;
        assert_eq!(read_status(&mut connection).await, status);
        // Whoever goes on sending can do so for a moment. The answer would get lost otherwise.
        for _ in 0..10 {
            connection
                .write_all(&vec![0; 64 * 1024])
                .await
                .expect("the connection is still open");
            sleep(Duration::from_millis(20)).await;
        }
    }

    // From here on such a file is expected. The wrong ticket is refused at the end, or at once when it comes first.
    let ticket = site.prepare("a.bin", "text/plain", size).await;
    assert_eq!(
        failure(&site.send(form(&stranger, "text/plain", &content)).await),
        (401, "Upload not authorized")
    );
    let start = Form::default().ticket(&stranger).file("a.bin", "text/plain", b"").0;
    assert_eq!(read_status(&mut site.begin("/upload", length, &start).await).await, "HTTP/1.1 401");
    let answer = site
        .send(Form::default().ticket(&ticket).file("a.bin", "text/plain", &content).end())
        .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    site.stop().await;
}

#[tokio::test]
async fn needs_to_know_how_much_comes() {
    let site = Site::start("uploads_length").await;
    let mut connection = TcpStream::connect(site.server.address).await.unwrap();
    let head = "POST /upload HTTP/1.1\r\nhost: hub\r\ntransfer-encoding: chunked\r\ncontent-type: multipart/form-data; boundary=a\r\n\r\n";
    connection.write_all(head.as_bytes()).await.unwrap();
    assert_eq!(read_status(&mut connection).await, "HTTP/1.1 411");
    drop(connection);
    site.server.stop().await;
}

#[tokio::test]
async fn forgets_files_that_break_off() {
    let site = Site::start("uploads_broken").await;
    let size = 5 * MIB;
    let ticket = site.prepare("a.bin", "text/plain", size).await;
    let body = form(&ticket, "text/plain", &vec![1; size]);
    let connection = site.begin("/upload", body.len(), &body[..body.len() / 2]).await;
    let files = async || fs::read_dir(&site.folder).map_or(usize::MAX, Iterator::count);
    site.wait_for(files, 0).await;
    drop(connection);
    // The same ticket still works, because nothing of the file was stored.
    assert_eq!(site.send(body).await.status, 200);

    // Nobody keeps a place by sending nothing, or next to nothing.
    let size = 100 * MIB;
    let ticket = site.prepare("b.bin", "text/plain", size).await;
    let body = form(&ticket, "text/plain", &[1; 100]);
    let length = size + body.len();
    let mut silent = site.begin("/upload", length, &body[..body.len() / 2]).await;
    assert_eq!(read_status(&mut silent).await, "HTTP/1.1 408");
    let mut slow = site.begin("/upload", length, &body[..body.len() / 2]).await;
    let (mut answers, mut parts) = slow.split();
    let mut answer = [0; 12];
    let keep_sending = async {
        while parts.write_all(b"a little").await.is_ok() {
            sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        read = answers.read_exact(&mut answer) => drop(read.unwrap()),
        () = keep_sending => {}
        () = sleep(Duration::from_secs(20)) => {}
    }
    assert_eq!(answer, *b"HTTP/1.1 408");
    drop((silent, slow));
    site.stop().await;
}

#[tokio::test]
async fn refuses_forms_that_do_not_end() {
    let site = Site::start("uploads_endless").await;
    // A large picture is only read while one is expected.
    let mut ticket = site.prepare_image().await;
    let start = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"");
    for body in [vec![b'a'; 4 * MIB], [start.as_bytes(), &vec![b'a'; 4 * MIB]].concat()] {
        assert_eq!(failure(&site.send_image(body).await), (400, "The form could not be read"));
    }
    ticket.upload_token = "a".repeat(5000);
    assert_eq!(
        failure(&site.send_image(form(&ticket, "image/png", b"a")).await),
        (400, "The form could not be read")
    );
    site.stop().await;
}

#[tokio::test]
async fn stores_files_whose_sender_has_left() {
    let site = Site::start("uploads_left").await;
    let ticket = site.prepare("a.txt", "text/plain", 3).await;
    site.cloud.is_stalled.send_replace(true);
    let body = form(&ticket, "text/plain", b"abc");
    let connection = site.begin("/upload", body.len(), &body).await;
    site.wait_for(async || site.cloud.paths().len(), 4).await;
    drop(connection);
    sleep(Duration::from_millis(100)).await;
    site.cloud.is_stalled.send_replace(false);
    site.wait_for(async || site.status(&ticket).await, "ready".to_owned()).await;
    assert_eq!(site.record(&ticket).await.1, "L1,L3");
    site.stop().await;
}

#[tokio::test]
async fn keeps_nothing_of_a_file_that_is_gone() {
    let site = Site::start("uploads_gone").await;
    let ticket = site.prepare("a.txt", "text/plain", 3).await;
    site.cloud.is_stalled.send_replace(true);
    let body = form(&ticket, "text/plain", b"abc");
    let deletion = async {
        site.wait_for(async || site.cloud.paths().len(), 4).await;
        let path = format!("/api/drive/assets/{}", ticket.asset_id);
        let answer = site.server.request(Method::DELETE, Actor::User, &path).await;
        assert_eq!(answer.status, 200, "{}", answer.body);
        // The same file can be sent again while the first one is still on its way.
        let again = site.prepare("a.txt", "text/plain", 3).await;
        site.cloud.is_stalled.send_replace(false);
        again
    };
    let (answer, again) = tokio::join!(site.send(body), deletion);
    assert_eq!(
        (answer.status.as_u16(), &answer.body["code"]),
        (404, &json!("DRIVE_ASSET_NOT_FOUND"))
    );
    assert!(site.cloud.objects().is_empty());
    assert_eq!(site.cloud.kept.lock().unwrap().deleted, ["3"]);
    let left: i64 = query_scalar("SELECT COUNT(*) FROM cloud_assets WHERE id = ?")
        .bind(&ticket.asset_id)
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(site.send(form(&again, "text/plain", b"abc")).await.status, 200);
    site.stop().await;
}

#[tokio::test]
async fn keeps_the_space_of_a_file_for_a_day_only() {
    let site = Site::start("uploads_late").await;
    let used = "SELECT CAST(SUM(size_bytes) AS SIGNED) FROM cloud_assets
        WHERE user_id = ? AND purpose <> 'mail'
          AND (upload_status = 'ready' OR (upload_status IN ('preparing', 'uploading') AND updated_at > NOW() - INTERVAL 1 DAY))";
    let (late, lost) = (
        site.prepare("a.txt", "text/plain", 3).await,
        site.prepare("b.txt", "text/plain", 3).await,
    );
    let grow_old = "UPDATE cloud_assets SET created_at = created_at - INTERVAL 25 HOUR, updated_at = updated_at - INTERVAL 25 HOUR
        WHERE id IN (?, ?)";
    let database = &site.server.database;
    sqlx::query(grow_old)
        .bind(&late.asset_id)
        .bind(&lost.asset_id)
        .execute(database)
        .await
        .unwrap();
    let owner: String = query_scalar("SELECT user_id FROM cloud_assets WHERE id = ?")
        .bind(&late.asset_id)
        .fetch_one(database)
        .await
        .unwrap();
    let used: i64 = query_scalar(used).bind(&owner).fetch_one(database).await.unwrap();
    let limit = "UPDATE user SET storage_quota_bytes = ? WHERE id = ?";
    sqlx::query(limit).bind(used + 2).bind(&owner).execute(database).await.unwrap();

    let answer = site.send(form(&late, "text/plain", b"abc")).await;
    assert_eq!(
        (answer.status.as_u16(), &answer.body["code"]),
        (413, &json!("DRIVE_QUOTA_EXCEEDED"))
    );
    assert_eq!(site.status(&late).await, "failed");
    assert!(site.cloud.objects().is_empty());
    // What was not stored needs no space.
    site.cloud.fail(2, 2);
    let answer = site.send(form(&lost, "text/plain", b"xyz")).await;
    assert_eq!(failure(&answer), (500, "All storage tiers failed"));
    assert_eq!(site.status(&lost).await, "failed");
    site.stop().await;
}

#[tokio::test]
async fn stores_a_file_once_however_often_it_is_sent() {
    let site = Site::start("uploads_twice").await;
    let ticket = site.prepare("a.txt", "text/plain", 3).await;
    let send = || site.send(form(&ticket, "text/plain", b"abc"));
    let (first, second, third) = tokio::join!(send(), send(), send());
    let mut statuses = [first, second, third].map(|answer| answer.status.as_u16());
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 401, 401]);
    assert_eq!(site.record(&ticket).await.1, "L1,L3");
    assert_eq!(site.cloud.kept.lock().unwrap().contents.len(), 1);
    site.stop().await;
}

#[tokio::test]
async fn gives_up_on_a_file_before_the_server_ends() {
    let site = Site::start("uploads_closing").await;
    let ticket = site.prepare("a.txt", "text/plain", 3).await;
    site.cloud.is_stalled.send_replace(true);
    site.cloud.fail(2, 0);
    let body = form(&ticket, "text/plain", b"abc");
    let closing = async {
        site.wait_for(async || site.cloud.paths().len(), 4).await;
        site.server.state.background.close();
    };
    let (answer, ()) = tokio::join!(site.send(body.clone()), closing);
    assert_eq!(failure(&answer), (500, "All storage tiers failed"));
    // The same file can be sent again right away.
    assert_eq!(site.status(&ticket).await, "failed");
    let answer = site.send(body).await;
    assert_eq!((answer.status.as_u16(), &answer.body["code"]), (503, &json!("SERVICE_UNAVAILABLE")));
    site.cloud.is_stalled.send_replace(false);
    site.stop().await;
}

#[tokio::test]
async fn tells_which_file_is_there_already() {
    let site = Site::start("uploads_duplicate").await;
    let content = b"the same";
    let (first, second) = tokio::join!(
        site.prepare("a.txt", "text/plain", content.len()),
        site.prepare("b.txt", "text/plain", content.len())
    );
    assert_eq!(site.send(form(&first, "text/plain", content)).await.status, 200);
    let answer = site.send(form(&second, "text/plain", content)).await;
    assert_eq!(failure(&answer).0, 409);
    assert_eq!(answer.body["code"], "DRIVE_DUPLICATE_FILE");
    assert_eq!(site.status(&second).await, "failed");
    assert_eq!(site.cloud.objects().into_keys().collect::<Vec<_>>(), [first.s3_key]);
    site.stop().await;
}

#[tokio::test]
async fn sends_files_away_while_there_is_no_room() {
    let site = Site::start("uploads_room").await;
    let size = 110 * MIB;
    let ticket = site.prepare("a.bin", "text/plain", size).await;
    let length = form(&ticket, "text/plain", &[]).len() + size;
    let start = Form::default().file("a.bin", "text/plain", b"").0;
    let mut first = site.begin("/upload", length, &start).await;
    site.wait_for(async || site.folder.exists(), true).await;
    let refused = site.begin("/upload", length, b"").await;
    let mut answer = String::new();
    let mut refused = tokio::io::BufReader::new(refused);
    let read = async {
        while !answer.ends_with("\r\n\r\n") {
            answer.push(char::from(refused.read_u8().await.unwrap()));
        }
    };
    let keep_sending = async {
        loop {
            first.write_all(b"a").await.unwrap();
            sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::select! {
        () = read => {}
        () = keep_sending => {}
        () = sleep(Duration::from_secs(10)) => panic!("nothing was answered"),
    }
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    assert!(answer.contains("retry-after: 30"), "{answer}");
    // Smaller ones and images still fit.
    let small = site.prepare("b.txt", "text/plain", 3).await;
    assert_eq!(site.send(form(&small, "text/plain", b"abc")).await.status, 200);
    drop((first, refused));
    site.stop().await;
}

#[tokio::test]
async fn answers_every_site_that_sends_files() {
    let site = Site::start("uploads_origins").await;
    for path in ["/upload", "/upload?kind=picture"] {
        for (origin, is_allowed) in [
            ("https://blog.gumyo.net", true),
            ("https://storage.gumyo.net", true),
            ("https://gumyo.net", true),
            ("https://evil.example.test", false),
        ] {
            // Browsers ask first when a page listens to the progress.
            let mut preflight = headers(origin);
            preflight.remove(CONTENT_TYPE);
            preflight.insert(ACCESS_CONTROL_REQUEST_METHOD, HeaderValue::from_static("POST"));
            preflight.insert(ACCESS_CONTROL_REQUEST_HEADERS, HeaderValue::from_static("content-type"));
            let answer = site
                .server
                .request_with(Method::OPTIONS, Actor::Nobody, path, preflight, Vec::new())
                .await;
            assert_eq!(answer.status, 200, "{path} {origin}");
            let allowed = |answer: &Answer| answer.headers.get(ACCESS_CONTROL_ALLOW_ORIGIN).is_some_and(|value| value == origin);
            assert_eq!(allowed(&answer), is_allowed, "{path} {origin}");
            let answer = site.server.post(path, headers(origin), Form::default().end()).await;
            assert_eq!((answer.status.as_u16(), allowed(&answer)), (400, is_allowed), "{path} {origin}");
        }
        // Cookies prove nothing here, and no other site may send them along.
        let mut foreign = headers("https://evil.example.test");
        foreign.insert(COOKIE, HeaderValue::from_static("a=1"));
        assert_eq!(site.server.post(path, foreign, Form::default().end()).await.status, 403, "{path}");
    }
    site.server.stop().await;
}

#[tokio::test]
async fn takes_nothing_without_the_secret() {
    let server = Box::pin(TestServer::start("uploads_secret")).await;
    for path in ["/upload", "/upload?kind=picture"] {
        let answer = server.post(path, headers("https://storage.gumyo.net"), Form::default().end()).await;
        assert_eq!(failure(&answer).0, 503, "{path}");
        assert_eq!(answer.body["code"], "SERVICE_NOT_CONFIGURED", "{path}");
        assert!(answer.headers.get(RETRY_AFTER).is_none());
    }
    server.stop().await;
}

fn encode(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut content = Cursor::new(Vec::new());
    picture.write_to(&mut content, format).unwrap();
    content.into_inner()
}

#[tokio::test]
async fn converts_images_of_the_blog() {
    let site = Site::start("uploads_image").await;
    let picture = RgbaImage::from_fn(320, 200, |x, _| Rgba([200, 30, 30, if x < 160 { 0 } else { 255 }]));
    let ticket = site.prepare_image().await;
    let content = encode(&picture.into(), ImageFormat::Png);
    let answer = site.send_image(form(&ticket, "image/png", &content)).await;
    let url = format!(
        "{}/{}",
        site.server.state.storage.public_url("").trim_end_matches('/'),
        ticket.s3_key
    );
    assert_eq!(
        (answer.status.as_u16(), &answer.body),
        (200, &json!({ "success": true, "url": url }))
    );

    let objects = site.cloud.objects();
    let (content_type, webp) = &objects[&ticket.s3_key];
    assert_eq!(
        (objects.len(), content_type.as_str(), &webp[8..12]),
        (1, "image/webp", &b"WEBP"[..])
    );
    let stored = image::load_from_memory(webp).unwrap().into_rgba8();
    assert_eq!(
        (stored.dimensions(), stored.get_pixel(10, 10)[3], stored.get_pixel(300, 10)[3]),
        ((320, 200), 0, 255)
    );
    let row: (i32, i32, i32, String) = query_as("SELECT size_bytes, width, height, uploaded_by FROM image_assets WHERE id = ?")
        .bind(&ticket.asset_id)
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    assert_eq!(row, (i32::try_from(webp.len()).unwrap(), 320, 200, "test-user-editor".to_owned()));
    let listed: (String, String, i64, bool, bool) =
        query_as("SELECT purpose, upload_status, size_bytes, is_public, upload_token IS NULL FROM cloud_assets WHERE s3_key = ?")
            .bind(&ticket.s3_key)
            .fetch_one(&site.server.database)
            .await
            .unwrap();
    let size = i64::try_from(webp.len()).unwrap();
    assert_eq!(listed, ("blog".to_owned(), "ready".to_owned(), size, true, true));

    // A ticket is good for one image.
    let other = encode(&DynamicImage::new_rgb8(5, 5), ImageFormat::Jpeg);
    assert_eq!(
        failure(&site.send_image(form(&ticket, "image/jpeg", &other)).await),
        (401, "Upload not authorized")
    );
    assert_eq!(site.cloud.objects()[&ticket.s3_key].1, webp);
    site.stop().await;
}

#[tokio::test]
async fn refuses_other_images() {
    let site = Site::start("uploads_image_mistakes").await;
    let ticket = site.prepare_image().await;
    let png = encode(&DynamicImage::new_rgb8(5, 5), ImageFormat::Png);
    let mut huge = png.clone();
    huge[16..24].copy_from_slice(&[0, 0, 0x75, 0x30, 0, 0, 0x75, 0x30]);
    let with = |change: fn(&mut Ticket)| {
        let mut ticket = ticket.clone();
        change(&mut ticket);
        form(&ticket, "image/png", &png)
    };
    let too_large = usize::try_from(MAX_PICTURE_BYTES).unwrap() + 1;
    for (body, status, message) in [
        (with(|ticket| ticket.s3_key.clear()), 400, MISSING),
        (
            with(|ticket| {
                ticket.asset_id = "../../etc/passwd".to_owned();
                ticket.s3_key = "../../etc/passwd.webp".to_owned();
            }),
            401,
            "Upload not authorized",
        ),
        (with(|ticket| ticket.s3_key = "other.webp".to_owned()), 500, "Invalid s3Key"),
        (with(|ticket| ticket.upload_token.push('a')), 401, "Upload not authorized"),
        (form(&ticket, "image/svg+xml", b"<svg/>"), 500, "Invalid mime type: image/svg+xml"),
        (form(&ticket, "image/png", &vec![0; too_large]), 500, "File too large: 10485761"),
        (form(&ticket, "image/png", b"no picture"), 500, "The image could not be converted"),
        (form(&ticket, "image/png", &huge), 500, "The image could not be converted"),
    ] {
        assert_eq!(failure(&site.send_image(body).await), (status, message));
    }
    assert!(site.cloud.objects().is_empty());

    site.cloud.fail(1, 0);
    let answer = site.send_image(form(&ticket, "image/png", &png)).await;
    assert_eq!((answer.status.as_u16(), &answer.body["code"]), (500, &json!("INTERNAL_ERROR")));
    // The same ticket still works.
    assert_eq!(site.send_image(form(&ticket, "image/png", &png)).await.status, 200);

    // Nobody sends an image long after it was announced, and nothing large is read when none is.
    let late = site.prepare_image().await;
    let age = "UPDATE cloud_assets SET created_at = created_at - INTERVAL 11 MINUTE WHERE s3_key = ?";
    query(age).bind(&late.s3_key).execute(&site.server.database).await.unwrap();
    for content in [png, vec![0; 100_000]] {
        let answer = site.send_image(form(&late, "image/png", &content)).await;
        assert_eq!(failure(&answer), (401, "Upload not authorized"));
    }
    site.stop().await;
}

#[tokio::test]
async fn converts_many_images_at_once() {
    let site = Site::start("uploads_images").await;
    let content = encode(&DynamicImage::new_rgb8(400, 300), ImageFormat::Jpeg);
    let sent = (0..10).map(async |_| {
        let ticket = site.prepare_image().await;
        site.send_image(form(&ticket, "image/jpeg", &content)).await.status.as_u16()
    });
    assert_eq!(futures_util::future::join_all(sent).await, [200; 10]);
    assert!(content.len() < usize::try_from(SMALL_BODY).unwrap());
    site.stop().await;
}
