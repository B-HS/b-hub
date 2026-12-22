use std::convert::Infallible;

use axum::{
    extract::State,
    http::HeaderName,
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
};
use futures_util::{Stream, StreamExt};
use serde::Serialize;

use crate::{
    ai::{Ai, Answer, ChatEvent, NewCompletion, NewMessage},
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    response::Success,
};

/// Keeps the reverse proxy from holding back parts of an answer.
const UNBUFFERED: (HeaderName, &str) = (HeaderName::from_static("x-accel-buffering"), "no");

#[derive(Serialize)]
struct Delta {
    text: String,
}

#[derive(Serialize)]
struct Failure {
    code: &'static str,
    message: String,
}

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
        Ok::<_, Infallible>(event.expect("the events can be written as JSON"))
    });
    ([UNBUFFERED], Sse::new(events)).into_response()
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
