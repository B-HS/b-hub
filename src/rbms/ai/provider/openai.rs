use std::sync::LazyLock;

use axum::http::HeaderName;
use regex::Regex;
use reqwest::{Method, RequestBuilder};
use serde::Deserialize;
use serde_json::json;

use super::{
    ANSWER_TIMEOUT, Answer, CHECK_TIMEOUT, Failure, FailureKind, Model, Question, Tokens,
    http::{Reply, call, read_json, with_json},
};
use crate::{javascript::number::deserialize_optional_integer, outbound::Outbound};

const URL: &str = "https://api.openai.com/v1";
const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
const MAX_SCHEMA_NAME_LENGTH: usize = 64;
const OUT_OF_QUOTA: [&str; 5] = [
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
];

static NO_SCHEMA_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("[^A-Za-z0-9_-]").expect("the expression is valid"));

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    r#type: Option<String>,
    code: Option<String>,
}

#[derive(Deserialize)]
struct Response {
    status: String,
    error: Option<ResponseError>,
    incomplete_details: Option<Incomplete>,
    #[serde(default)]
    output: Vec<Item>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct ResponseError {
    code: Option<String>,
}

#[derive(Deserialize)]
struct Incomplete {
    reason: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    r#type: String,
    content: Option<Vec<Content>>,
}

#[derive(Deserialize)]
struct Content {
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
    input_tokens_details: Option<InputDetails>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct InputDetails {
    #[serde(deserialize_with = "deserialize_optional_integer")]
    cached_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    id: String,
}

fn request(outbound: &Outbound, method: Method, path: &str, key: &str) -> RequestBuilder {
    outbound.request_guarded(method, format!("{URL}{path}")).bearer_auth(key)
}

fn describe(reply: &Reply) -> Failure {
    let error = reply.read::<ErrorBody>().map(|body| body.error);
    let (code, r#type) = error.map_or((None, None), |error| (error.code, error.r#type));
    let is_out_of_quota = [&code, &r#type]
        .into_iter()
        .flatten()
        .any(|name| OUT_OF_QUOTA.contains(&name.as_str()));
    reply.refusal(code.or(r#type).as_deref(), is_out_of_quota)
}

async fn list(outbound: &Outbound, key: &str) -> Result<Reply, Failure> {
    let request = request(outbound, Method::GET, "/models", key);
    call(request, CHECK_TIMEOUT, Some(REQUEST_ID), describe).await
}

pub async fn check_key(outbound: &Outbound, key: &str) -> Result<(), Failure> {
    list(outbound, key).await.map(drop)
}

pub async fn models(outbound: &Outbound, key: &str) -> Result<Vec<Model>, Failure> {
    let reply = list(outbound, key).await?;
    let list: ModelList = reply.read().ok_or_else(|| reply.failure(FailureKind::InvalidOutput))?;
    let models = list.data.into_iter().map(|model| Model {
        label: model.id.clone(),
        id: model.id,
        structured: None,
    });
    Ok(models.collect())
}

pub async fn ask(outbound: &Outbound, key: &str, question: &Question<'_>) -> Answer {
    let schema_name: String = NO_SCHEMA_NAME
        .replace_all(question.schema_name, "_")
        .chars()
        .take(MAX_SCHEMA_NAME_LENGTH)
        .collect();
    let body = json!({
        "model": question.model,
        "instructions": question.system,
        "input": question.input,
        "max_output_tokens": question.max_output_tokens,
        "store": false,
        "text": {
            "format": { "type": "json_schema", "name": schema_name, "strict": true, "schema": question.shape.schema() },
        },
    });
    let request = with_json(request(outbound, Method::POST, "/responses", key), &body);
    let reply = match call(request, ANSWER_TIMEOUT, Some(REQUEST_ID), describe).await {
        Ok(reply) => reply,
        Err(failure) => return failure.into(),
    };
    let Some(response) = reply.read::<Response>() else {
        return reply.failure(FailureKind::InvalidOutput).into();
    };
    let usage = response.usage.unwrap_or_default();
    let tokens = Tokens {
        input: usage.input_tokens.unwrap_or_default(),
        output: usage.output_tokens.unwrap_or_default(),
        cached_input: usage.input_tokens_details.unwrap_or_default().cached_tokens.unwrap_or_default(),
    };
    let kind = match response.status.as_str() {
        "completed" => {
            let messages = response.output.into_iter().filter(|item| item.r#type == "message");
            let contents: Vec<_> = messages.filter_map(|item| item.content).flatten().collect();
            if !contents.iter().any(|content| content.r#type == "refusal") {
                let texts = contents.into_iter().filter(|content| content.r#type == "output_text");
                let text: String = texts.filter_map(|content| content.text).collect();
                return reply.answer(question.shape, read_json(&text), tokens);
            }
            FailureKind::Refused
        }
        "failed" => match response.error.and_then(|error| error.code).as_deref() {
            Some("rate_limit_exceeded") => FailureKind::RateLimited,
            Some("invalid_prompt") => FailureKind::Refused,
            _ => FailureKind::Unavailable,
        },
        "incomplete" => match response.incomplete_details.and_then(|details| details.reason).as_deref() {
            Some("content_filter") => FailureKind::Refused,
            _ => FailureKind::Truncated,
        },
        _ => FailureKind::Unavailable,
    };
    reply.failed_answer(kind, tokens)
}
