use axum::{
    extract::{Path, State},
    http::{
        HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use super::Reported;
use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    filename,
    mail::{
        FlagChange, Folder, Forwarding, Mail, Message, MessageFilter, MessageSelection, MessageSummary, Move, NewMail, ReadScope, Reply,
        Sender, Sent,
    },
    response::{DELETED, Deleted, Page, Success, UPDATED, Updated},
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct FolderQuery {
    #[garde(range(min = 1))]
    account_id: i32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ThreadQuery {
    #[garde(range(min = 1))]
    account_id: i32,
    #[garde(length(min = 1))]
    thread_id: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct SenderQuery {
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    #[garde(inner(range(min = 1, max = 10_000)))]
    limit: Option<u32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct OpenQuery {
    #[garde(skip)]
    mark_read: Option<bool>,
}

#[derive(Serialize)]
pub struct Marked {
    updated: usize,
}

pub async fn folders(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<FolderQuery>,
) -> Result<Success<Vec<Folder>>> {
    mail.folders(query.account_id, &user.id).await.map(Success)
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<MessageFilter>,
) -> Result<Page<MessageSummary>> {
    find(&mail, &user.id, &filter.for_list()).await
}

pub async fn search(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<MessageFilter>,
) -> Result<Page<MessageSummary>> {
    find(&mail, &user.id, &filter.for_search()).await
}

async fn find(mail: &Mail, user_id: &str, filter: &MessageFilter) -> Result<Page<MessageSummary>> {
    let (items, total) = mail.messages(user_id, filter).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn thread(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<ThreadQuery>,
) -> Result<Success<Vec<MessageSummary>>> {
    mail.thread(&user.id, query.account_id, &query.thread_id).await.map(Success)
}

pub async fn senders(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<SenderQuery>,
) -> Result<Success<Vec<Sender>>> {
    Ok(Success(mail.senders(&user.id, query.account_id, query.limit).await?))
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidQuery(query): ValidQuery<OpenQuery>,
) -> Result<Success<Message>> {
    mail.open_message(&user.id, id, query.mark_read.unwrap_or(true)).await.map(Success)
}

async fn flag(user_id: &str, mail: &Mail, selection: MessageSelection, change: FlagChange) -> Result<Success<Reported<Updated>>> {
    let outcome = mail.flag_messages(user_id, selection, change).await?;
    Ok(Success(Reported { answer: UPDATED, outcome }))
}

pub async fn mark_read(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::READ).await
}

pub async fn mark_unread(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::UNREAD).await
}

pub async fn star(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::STARRED).await
}

pub async fn unstar(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::UNSTARRED).await
}

pub async fn mark_all_read(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(scope): ValidJson<ReadScope>,
) -> Result<Success<Marked>> {
    let updated = mail.mark_all_read(&user.id, &scope).await?;
    Ok(Success(Marked { updated }))
}

pub async fn move_to_folder(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(request): ValidJson<Move>,
) -> Result<Success<Reported<Updated>>> {
    let outcome = mail.move_messages(user.id, request).await?;
    Ok(Success(Reported { answer: UPDATED, outcome }))
}

pub async fn remove(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Deleted>>> {
    let outcome = mail.delete_messages(user.id, selection).await?;
    Ok(Success(Reported { answer: DELETED, outcome }))
}

pub async fn send(CurrentUser(user): CurrentUser, State(mail): State<Mail>, ValidJson(new): ValidJson<NewMail>) -> Result<Success<Sent>> {
    mail.send(&user.id, new).await.map(Success)
}

pub async fn reply(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(reply): ValidJson<Reply>,
) -> Result<Success<Sent>> {
    mail.reply(&user.id, id, reply).await.map(Success)
}

pub async fn forward(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(forwarding): ValidJson<Forwarding>,
) -> Result<Success<Sent>> {
    mail.forward(&user.id, id, forwarding).await.map(Success)
}

pub async fn download(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    path: Result<Path<(i32, i32)>, axum::extract::rejection::PathRejection>,
) -> Result<Response> {
    let Path((message_id, attachment_id)) = path.map_err(|rejection| AppError::invalid(rejection.body_text()))?;
    let file = mail.download(&user.id, message_id, attachment_id).await?;
    let content_type = HeaderValue::from_str(&file.mime_type).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    let headers = [
        (CONTENT_TYPE, content_type),
        (CONTENT_DISPOSITION, filename::international_attachment(&file.filename)),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    Ok((headers, file.content).into_response())
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use axum::{
        Json, Router,
        extract::Request,
        http::{
            HeaderMap, Method,
            header::{ORIGIN, RETRY_AFTER},
        },
    };
    use base64::{Engine, prelude::BASE64_URL_SAFE};
    use futures_util::FutureExt;
    use serde_json::json;
    use tokio::{net::TcpListener, sync::Semaphore, time::timeout};

    use super::*;
    use crate::{
        storage::StorageConfig,
        testing::{Actor, Answer, TestServer},
    };

    const ORIGIN_OF_SITE: &str = "https://site.example.test";
    const LARGE: usize = 20 * 1024 * 1024;
    const PATIENCE: Duration = Duration::from_secs(20);

    /// Stands for Gmail, which takes as long for large files as the test wants, and for the storage.
    #[derive(Clone)]
    struct Services {
        large_files: Arc<Semaphore>,
        asked: Arc<AtomicUsize>,
    }

    async fn serve(State(services): State<Services>, request: Request) -> Response {
        let path = request.uri().path().to_owned();
        if path.ends_with("/upload") {
            return vec![b'a'; LARGE].into_response();
        }
        if path.contains("/attachments/large-") {
            services.asked.fetch_add(1, Ordering::Relaxed);
            services.large_files.acquire().await.unwrap().forget();
        }
        Json(json!({ "size": 5, "data": BASE64_URL_SAFE.encode("hello") })).into_response()
    }

    async fn start(name: &str) -> (TestServer, Services) {
        let services = Services {
            large_files: Arc::new(Semaphore::new(0)),
            asked: Arc::default(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().fallback(serve).with_state(services.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        let server = TestServer::start_configured(name, |config| {
            config.trusted_origins = vec![ORIGIN_OF_SITE.parse().unwrap()];
            config.storage = Some(StorageConfig {
                endpoint: address.parse().unwrap(),
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
            config.stand_in = Some(address.parse().unwrap());
        })
        .await;
        let add = format!(
            "INSERT INTO mail_attachments (id, message_id, remote_attachment_id, filename, size_bytes) VALUES
                 (100, 1, 'large-1', 'a.pdf', {LARGE}), (101, 1, 'large-2', 'b.pdf', {LARGE}), (102, 1, 'small', 'c.txt', 5);
             INSERT INTO mail_uploads (id, user_id, r2_key) VALUES (10, 'compare-user-normal', 'upload');
             INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, purpose) VALUES
                 ('compare-user-normal', 'upload', 'd.pdf', 'application/pdf', {LARGE}, 'mail_10', 'mail')"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(add)).execute(&server.database).await.unwrap();
        (server, services)
    }

    async fn download(server: &TestServer, attachment_id: i32) -> Answer {
        server
            .get(Actor::User, &format!("/api/mail/messages/1/attachments/{attachment_id}"))
            .await
    }

    #[tokio::test]
    async fn fetches_large_files_one_after_the_other() {
        let (server, services) = start("mail_large_files").await;
        let mut first = Box::pin(download(&server, 100));
        let is_asked = async {
            while services.asked.load(Ordering::Relaxed) == 0 {
                assert!((&mut first).now_or_never().is_none());
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(PATIENCE, is_asked).await.unwrap();

        let refused = timeout(PATIENCE, download(&server, 101)).await.expect("nobody waits for ever");
        assert_eq!(
            (refused.status.as_u16(), &refused.headers[RETRY_AFTER]),
            (503, &HeaderValue::from_static("3"))
        );
        assert_eq!(services.asked.load(Ordering::Relaxed), 1);
        assert_eq!(download(&server, 102).await.bytes, b"hello");

        services.large_files.add_permits(2);
        assert_eq!(first.await.bytes, b"hello");
        assert_eq!(download(&server, 101).await.bytes, b"hello");
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_to_forward_more_than_there_ever_is_room_for() {
        let (server, services) = start("mail_large_forwarding").await;
        let headers = HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ORIGIN, HeaderValue::from_static(ORIGIN_OF_SITE)),
        ]);
        let body = json!({ "to": [{ "address": "to@example.test" }], "attachmentIds": [10] }).to_string();
        let answer = server.request_with(
            Method::POST,
            Actor::User,
            "/api/mail/messages/1/forward",
            headers,
            body.into_bytes(),
        );
        let answer = timeout(PATIENCE, answer).await.expect("nobody has to wait for this");
        assert_eq!(
            (answer.status.as_u16(), &answer.body["error"]["code"]),
            (413, &json!("MAIL_UPLOAD_TOO_LARGE")),
            "{}",
            answer.body
        );
        assert_eq!(services.asked.load(Ordering::Relaxed), 0);
        server.stop().await;
    }
}
