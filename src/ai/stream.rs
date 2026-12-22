use std::io;

use async_stream::try_stream;
use futures_util::{StreamExt, TryStreamExt, pin_mut, stream::BoxStream};
use reqwest::Response;
use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio_util::io::StreamReader;

use super::provider::{Completion, failed, mask_credentials};
use crate::error::Result;

/// A part of an answer that is still being written, or the whole answer at the end.
#[derive(Debug, PartialEq)]
pub enum StreamEvent {
    Delta(String),
    Done(Completion),
}

pub type EventStream = BoxStream<'static, Result<StreamEvent>>;

/// Waits for the end of an answer.
pub async fn collect(mut events: EventStream) -> Result<Completion> {
    while let Some(event) = events.try_next().await? {
        if let StreamEvent::Done(completion) = event {
            return Ok(completion);
        }
    }
    Err(failed("the stream ended without an answer"))
}

fn lines(response: Response) -> Lines<impl AsyncBufReadExt + Unpin + Send> {
    let bytes = response.bytes_stream().map_err(io::Error::other).boxed();
    BufReader::new(StreamReader::new(bytes)).lines()
}

struct ServerEvent {
    name: String,
    data: String,
}

/// Reads server-sent events, which are separated by empty lines.
fn server_events(response: Response) -> impl futures_util::Stream<Item = Result<ServerEvent>> + Send {
    try_stream! {
        let mut lines = lines(response);
        let (mut name, mut data) = (String::new(), Vec::new());
        loop {
            let line = lines.next_line().await.map_err(failed)?;
            match line.as_deref() {
                None | Some("") => {
                    if !data.is_empty() {
                        yield ServerEvent { name: std::mem::take(&mut name), data: data.join("\n") };
                    }
                    name.clear();
                    data.clear();
                }
                Some(line) => {
                    let (field, value) = line.split_once(':').unwrap_or((line, ""));
                    let value = value.strip_prefix(' ').unwrap_or(value);
                    match field {
                        "event" => value.clone_into(&mut name),
                        "data" => data.push(value.to_owned()),
                        _ => {}
                    }
                }
            }
            if line.is_none() {
                break;
            }
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AnthropicEvent {
    #[serde(rename = "type")]
    kind: String,
    message: Option<AnthropicStart>,
    delta: Option<AnthropicDelta>,
    usage: Option<AnthropicUsage>,
    error: Option<Reason>,
}

#[derive(Deserialize)]
struct AnthropicStart {
    model: Option<String>,
    usage: Option<AnthropicUsage>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct Reason {
    message: Option<String>,
}

pub fn from_anthropic(response: Response, model_id: String) -> EventStream {
    let events = try_stream! {
        let mut answer = Completion { content: String::new(), model_id, input_tokens: None, output_tokens: None };
        let events = server_events(response);
        pin_mut!(events);
        while let Some(event) = events.try_next().await? {
            if event.name == "message_stop" {
                break;
            }
            let Ok(payload) = serde_json::from_str::<AnthropicEvent>(&event.data) else {
                continue;
            };
            if event.name == "error" || payload.kind == "error" {
                let reason = payload.error.and_then(|error| error.message).unwrap_or_else(|| "stream error".to_owned());
                Err(failed(mask_credentials(&reason)))?;
            }
            match event.name.as_str() {
                "message_start" => {
                    if let Some(message) = payload.message {
                        answer.model_id = message.model.unwrap_or(answer.model_id);
                        answer.input_tokens = message.usage.and_then(|usage| usage.input_tokens);
                    }
                }
                "content_block_delta" => {
                    let delta = payload.delta.filter(|delta| delta.kind.as_deref() == Some("text_delta"));
                    if let Some(text) = delta.and_then(|delta| delta.text).filter(|text| !text.is_empty()) {
                        answer.content.push_str(&text);
                        yield StreamEvent::Delta(text);
                    }
                }
                "message_delta" => {
                    answer.output_tokens = payload.usage.and_then(|usage| usage.output_tokens).or(answer.output_tokens);
                }
                _ => {}
            }
        }
        yield StreamEvent::Done(answer);
    };
    events.boxed()
}

#[derive(Deserialize)]
struct OllamaChunk {
    model: Option<String>,
    message: Option<OllamaContent>,
    #[serde(default)]
    done: bool,
    prompt_eval_count: Option<u32>,
    eval_count: Option<u32>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct OllamaContent {
    content: Option<String>,
}

pub fn from_ollama(response: Response, model_id: String) -> EventStream {
    let events = try_stream! {
        let mut answer = Completion { content: String::new(), model_id, input_tokens: None, output_tokens: None };
        let mut lines = lines(response);
        while let Some(line) = lines.next_line().await.map_err(failed)? {
            let Ok(chunk) = serde_json::from_str::<OllamaChunk>(&line) else {
                continue;
            };
            if let Some(reason) = chunk.error {
                Err(failed(mask_credentials(&reason)))?;
            }
            if let Some(text) = chunk.message.and_then(|message| message.content).filter(|text| !text.is_empty()) {
                answer.content.push_str(&text);
                yield StreamEvent::Delta(text);
            }
            if chunk.done {
                answer.model_id = chunk.model.unwrap_or(answer.model_id);
                answer.input_tokens = chunk.prompt_eval_count;
                answer.output_tokens = chunk.eval_count;
                break;
            }
        }
        yield StreamEvent::Done(answer);
    };
    events.boxed()
}

#[derive(Deserialize)]
struct CodexEvent {
    #[serde(rename = "type")]
    kind: Option<String>,
    delta: Option<String>,
    response: Option<CodexResponse>,
}

#[derive(Deserialize)]
struct CodexResponse {
    usage: Option<AnthropicUsage>,
    error: Option<Reason>,
}

pub fn from_codex(response: Response, model_id: String) -> EventStream {
    let events = try_stream! {
        let mut answer = Completion { content: String::new(), model_id, input_tokens: None, output_tokens: None };
        let events = server_events(response);
        pin_mut!(events);
        while let Some(event) = events.try_next().await? {
            let Ok(payload) = serde_json::from_str::<CodexEvent>(&event.data) else {
                continue;
            };
            let kind = payload.kind.unwrap_or_default();
            match kind.as_str() {
                "response.output_text.delta" => {
                    if let Some(text) = payload.delta {
                        answer.content.push_str(&text);
                        yield StreamEvent::Delta(text);
                    }
                }
                "response.completed" => {
                    if let Some(usage) = payload.response.and_then(|response| response.usage) {
                        answer.input_tokens = usage.input_tokens;
                        answer.output_tokens = usage.output_tokens;
                    }
                }
                "response.failed" | "response.incomplete" => {
                    let reason = payload.response.and_then(|response| response.error?.message).unwrap_or(kind);
                    Err(failed(mask_credentials(&reason)))?;
                }
                _ => {}
            }
        }
        yield StreamEvent::Done(answer);
    };
    events.boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(body: &'static str) -> Response {
        axum::http::Response::new(body).into()
    }

    async fn events(stream: EventStream) -> Vec<Result<StreamEvent, String>> {
        stream.map_err(|error| error.to_string()).collect().await
    }

    fn done(content: &str, model_id: &str, tokens: Option<(u32, u32)>) -> StreamEvent {
        StreamEvent::Done(Completion {
            content: content.to_owned(),
            model_id: model_id.to_owned(),
            input_tokens: tokens.map(|(input, _)| input),
            output_tokens: tokens.map(|(_, output)| output),
        })
    }

    #[tokio::test]
    async fn reads_anthropic_answers() {
        let body = "event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"m2\",\"usage\":{\"input_tokens\":3}}}\r\n\r\n: ping\n\nevent: content_block_delta\ndata: {\"delta\":{\"type\":\"text_delta\",\"text\":\"가\"}}\n\nevent: content_block_delta\ndata: {\"delta\":{\"type\":\"thinking_delta\"}}\n\nevent: content_block_delta\ndata: {\"delta\":{\"type\":\"text_delta\",\"text\":\"나\"}}\n\nevent: message_delta\ndata: {\"usage\":{\"output_tokens\":5}}\n\nevent: message_stop\ndata: {}\n\n";
        assert_eq!(
            events(from_anthropic(response(body), "m1".to_owned())).await,
            [
                Ok(StreamEvent::Delta("가".to_owned())),
                Ok(StreamEvent::Delta("나".to_owned())),
                Ok(done("가나", "m2", Some((3, 5)))),
            ]
        );
    }

    #[tokio::test]
    async fn stops_at_errors() {
        let body = "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"overloaded\"}}\n\n";
        let events = events(from_anthropic(response(body), "m".to_owned())).await;
        assert_eq!(events.len(), 1);
        assert!(events[0].is_err());
    }

    #[tokio::test]
    async fn reads_ollama_answers() {
        let body =
            "{\"message\":{\"content\":\"가\"}}\nnot json\n{\"model\":\"m2\",\"done\":true,\"prompt_eval_count\":1,\"eval_count\":2}";
        assert_eq!(
            events(from_ollama(response(body), "m1".to_owned())).await,
            [Ok(StreamEvent::Delta("가".to_owned())), Ok(done("가", "m2", Some((1, 2))))]
        );
    }

    #[tokio::test]
    async fn reads_codex_answers() {
        let body = "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"가\"}\n\ndata: [DONE]\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":1,\"output_tokens\":2}}}\n\n";
        assert_eq!(collect(from_codex(response(body), "m".to_owned())).await.unwrap().content, "가");
        let failure = "data: {\"type\":\"response.failed\",\"response\":{\"error\":{\"message\":\"no\"}}}\n\n";
        assert!(collect(from_codex(response(failure), "m".to_owned())).await.is_err());
    }
}
