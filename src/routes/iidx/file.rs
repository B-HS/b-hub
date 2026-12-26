use axum::{
    body::Body,
    extract::{FromRequest, Multipart, Request, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};

use super::segment::Segment;
use crate::{
    iidx::{Iidx, IidxError, MAX_UPLOAD_BYTES, Purpose, Result, Upload, UploadedFile, extract::IidxWriter, read_key},
    response::Success,
};

/// A key never stands for another file later.
const FOREVER: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");
const FORM: &str = "multipart/form-data";

/// Sends a file while it still arrives from the storage.
pub async fn show(State(iidx): State<Iidx>, Segment(key): Segment) -> Result<Response> {
    let (_, format) = read_key(&key).ok_or(IidxError::FileNotFound)?;
    let stored = iidx.open_file(&key).await?;
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(format.mime_type()));
    headers.insert(CACHE_CONTROL, FOREVER);
    if let Some(length) = stored.content_length() {
        headers.insert(CONTENT_LENGTH, length.into());
    }
    Ok((headers, Body::from_stream(stored.bytes_stream())).into_response())
}

pub async fn create(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, request: Request) -> Result<Success<UploadedFile>> {
    iidx.require_file_storage()?;
    let headers = request.headers();
    if content_length(headers).is_some_and(|length| length > MAX_UPLOAD_BYTES as u64) {
        return Err(IidxError::FileTooLarge);
    }
    if !is_form(headers) {
        return Err(IidxError::UploadIsNoForm);
    }
    let turn = iidx.upload_turn().await?;
    let upload = read_form(request).await?;
    iidx.save_file(viewer.account.id, upload, turn).await.map(Success)
}

fn content_length(headers: &HeaderMap) -> Option<u64> {
    headers.get(CONTENT_LENGTH)?.to_str().ok()?.parse().ok()
}

fn is_form(headers: &HeaderMap) -> bool {
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    content_type.get(..FORM.len()).is_some_and(|start| start.eq_ignore_ascii_case(FORM))
}

fn refuse(status: StatusCode) -> IidxError {
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        IidxError::FileTooLarge
    } else {
        IidxError::InvalidUpload
    }
}

/// Reads the first field of each name, as browsers do.
async fn read_form(request: Request) -> Result<Upload> {
    let mut form = Multipart::from_request(request, &()).await.map_err(|_| IidxError::InvalidUpload)?;
    let (mut purpose, mut content) = (None, None);
    while let Some(field) = form.next_field().await.map_err(|error| refuse(error.status()))? {
        let is_file = field.file_name().is_some();
        match field.name() {
            Some("purpose") if purpose.is_none() => {
                let text = field.text().await.map_err(|error| refuse(error.status()))?;
                purpose = Some(text.parse::<Purpose>().ok().filter(|_| !is_file));
            }
            Some("file") if content.is_none() => {
                let bytes = field.bytes().await.map_err(|error| refuse(error.status()))?;
                content = Some(is_file.then_some(bytes));
            }
            _ => {}
        }
    }
    match (purpose.flatten(), content.flatten()) {
        (Some(purpose), Some(content)) => Ok(Upload { purpose, content }),
        _ => Err(IidxError::InvalidUpload),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Bytes;

    use crate::iidx::testing::{Answer, FakeStorage, IidxServer, OWNER, Request};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
    const GIF: &[u8] = b"GIF89arest";
    const MEGABYTE: usize = 1024 * 1024;

    fn form(content: &[u8], purpose: &str) -> Request {
        Request::post("/uploads").form(&[("file", Some("a.svg"), content), ("purpose", None, purpose.as_bytes())])
    }

    async fn upload(server: &IidxServer, request: Request) -> Answer {
        server.send(&request.on_page().session("hub-owner")).await
    }

    async fn files(server: &IidxServer) -> i64 {
        let files = sqlx::query_scalar!("SELECT COUNT(*) FROM iidx_file");
        files.fetch_one(server.database()).await.unwrap()
    }

    fn padded(content: &[u8], length: usize) -> Vec<u8> {
        let mut content = content.to_vec();
        content.resize(length, 0);
        content
    }

    #[tokio::test]
    async fn stores_a_picture_that_everybody_can_open() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_files", Some(storage.start().await)).await;
        let answer = upload(&server, form(PNG, "board")).await;
        assert_eq!(answer.status, 200);
        let key = answer.body["data"]["id"].as_str().unwrap().to_owned();
        assert_eq!(answer.body["data"]["url"], format!("/api/files/{key}"));
        assert!(key.starts_with("board/") && key.strip_suffix(".png").is_some(), "{key}");
        // The type is that of the content, and not what the browser said.
        assert_eq!(storage.stored(), [(key.clone(), "image/png".to_owned(), Bytes::from_static(PNG))]);
        let row = sqlx::query!("SELECT `key`, owner_id, purpose, content_type, size FROM iidx_file");
        let row = row.fetch_one(server.database()).await.unwrap();
        assert_eq!(
            (row.key, row.owner_id.as_str(), row.purpose.as_str()),
            (key.clone(), OWNER, "board")
        );
        assert_eq!((row.content_type.as_str(), row.size), ("image/png", 12));

        for path in [format!("/files/{key}"), format!("/files/{}", key.replace('/', "%2F"))] {
            let (status, headers, content) = server.fetch(&Request::get(&path)).await;
            assert_eq!((status, &*content), (200, PNG));
            for (name, value) in [
                ("content-type", "image/png"),
                ("cache-control", "public, max-age=31536000, immutable"),
                ("x-content-type-options", "nosniff"),
                ("content-length", "12"),
            ] {
                assert_eq!(headers[name], value);
            }
            assert!(!headers.contains_key("set-cookie"));
        }
        for path in [
            "/files/board/00000000-0000-4000-8000-000000000000.png".to_owned(),
            format!("/files/{}", key.replace("png", "avif")),
            "/files/board".to_owned(),
        ] {
            let answer = server.send(&Request::get(&path)).await;
            assert_eq!((answer.status, answer.code()), (404, "FILE_NOT_FOUND"), "{path}");
            assert_eq!(answer.headers["cache-control"], "private, no-store");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_is_no_picture() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_files_refused", Some(storage.start().await)).await;
        let purpose: (&str, Option<&str>, &[u8]) = ("purpose", None, b"board");
        let picture: (&str, Option<&str>, &[u8]) = ("file", Some("a.png"), PNG);
        let fields = |fields: &[_]| Request::post("/uploads").form(fields);
        let large = "파일 크기가 너무 큽니다.";
        let unsupported = "지원하지 않는 이미지 형식입니다.";
        let invalid = "파일과 용도를 올바르게 보내 주세요.";
        for (name, request, expected) in [
            (
                "avif",
                form(b"\0\0\0\x20ftypavif", "board"),
                (415, "UNSUPPORTED_MEDIA_TYPE", unsupported),
            ),
            ("svg", form(b"<svg/>", "board"), (415, "UNSUPPORTED_MEDIA_TYPE", unsupported)),
            ("nothing", form(b"", "board"), (415, "UNSUPPORTED_MEDIA_TYPE", unsupported)),
            ("moving avatar", form(GIF, "avatar"), (415, "UNSUPPORTED_MEDIA_TYPE", unsupported)),
            (
                "large avatar",
                form(&padded(PNG, 2 * MEGABYTE + 1), "avatar"),
                (413, "PAYLOAD_TOO_LARGE", large),
            ),
            (
                "large picture",
                form(&padded(PNG, 4 * MEGABYTE + 1), "board"),
                (413, "PAYLOAD_TOO_LARGE", large),
            ),
            (
                "large form",
                form(&padded(PNG, 4 * MEGABYTE + 64 * 1024), "board"),
                (413, "PAYLOAD_TOO_LARGE", large),
            ),
            ("other purpose", form(PNG, "other"), (400, "VALIDATION_ERROR", invalid)),
            ("no purpose", fields(&[picture]), (400, "VALIDATION_ERROR", invalid)),
            ("no file", fields(&[purpose]), (400, "VALIDATION_ERROR", invalid)),
            (
                "a text",
                fields(&[("file", None, PNG), purpose]),
                (400, "VALIDATION_ERROR", invalid),
            ),
            (
                "a purpose in a file",
                fields(&[picture, ("purpose", Some("a"), b"board")]),
                (400, "VALIDATION_ERROR", invalid),
            ),
            (
                "the first purpose counts",
                fields(&[picture, ("purpose", None, b"other"), purpose]),
                (400, "VALIDATION_ERROR", invalid),
            ),
            (
                "damaged form",
                form(PNG, "board").text("no form"),
                (400, "VALIDATION_ERROR", invalid),
            ),
            (
                "no boundary",
                form(PNG, "board").header("content-type", "multipart/form-data"),
                (400, "VALIDATION_ERROR", invalid),
            ),
            (
                "no form",
                form(PNG, "board").header("content-type", "application/json"),
                (415, "UNSUPPORTED_MEDIA_TYPE", "multipart/form-data 형식으로 요청해 주세요."),
            ),
        ] {
            let answer = upload(&server, request).await;
            let message = answer.body["error"]["message"].as_str().unwrap_or_default();
            assert_eq!((answer.status, answer.code(), message), expected, "{name}");
        }
        assert_eq!((storage.stored(), files(&server).await), (Vec::new(), 0));
        for (content, purpose) in [(PNG, "avatar"), (GIF, "board")] {
            let largest = if purpose == "avatar" { 2 * MEGABYTE } else { 4 * MEGABYTE };
            assert_eq!(upload(&server, form(&padded(content, largest), purpose)).await.status, 200);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn limits_how_many_files_somebody_stores() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_files_limit", Some(storage.start().await)).await;
        let insert = "INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at)
            WITH RECURSIVE number (value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM number WHERE value < 30)
            SELECT UUID(), '0a000000-0000-4000-8000-000000000001', 'board', 'image/png', 1, NOW(3) - INTERVAL 3601 SECOND FROM number";
        server.run(insert).await;
        assert_eq!(upload(&server, form(PNG, "board")).await.status, 200);
        server.run("UPDATE iidx_file SET created_at = NOW(3) LIMIT 30").await;
        let answer = upload(&server, form(PNG, "board")).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
        assert_eq!(
            answer.body["error"]["message"],
            "업로드가 너무 잦습니다. 잠시 후 다시 시도해 주세요."
        );
        // What cannot be stored is refused before that.
        assert_eq!(upload(&server, form(b"", "board")).await.status, 415);
        let other = form(PNG, "board").on_page().session("hub-admin");
        assert_eq!(server.send(&other).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_records_and_files_together() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_files_failure", Some(storage.start().await)).await;
        let key = upload(&server, form(PNG, "board")).await.body["data"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        storage.set_down(true);
        for answer in [
            upload(&server, form(PNG, "board")).await,
            server.send(&Request::get(&format!("/files/{key}"))).await,
        ] {
            assert_eq!((answer.status, answer.code()), (503, "FILE_STORAGE_UNAVAILABLE"));
            assert!(!answer.body.to_string().contains("X-Amz"));
        }
        assert_eq!(files(&server).await, 1);
        storage.set_down(false);
        server
            .run("ALTER TABLE iidx_file ADD CONSTRAINT nothing_more CHECK (size = 12 AND created_at < '2026-01-01') NOT ENFORCED")
            .await;
        server.run("UPDATE iidx_file SET created_at = '2025-01-01'").await;
        server.run("ALTER TABLE iidx_file ALTER CHECK nothing_more ENFORCED").await;
        let answer = upload(&server, form(PNG, "board")).await;
        assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
        assert_eq!(storage.stored().len(), 1);
        assert_eq!(storage.deleted().len(), 1);
        server.stop().await;

        let server = IidxServer::start("iidx_files_unavailable").await;
        // Without a storage nobody looks at what was sent, but a key that no file can have still leads to none.
        for request in [form(b"", "other"), Request::get(&format!("/files/{key}"))] {
            assert_eq!(upload(&server, request).await.code(), "FILE_STORAGE_UNAVAILABLE");
        }
        assert_eq!(server.send(&Request::get("/files/other")).await.code(), "FILE_NOT_FOUND");
        server.stop().await;
    }
}
