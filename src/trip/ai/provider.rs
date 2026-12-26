use std::{sync::LazyLock, time::Duration};

use regex::Regex;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{Effort, Provider, failure::Failure};
use crate::{javascript::text, outbound::Outbound};

const OPENAI_URL: &str = "https://api.openai.com/v1";
const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
const OLLAMA_URL: &str = "https://ollama.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const ANTHROPIC_PAGE_SIZE: &str = "1000";
/// More than there will be. It only ends lists that do not end themselves.
const ANTHROPIC_MAX_PAGES: usize = 20;
const ANSWER_TIMEOUT: Duration = Duration::from_mins(5);
const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT_TOKENS: u32 = 4096;
pub const MAX_MODEL_LENGTH: usize = 160;
const EFFORTS: [Effort; 3] = [Effort::Low, Effort::Medium, Effort::High];

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

/// The models for which users may choose the effort.
static OPENAI_THINKERS: LazyLock<Regex> = LazyLock::new(|| pattern("(?i)^(o[134]|gpt-5)"));
static ANTHROPIC_THINKERS: LazyLock<Regex> = LazyLock::new(|| pattern("(?i)claude-(?:3-7|[4-9])|claude-(?:opus|sonnet|haiku)-[4-9]"));
/// The models that get the effort which was chosen. The library of the original leaves it out for all others.
static OPENAI_TAKES_EFFORT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:o[0-9]+(?:-|$)|gpt-([0-9]+)(\.[0-9]+)?(?:-(.+))?$)"));

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    display_name: String,
    provider: Provider,
    pub reasoning_efforts: Vec<Effort>,
}

pub struct Question<'a> {
    pub provider: Provider,
    pub key: &'a str,
    pub model: &'a str,
    pub effort: Option<Effort>,
    pub prompt: &'a str,
}

/// What a model answered. The text is empty when the model used up its tokens before it wrote any, and those are paid for as well.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub text: String,
    #[serde(flatten)]
    pub usage: Usage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: i32,
    pub output_tokens: i32,
}

/// Asks a model once, because every answer costs the user money.
pub async fn ask(outbound: &Outbound, question: &Question<'_>) -> Result<Answer, Failure> {
    let Question { provider, key, .. } = *question;
    let request = match provider {
        Provider::OpenAi => {
            let request = outbound.request_patiently(Method::POST, format!("{OPENAI_URL}/responses"));
            request.bearer_auth(key).json(&openai_body(question))
        }
        Provider::Anthropic => {
            let request = outbound.request_patiently(Method::POST, format!("{ANTHROPIC_URL}/messages"));
            anthropic(request, key).json(&anthropic_body(question))
        }
        Provider::Ollama => {
            let request = outbound.request_patiently(Method::POST, format!("{OLLAMA_URL}/v1/chat/completions"));
            request.bearer_auth(key).json(&ollama_body(question))
        }
    };
    let request = request.timeout(ANSWER_TIMEOUT);
    match provider {
        Provider::OpenAi => read::<OpenAiAnswer>(provider, request, refused_question).await?.finish(),
        Provider::Anthropic => Ok(read::<AnthropicAnswer>(provider, request, refused_question).await?.finish()),
        Provider::Ollama => read::<OllamaAnswer>(provider, request, refused_question).await?.finish(),
    }
}

/// The models that a key can use.
pub async fn models(outbound: &Outbound, provider: Provider, key: &str) -> Result<Vec<Model>, Failure> {
    let get = |url: String| outbound.get(url).timeout(LIST_TIMEOUT);
    let mut models = match provider {
        Provider::OpenAi => {
            let request = get(format!("{OPENAI_URL}/models")).bearer_auth(key);
            let list: OpenAiModels = read(provider, request, refused_list).await?;
            let efforts = |id: &str| {
                if OPENAI_THINKERS.is_match(id) {
                    EFFORTS.to_vec()
                } else {
                    Vec::new()
                }
            };
            list.data
                .into_iter()
                .map(|model| Model::new(provider, efforts(&model.id), model.id))
                .collect()
        }
        Provider::Anthropic => anthropic_models(outbound, key).await?,
        Provider::Ollama => {
            let request = get(format!("{OLLAMA_URL}/api/tags")).bearer_auth(key);
            let list: OllamaModels = read(provider, request, refused_list).await?;
            list.models
                .into_iter()
                .map(|model| Model::new(provider, Vec::new(), model.name))
                .collect()
        }
    };
    models.retain(|model| (1..=MAX_MODEL_LENGTH).contains(&text::length(&model.id)));
    Ok(models)
}

async fn anthropic_models(outbound: &Outbound, key: &str) -> Result<Vec<Model>, Failure> {
    let mut models = Vec::new();
    let mut last_id: Option<String> = None;
    for _ in 0..ANTHROPIC_MAX_PAGES {
        let request = outbound.get(format!("{ANTHROPIC_URL}/models")).timeout(LIST_TIMEOUT);
        let mut request = anthropic(request, key).query(&[("limit", ANTHROPIC_PAGE_SIZE)]);
        if let Some(id) = &last_id {
            request = request.query(&[("after_id", id)]);
        }
        let page: AnthropicModels = read(Provider::Anthropic, request, refused_list).await?;
        models.extend(page.data.into_iter().map(|model| Model {
            reasoning_efforts: anthropic_efforts(&model),
            display_name: model.display_name.unwrap_or_else(|| model.id.clone()),
            id: model.id,
            provider: Provider::Anthropic,
        }));
        let next = page.last_id.filter(|id| page.has_more && !id.is_empty());
        if next.is_none() || next == last_id {
            break;
        }
        last_id = next;
    }
    Ok(models)
}

impl Model {
    fn new(provider: Provider, reasoning_efforts: Vec<Effort>, id: String) -> Self {
        Self {
            display_name: id.clone(),
            id,
            provider,
            reasoning_efforts,
        }
    }
}

fn anthropic(request: RequestBuilder, key: &str) -> RequestBuilder {
    request.header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION)
}

/// Sends a request and reads the answer. Only the status of a refusal reaches the log.
async fn read<T: DeserializeOwned>(provider: Provider, request: RequestBuilder, refused: fn(StatusCode) -> Failure) -> Result<T, Failure> {
    let provider: &str = provider.into();
    let unreachable = |error: reqwest::Error| {
        tracing::warn!(provider, is_timeout = error.is_timeout(), "an AI service did not answer");
        if error.is_timeout() {
            Failure::ProviderTimeout
        } else {
            Failure::ProviderUnavailable
        }
    };
    let response = request.send().await.map_err(unreachable)?;
    let status = response.status();
    if !status.is_success() {
        tracing::warn!(provider, status = status.as_u16(), "an AI service refused a request");
        return Err(refused(status));
    }
    let body = response.bytes().await.map_err(unreachable)?;
    serde_json::from_slice(&body).map_err(|_| {
        tracing::warn!(provider, "the answer of an AI service cannot be read");
        Failure::ProviderUnavailable
    })
}

fn refused_question(status: StatusCode) -> Failure {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::KeyRejected,
        StatusCode::NOT_FOUND => Failure::ModelNotFound,
        StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE | StatusCode::UNPROCESSABLE_ENTITY => Failure::JobFailed,
        _ => Failure::ProviderUnavailable,
    }
}

fn refused_list(status: StatusCode) -> Failure {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::KeyRejected,
        _ => Failure::ProviderUnavailable,
    }
}

fn openai_body(question: &Question<'_>) -> Value {
    let mut body = json!({
        "model": question.model,
        "input": [{ "role": "user", "content": [{ "type": "input_text", "text": question.prompt }] }],
        "max_output_tokens": MAX_OUTPUT_TOKENS,
    });
    if let Some(effort) = question.effort.filter(|_| takes_effort(question.model)) {
        body["reasoning"] = json!({ "effort": effort, "summary": "detailed" });
    }
    body
}

/// Whether a model of `OpenAI` thinks: those named `o1` and so on, and all since GPT-5 but the first one for chats.
fn takes_effort(model: &str) -> bool {
    OPENAI_TAKES_EFFORT.captures(model).is_some_and(|name| {
        let Some(version) = name.get(1) else {
            return true;
        };
        let is_first_chat = name.get(2).is_none() && name.get(3).is_some_and(|variant| variant.as_str().starts_with("chat"));
        version.as_str().parse().is_ok_and(|version: u32| version >= 5) && !is_first_chat
    })
}

fn anthropic_body(question: &Question<'_>) -> Value {
    let mut body = json!({ "model": question.model, "max_tokens": MAX_OUTPUT_TOKENS });
    if let Some(effort) = question.effort {
        body["output_config"] = json!({ "effort": effort });
    }
    body["messages"] = json!([{ "role": "user", "content": [{ "type": "text", "text": question.prompt }] }]);
    body
}

fn ollama_body(question: &Question<'_>) -> Value {
    json!({
        "model": question.model,
        "max_tokens": MAX_OUTPUT_TOKENS,
        "messages": [{ "role": "user", "content": question.prompt }],
    })
}

/// Who has to have written an answer.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Writer {
    Assistant,
}

#[derive(Deserialize)]
struct OpenAiAnswer {
    error: Option<OpenAiError>,
    output: Option<Vec<OpenAiItem>>,
    usage: Option<TokenCounts>,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "an answer without these is none")]
struct OpenAiError {
    message: String,
    r#type: String,
    code: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OpenAiItem {
    #[expect(dead_code, reason = "an answer without these is none")]
    Message {
        role: Writer,
        id: String,
        content: Vec<OpenAiContent>,
    },
    /// What the model thought or used.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OpenAiContent {
    #[expect(dead_code, reason = "an answer without these is none")]
    OutputText {
        text: String,
        annotations: Vec<Value>,
    },
    Refusal {
        refusal: String,
    },
}

#[derive(Deserialize)]
struct TokenCounts {
    input_tokens: i32,
    output_tokens: i32,
}

impl OpenAiAnswer {
    fn finish(self) -> Result<Answer, Failure> {
        if self.error.is_some() {
            return Err(Failure::JobFailed);
        }
        let items = self.output.ok_or(Failure::ProviderUnavailable)?.into_iter();
        let contents = items.flat_map(|item| match item {
            OpenAiItem::Message { content, .. } => content,
            OpenAiItem::Other => Vec::new(),
        });
        let texts = contents.map(|content| match content {
            OpenAiContent::OutputText { text, .. } => text,
            OpenAiContent::Refusal { refusal } => refusal,
        });
        Ok(Answer {
            text: texts.collect(),
            usage: self.usage.map_or_else(Usage::default, |usage| Usage {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
            }),
        })
    }
}

#[derive(Deserialize)]
struct AnthropicAnswer {
    #[expect(dead_code, reason = "an answer without this is none")]
    r#type: AnthropicKind,
    content: Vec<AnthropicBlock>,
    usage: AnthropicUsage,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AnthropicKind {
    Message,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AnthropicBlock {
    Text {
        text: String,
    },
    /// What the model thought.
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct AnthropicUsage {
    input_tokens: i32,
    output_tokens: i32,
    cache_creation_input_tokens: Option<i32>,
    cache_read_input_tokens: Option<i32>,
}

impl AnthropicAnswer {
    fn finish(self) -> Answer {
        let texts = self.content.into_iter().filter_map(|block| match block {
            AnthropicBlock::Text { text } => Some(text),
            AnthropicBlock::Other => None,
        });
        let cached = [self.usage.cache_creation_input_tokens, self.usage.cache_read_input_tokens];
        Answer {
            text: texts.collect(),
            usage: Usage {
                input_tokens: cached.into_iter().flatten().fold(self.usage.input_tokens, i32::saturating_add),
                output_tokens: self.usage.output_tokens,
            },
        }
    }
}

#[derive(Deserialize)]
struct OllamaAnswer {
    choices: Vec<OllamaChoice>,
    usage: Option<OllamaUsage>,
}

#[derive(Deserialize)]
struct OllamaChoice {
    message: OllamaMessage,
}

#[derive(Deserialize)]
struct OllamaMessage {
    #[expect(dead_code, reason = "an answer of somebody else is none")]
    role: Option<Writer>,
    content: Option<OllamaContent>,
    refusal: Option<Value>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OllamaContent {
    Text(String),
    Parts(Vec<OllamaPart>),
}

#[derive(Deserialize)]
struct OllamaPart {
    r#type: String,
    text: Option<Value>,
}

#[derive(Default, Deserialize)]
struct OllamaUsage {
    prompt_tokens: Option<i32>,
    completion_tokens: Option<i32>,
}

impl OllamaAnswer {
    fn finish(self) -> Result<Answer, Failure> {
        let message = self.choices.into_iter().next().ok_or(Failure::ProviderUnavailable)?.message;
        let content = match message.content {
            Some(OllamaContent::Text(text)) => text,
            Some(OllamaContent::Parts(parts)) => {
                let texts = parts.iter().filter(|part| part.r#type == "text");
                texts.filter_map(|part| part.text.as_ref()?.as_str()).collect()
            }
            None => String::new(),
        };
        let refusal = message.refusal.as_ref().and_then(Value::as_str).unwrap_or_default();
        let usage = self.usage.unwrap_or_default();
        Ok(Answer {
            text: content + refusal,
            usage: Usage {
                input_tokens: usage.prompt_tokens.unwrap_or_default(),
                output_tokens: usage.completion_tokens.unwrap_or_default(),
            },
        })
    }
}

#[derive(Deserialize)]
struct OpenAiModels {
    data: Vec<OpenAiModel>,
}

#[derive(Deserialize)]
struct OpenAiModel {
    id: String,
}

#[derive(Deserialize)]
struct OllamaModels {
    models: Vec<OllamaModel>,
}

#[derive(Deserialize)]
struct OllamaModel {
    name: String,
}

#[derive(Deserialize)]
struct AnthropicModels {
    data: Vec<AnthropicModel>,
    #[serde(default)]
    has_more: bool,
    last_id: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicModel {
    id: String,
    #[serde(default, deserialize_with = "not_null")]
    display_name: Option<String>,
    #[serde(default)]
    capabilities: Value,
}

#[derive(Deserialize)]
struct Capabilities {
    effort: EffortSupport,
}

#[derive(Deserialize)]
struct EffortSupport {
    supported: bool,
    low: Support,
    medium: Support,
    high: Support,
}

#[derive(Deserialize)]
struct Support {
    supported: bool,
}

/// Reads a field that may be missing, but not empty.
fn not_null<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

/// What the service says about a model, or what its name says if that cannot be read.
fn anthropic_efforts(model: &AnthropicModel) -> Vec<Effort> {
    let Ok(Capabilities { effort }) = Capabilities::deserialize(&model.capabilities) else {
        return if ANTHROPIC_THINKERS.is_match(&model.id) {
            EFFORTS.to_vec()
        } else {
            Vec::new()
        };
    };
    let supported = [effort.low, effort.medium, effort.high].into_iter().zip(EFFORTS);
    let supported = supported.filter(|(support, _)| effort.supported && support.supported);
    supported.map(|(_, effort)| effort).collect()
}
