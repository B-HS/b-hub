use axum::{
    extract::State,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive},
    },
};
use futures_util::{Stream, StreamExt};
use serde::Serialize;

use crate::{
    ai::{Ai, Answer, ChatEvent, NewCompletion, NewMessage},
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::{Success, live},
};

#[derive(Serialize)]
struct Delta {
    text: String,
}

#[derive(Serialize)]
struct Failure {
    code: &'static str,
    message: String,
}

/// Models can think for minutes before they write. A proxy would take such a silence for a broken connection.
fn relay(events: impl Stream<Item = Result<ChatEvent>> + Send + 'static) -> Response {
    let events = events.map(|event| {
        let event = match event {
            Ok(ChatEvent::Delta(text)) => Event::default().event("delta").json_data(Delta { text }),
            Ok(ChatEvent::Done(answer)) => Event::default().event("done").json_data(answer),
            Err(error) => {
                tracing::warn!(%error, "an answer ended early");
                Event::default().event("error").json_data(Failure {
                    code: error.code(),
                    message: error.to_string(),
                })
            }
        };
        event.expect("the events can be written as JSON")
    });
    live(events, KeepAlive::default()).into_response()
}

pub async fn send(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(session_id): Id<String>,
    ValidJson(message): ValidJson<NewMessage>,
) -> Result<Success<Answer>> {
    ai.send_message(&user.id, &session_id, message).await.map(Success)
}

pub async fn stream(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(session_id): Id<String>,
    ValidJson(message): ValidJson<NewMessage>,
) -> Result<Response> {
    Ok(relay(ai.stream_message(&user.id, &session_id, message).await?))
}

pub async fn complete(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidJson(completion): ValidJson<NewCompletion>,
) -> Result<Success<Answer>> {
    ai.complete(&user.id, completion).await.map(Success)
}

pub async fn stream_completion(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidJson(completion): ValidJson<NewCompletion>,
) -> Result<Response> {
    Ok(relay(ai.stream_completion(&user.id, completion).await?))
}

#[cfg(test)]
mod tests {
    use std::{
        convert::Infallible,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use axum::{
        Json, Router,
        body::{Body, Bytes},
        extract::Request,
        http::{
            HeaderMap, HeaderValue, Method, StatusCode,
            header::{CONTENT_LENGTH, CONTENT_TYPE, ORIGIN},
        },
    };
    use base64::{Engine, prelude::BASE64_STANDARD};
    use futures_util::{TryStreamExt, future::join_all, stream};
    use serde_json::{Value, json};
    use tokio::{
        net::TcpListener,
        sync::Notify,
        time::{sleep, timeout},
    };

    use super::*;
    use crate::{
        storage::StorageConfig,
        testing::{Actor, Answer, TestServer},
    };

    const ORIGIN_OF_SITE: &str = "https://site.example.test";
    const BEGINNING: usize = 100_000;
    const END: &[u8] = b"end";

    /// Stands for the storage, which only sends the end of an image when the provider has some of it, and for the provider.
    #[derive(Clone, Default)]
    struct Services {
        has_begun: Arc<Notify>,
        asked: Arc<Mutex<Option<Asked>>>,
    }

    /// What the provider got.
    struct Asked {
        announced_length: usize,
        body: Vec<u8>,
    }

    fn send_image(services: Services, key: &str) -> Response {
        if key == "missing.png" {
            return StatusCode::NOT_FOUND.into_response();
        }
        let beginning = Bytes::from(key.repeat(BEGINNING / key.len()));
        let length = beginning.len() + END.len();
        let end = async move {
            services.has_begun.notified().await;
            Ok::<_, Infallible>(Bytes::from_static(END))
        };
        let content = stream::iter([Ok(beginning)]).chain(stream::once(end));
        ([(CONTENT_LENGTH, length)], Body::from_stream(content)).into_response()
    }

    async fn serve(State(services): State<Services>, request: Request) -> Response {
        if request.method() == Method::GET {
            let key = request.uri().path().rsplit('/').next().unwrap().to_owned();
            return send_image(services, &key);
        }
        let announced_length = request.headers()[CONTENT_LENGTH].to_str().unwrap().parse().unwrap();
        let mut pieces = request.into_body().into_data_stream();
        let mut body = Vec::new();
        while let Some(piece) = pieces.try_next().await.unwrap() {
            body.extend_from_slice(&piece);
            services.has_begun.notify_one();
        }
        *services.asked.lock().unwrap() = Some(Asked { announced_length, body });
        Json(json!({ "content": [{ "type": "text", "text": "answer" }], "model": "claude-a" })).into_response()
    }

    async fn start(name: &str) -> (TestServer, Services) {
        let services = Services::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().fallback(serve).with_state(services.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        let server = TestServer::start_configured(name, |config| {
            config.trusted_origins = vec![ORIGIN_OF_SITE.parse().unwrap()];
            // The one that the credentials of the seed are encrypted with.
            config.ai_encryption_key = Some("compare-only-ai-encryption-key-00000".to_owned());
            config.storage = Some(StorageConfig {
                endpoint: address.parse().unwrap(),
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
            config.stand_in = Some(address.parse().unwrap());
        })
        .await;
        let add = "INSERT INTO ai_attachments (id, user_id, r2_key) VALUES
                       (10, 'compare-user-normal', 'first.png'), (11, 'compare-user-normal', 'second.png');
                   INSERT INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, purpose) VALUES
                       ('compare-user-normal', 'first.png', 'a.png', 'image/png', 1, 'ai_10', 'ai'),
                       ('compare-user-normal', 'second.png', 'b.webp', 'image/webp', 1, 'ai_11', 'ai')";
        sqlx::raw_sql(add).execute(&server.database).await.unwrap();
        (server, services)
    }

    async fn ask(server: &TestServer, attachment_ids: &[i32]) -> Answer {
        let headers = HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ORIGIN, HeaderValue::from_static(ORIGIN_OF_SITE)),
        ]);
        let body = json!({ "content": "question", "attachmentIds": attachment_ids }).to_string();
        let path = "/api/ai/sessions/compare-ai-anthropic/messages";
        let answer = server.request_with(Method::POST, Actor::User, path, headers, body.into_bytes());
        timeout(Duration::from_secs(20), answer)
            .await
            .expect("images are sent on before all of them is there")
    }

    #[tokio::test]
    async fn never_keeps_all_images_of_a_message() {
        let (server, services) = start("ai_images").await;
        let answer = ask(&server, &[11, 10]).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.body["data"]["content"]),
            (200, &json!("answer")),
            "{}",
            answer.body
        );
        let Asked { announced_length, body } = services.asked.lock().unwrap().take().unwrap();
        assert_eq!(announced_length, body.len());
        let asked: Value = serde_json::from_slice(&body).unwrap();
        let shown = |media_type: &str, key: &str| {
            let content = [key.repeat(BEGINNING / key.len()).as_bytes(), END].concat();
            let source = json!({ "type": "base64", "media_type": media_type, "data": BASE64_STANDARD.encode(content) });
            json!({ "type": "image", "source": source })
        };
        let messages = asked["messages"].as_array().unwrap();
        let expected = json!([
            shown("image/png", "first.png"),
            shown("image/webp", "second.png"),
            { "type": "text", "text": "question" }
        ]);
        assert_eq!(messages.last().unwrap()["content"], expected);
        server.stop().await;
    }

    /// Every one of them adds rows to the same conversation and changes when it was used last.
    #[tokio::test]
    async fn keeps_all_answers_that_come_at_once() {
        const MESSAGES: usize = 8;
        let (server, _) = start("ai_answers_at_once").await;
        let answers = join_all((0..MESSAGES).map(|_| ask(&server, &[]))).await;
        let statuses: Vec<_> = answers.iter().map(|answer| answer.status.as_u16()).collect();
        assert_eq!(statuses, [200; MESSAGES]);
        // They are counted after the answers were sent.
        let count =
            "SELECT CAST(COALESCE(SUM(calls), 0) AS SIGNED) FROM ai_usage WHERE user_id = 'compare-user-normal' AND consumer = 'hub'";
        let counted = async {
            while sqlx::query_scalar::<_, i64>(count).fetch_one(&server.database).await.unwrap() < 8 {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(10), counted).await.expect("every answer is counted");
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_nobody_when_an_image_is_gone() {
        let (server, services) = start("ai_missing_image").await;
        let answer = ask(&server, &[1]).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.body["error"]["code"]),
            (404, &json!("AI_ATTACHMENT_NOT_FOUND"))
        );
        assert!(services.asked.lock().unwrap().is_none());
        server.stop().await;
    }
}
