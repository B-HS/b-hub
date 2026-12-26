use std::sync::LazyLock;

use axum::http::{HeaderName, HeaderValue};
use regex::Regex;
use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::json;

use super::{
    ANSWER_TIMEOUT, Answer, CHECK_TIMEOUT, Failure, FailureKind, Model, Question, Tokens,
    http::{Reply, call, read_json, with_json},
};
use crate::{javascript::number::deserialize_optional_integer, outbound::Outbound};

const URL: &str = "https://api.anthropic.com/v1";
const VERSION: &str = "2023-06-01";
const REQUEST_ID: HeaderName = HeaderName::from_static("request-id");
/// The most that the service lists at once.
const MAX_MODELS: u32 = 1000;
const SPEND_LIMIT_REACHED: &str = "enforced_spend_limit_reached";
const BAD_REQUEST: u16 = 400;

static OUT_OF_QUOTA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i-u:credit balance|spend limit|usage limit)").expect("the expression is valid"));

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    r#type: Option<String>,
    message: Option<String>,
    details: Option<ErrorCode>,
}

#[derive(Deserialize)]
struct ErrorCode {
    error_code: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    stop_reason: Option<String>,
    content: Vec<Block>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Block {
    r#type: String,
    text: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    #[serde(deserialize_with = "deserialize_optional_integer")]
    input_tokens: Option<u64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    output_tokens: Option<u64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    cache_read_input_tokens: Option<u64>,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    cache_creation_input_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    id: String,
    display_name: Option<String>,
    capabilities: Option<Capabilities>,
}

#[derive(Deserialize)]
struct Capabilities {
    structured_outputs: Option<Capability>,
}

#[derive(Deserialize)]
struct Capability {
    supported: bool,
}

fn request(outbound: &Outbound, method: Method, path: &str, key: &str) -> RequestBuilder {
    let request = outbound
        .request_guarded(method, format!("{URL}{path}"))
        .header("anthropic-version", VERSION);
    match HeaderValue::from_str(key) {
        Ok(mut key) => {
            key.set_sensitive(true);
            request.header("x-api-key", key)
        }
        // Sending this fails.
        Err(_) => request.header("x-api-key", key),
    }
}

fn describe(reply: &Reply) -> Failure {
    let error = reply.read::<ErrorBody>().map(|body| body.error);
    let is_out_of_quota = error.as_ref().is_some_and(|error| {
        let code = error.details.as_ref().and_then(|details| details.error_code.as_deref());
        let message = error.message.as_deref().unwrap_or_default();
        code == Some(SPEND_LIMIT_REACHED) || reply.status() == BAD_REQUEST && OUT_OF_QUOTA.is_match(message)
    });
    reply.refusal(error.and_then(|error| error.r#type).as_deref(), is_out_of_quota)
}

async fn list(outbound: &Outbound, key: &str, limit: u32) -> Result<Reply, Failure> {
    let request = request(outbound, Method::GET, &format!("/models?limit={limit}"), key);
    call(request, CHECK_TIMEOUT, Some(REQUEST_ID), describe).await
}

pub async fn check_key(outbound: &Outbound, key: &str) -> Result<(), Failure> {
    list(outbound, key, 1).await.map(drop)
}

/// Leaves out the models that cannot keep to a form.
pub async fn models(outbound: &Outbound, key: &str) -> Result<Vec<Model>, Failure> {
    let reply = list(outbound, key, MAX_MODELS).await?;
    let list: ModelList = reply.read().ok_or_else(|| reply.failure(FailureKind::InvalidOutput))?;
    let models = list.data.into_iter().map(|model| Model {
        label: model.display_name.unwrap_or_else(|| model.id.clone()),
        id: model.id,
        structured: model
            .capabilities
            .and_then(|capabilities| Some(capabilities.structured_outputs?.supported)),
    });
    Ok(models.filter(|model| model.structured != Some(false)).collect())
}

pub async fn ask(outbound: &Outbound, key: &str, question: &Question<'_>) -> Answer {
    let body = json!({
        "model": question.model,
        "max_tokens": question.max_output_tokens,
        "system": question.system,
        "messages": [{ "role": "user", "content": question.input }],
        "output_config": { "format": { "type": "json_schema", "schema": question.shape.schema() } },
    });
    let request = with_json(request(outbound, Method::POST, "/messages", key), &body);
    let reply = match call(request, ANSWER_TIMEOUT, Some(REQUEST_ID), describe).await {
        Ok(reply) => reply,
        Err(failure) => return failure.into(),
    };
    let Some(message) = reply.read::<Message>() else {
        return reply.failure(FailureKind::InvalidOutput).into();
    };
    let usage = message.usage.unwrap_or_default();
    let cached_input = usage.cache_read_input_tokens.unwrap_or_default();
    let new_input = usage.input_tokens.unwrap_or_default() + usage.cache_creation_input_tokens.unwrap_or_default();
    let tokens = Tokens {
        input: new_input + cached_input,
        output: usage.output_tokens.unwrap_or_default(),
        cached_input,
    };
    let kind = match message.stop_reason.as_deref() {
        Some("end_turn" | "stop_sequence") => {
            let texts = message.content.into_iter().filter(|block| block.r#type == "text");
            let text: String = texts.filter_map(|block| block.text).collect();
            return reply.answer(question.shape, read_json(&text), tokens);
        }
        Some("refusal") => FailureKind::Refused,
        Some("max_tokens" | "model_context_window_exceeded") => FailureKind::Truncated,
        _ => FailureKind::InvalidOutput,
    };
    reply.failed_answer(kind, tokens)
}
