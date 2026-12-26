use reqwest::{Method, RequestBuilder, Response};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use url::Url;

use super::{
    codex::CodexClient,
    stream::{self, EventStream},
};
use crate::{
    error::{AppError, Result},
    outbound::Outbound,
};

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const ANTHROPIC_MAX_TOKENS: u32 = 4096;
const ANTHROPIC_MAX_TEMPERATURE: f64 = 1.0;
const ANTHROPIC_MAX_PAGES: usize = 20;
const OLLAMA_URL: &str = "https://ollama.com/api";
const MAX_REASON_CHARS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum ProviderName {
    Codex,
    Anthropic,
    Ollama,
}

impl ProviderName {
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug)]
pub struct Image {
    pub mime_type: String,
    pub base64: String,
}

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    pub images: Vec<Image>,
}

/// What a model is asked.
#[derive(Clone, Debug)]
pub struct Question {
    pub model_id: String,
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
}

/// What a model answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    pub content: String,
    pub model_id: String,
    pub input_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ModelInfo {
    pub id: String,
    pub name: Option<String>,
    pub metadata: Option<Map<String, Value>>,
}

/// Access to a provider on behalf of a user.
pub enum Client {
    Anthropic { outbound: Outbound, key: String },
    Ollama { outbound: Outbound, key: String },
    Codex(CodexClient),
}

#[expect(clippy::needless_pass_by_value, reason = "errors are passed on by `map_err`")]
pub fn failed(reason: impl ToString) -> AppError {
    AppError::AiCompletionFailed(reason.to_string())
}

/// Turns refusals into errors that name the reason, without the credentials some providers repeat in it.
pub async fn accepted(response: Response, to_error: fn(String) -> AppError) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let reason: String = response.text().await.unwrap_or_default().chars().take(MAX_REASON_CHARS).collect();
    Err(to_error(format!("{status}: {}", mask_credentials(&reason))))
}

/// Hides everything that looks like a credential.
pub fn mask_credentials(text: &str) -> String {
    let is_credential = |word: &str| {
        let word = word.trim_matches(|char: char| !char.is_ascii_alphanumeric());
        ["sk-", "at-", "eyJ"].iter().any(|prefix| word.starts_with(prefix)) && word.len() > 8
    };
    text.split_inclusive(|char: char| char.is_whitespace() || matches!(char, '"' | '\'' | ',' | ':' | '='))
        .map(|word| if is_credential(word) { "[REDACTED] " } else { word })
        .collect()
}

async fn read<T: DeserializeOwned>(request: RequestBuilder, to_error: fn(String) -> AppError) -> Result<T> {
    let response = request.send().await.map_err(|error| to_error(error.to_string()))?;
    accepted(response, to_error)
        .await?
        .json()
        .await
        .map_err(|error| to_error(error.to_string()))
}

impl Client {
    pub async fn models(&self) -> Result<Vec<ModelInfo>> {
        match self {
            Self::Anthropic { outbound, key } => anthropic_models(outbound, key).await,
            Self::Ollama { outbound, key } => ollama_models(outbound, key).await,
            Self::Codex(client) => client.models().await,
        }
    }

    pub async fn ask(&self, question: &Question) -> Result<Completion> {
        match self {
            Self::Anthropic { outbound, key } => {
                let request = anthropic(outbound.request_patiently(Method::POST, format!("{ANTHROPIC_URL}/messages")), key);
                let answer: AnthropicMessage = read(request.json(&anthropic_body(question, false)), AppError::AiCompletionFailed).await?;
                let texts = answer.content.into_iter().filter(|block| block.kind == "text");
                Ok(Completion {
                    content: texts.filter_map(|block| block.text).collect(),
                    model_id: answer.model.unwrap_or_else(|| question.model_id.clone()),
                    input_tokens: answer.usage.input_tokens,
                    output_tokens: answer.usage.output_tokens,
                })
            }
            Self::Ollama { outbound, key } => {
                let request = outbound
                    .request_patiently(Method::POST, format!("{OLLAMA_URL}/chat"))
                    .bearer_auth(key);
                let answer: OllamaMessage = read(request.json(&ollama_body(question, false)), AppError::AiCompletionFailed).await?;
                Ok(Completion {
                    content: answer.message.and_then(|message| message.content).unwrap_or_default(),
                    model_id: answer.model.unwrap_or_else(|| question.model_id.clone()),
                    input_tokens: answer.prompt_eval_count,
                    output_tokens: answer.eval_count,
                })
            }
            Self::Codex(client) => stream::collect(client.stream(question).await?).await,
        }
    }

    /// Asks a model and passes on its answer while it is being written.
    pub async fn stream(&self, question: &Question) -> Result<EventStream> {
        let model_id = question.model_id.clone();
        match self {
            Self::Anthropic { outbound, key } => {
                let request = anthropic(outbound.request_patiently(Method::POST, format!("{ANTHROPIC_URL}/messages")), key);
                let response = request.json(&anthropic_body(question, true)).send().await.map_err(failed)?;
                let response = accepted(response, AppError::AiCompletionFailed).await?;
                Ok(stream::from_anthropic(response, model_id))
            }
            Self::Ollama { outbound, key } => {
                let request = outbound
                    .request_patiently(Method::POST, format!("{OLLAMA_URL}/chat"))
                    .bearer_auth(key);
                let response = request.json(&ollama_body(question, true)).send().await.map_err(failed)?;
                let response = accepted(response, AppError::AiCompletionFailed).await?;
                Ok(stream::from_ollama(response, model_id))
            }
            Self::Codex(client) => client.stream(question).await,
        }
    }
}

fn anthropic(request: RequestBuilder, key: &str) -> RequestBuilder {
    request.header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION)
}

#[derive(Deserialize)]
struct AnthropicMessage {
    #[serde(default)]
    content: Vec<AnthropicBlock>,
    model: Option<String>,
    #[serde(default)]
    usage: AnthropicUsage,
}

#[derive(Deserialize)]
struct AnthropicBlock {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Default, Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct AnthropicModels {
    #[serde(default)]
    data: Vec<AnthropicModel>,
    #[serde(default)]
    has_more: bool,
    last_id: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicModel {
    id: String,
    display_name: Option<String>,
    created_at: Option<String>,
}

fn anthropic_body(question: &Question, is_streamed: bool) -> Value {
    let content = |message: &ChatMessage| {
        if message.images.is_empty() {
            return json!(message.content);
        }
        let images = message
            .images
            .iter()
            .map(|image| json!({ "type": "image", "source": { "type": "base64", "media_type": image.mime_type, "data": image.base64 } }));
        images.chain([json!({ "type": "text", "text": message.content })]).collect()
    };
    let messages: Vec<_> = question
        .messages
        .iter()
        .map(|message| json!({ "role": message.role, "content": content(message) }))
        .collect();
    let mut body = json!({
        "model": question.model_id,
        "max_tokens": question.max_tokens.unwrap_or(ANTHROPIC_MAX_TOKENS),
        "messages": messages,
    });
    if let Some(system) = &question.system {
        body["system"] = json!(system);
    }
    if let Some(temperature) = question.temperature {
        body["temperature"] = json!(temperature.min(ANTHROPIC_MAX_TEMPERATURE));
    }
    if is_streamed {
        body["stream"] = json!(true);
    }
    body
}

async fn anthropic_models(outbound: &Outbound, key: &str) -> Result<Vec<ModelInfo>> {
    let mut models = Vec::new();
    let mut last_id: Option<String> = None;
    for _ in 0..ANTHROPIC_MAX_PAGES {
        let mut url = Url::parse(&format!("{ANTHROPIC_URL}/models?limit=1000")).expect("the address is valid");
        if let Some(last_id) = &last_id {
            url.query_pairs_mut().append_pair("after_id", last_id);
        }
        let page: AnthropicModels = read(anthropic(outbound.get(url), key), AppError::AiModelFetchFailed).await?;
        models.extend(page.data.into_iter().map(|model| {
            ModelInfo {
                id: model.id,
                name: model.display_name,
                metadata: model
                    .created_at
                    .map(|created_at| Map::from_iter([("createdAt".to_owned(), json!(created_at))])),
            }
        }));
        last_id = page.last_id.filter(|_| page.has_more);
        if last_id.is_none() {
            break;
        }
    }
    Ok(models)
}

#[derive(Deserialize)]
struct OllamaMessage {
    message: Option<OllamaContent>,
    model: Option<String>,
    prompt_eval_count: Option<u32>,
    eval_count: Option<u32>,
}

#[derive(Deserialize)]
struct OllamaContent {
    content: Option<String>,
}

#[derive(Deserialize)]
struct OllamaModels {
    #[serde(default)]
    models: Vec<OllamaModel>,
}

#[derive(Deserialize)]
struct OllamaModel {
    name: String,
    model: Option<String>,
    details: Option<Map<String, Value>>,
}

fn ollama_body(question: &Question, is_streamed: bool) -> Value {
    let system = question
        .system
        .iter()
        .map(|system| json!({ "role": Role::System, "content": system }));
    let messages = question.messages.iter().map(|message| {
        let mut body = json!({ "role": message.role, "content": message.content });
        if !message.images.is_empty() {
            body["images"] = message.images.iter().map(|image| json!(image.base64)).collect();
        }
        body
    });
    let mut options = Map::new();
    if let Some(temperature) = question.temperature {
        options.insert("temperature".to_owned(), json!(temperature));
    }
    if let Some(max_tokens) = question.max_tokens {
        options.insert("num_predict".to_owned(), json!(max_tokens));
    }
    let mut body = json!({
        "model": question.model_id,
        "messages": system.chain(messages).collect::<Vec<_>>(),
        "stream": is_streamed,
    });
    if !options.is_empty() {
        body["options"] = options.into();
    }
    body
}

async fn ollama_models(outbound: &Outbound, key: &str) -> Result<Vec<ModelInfo>> {
    let request = outbound.get(format!("{OLLAMA_URL}/tags")).bearer_auth(key);
    let list: OllamaModels = read(request, AppError::AiModelFetchFailed).await?;
    let models = list.models.into_iter().map(|model| ModelInfo {
        name: Some(model.model.unwrap_or_else(|| model.name.clone())),
        id: model.name,
        metadata: model.details,
    });
    Ok(models.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> Question {
        Question {
            model_id: "model".to_owned(),
            system: Some("system".to_owned()),
            messages: vec![ChatMessage {
                role: Role::User,
                content: "text".to_owned(),
                images: vec![Image {
                    mime_type: "image/png".to_owned(),
                    base64: "AAAA".to_owned(),
                }],
            }],
            max_tokens: None,
            temperature: Some(1.5),
        }
    }

    #[test]
    fn writes_anthropic_requests() {
        assert_eq!(
            anthropic_body(&question(), true),
            json!({
                "model": "model",
                "max_tokens": 4096,
                "system": "system",
                "temperature": 1.0,
                "stream": true,
                "messages": [{ "role": "user", "content": [
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } },
                    { "type": "text", "text": "text" },
                ] }],
            })
        );
    }

    #[test]
    fn writes_ollama_requests() {
        assert_eq!(
            ollama_body(&question(), false),
            json!({
                "model": "model",
                "stream": false,
                "options": { "temperature": 1.5 },
                "messages": [
                    { "role": "system", "content": "system" },
                    { "role": "user", "content": "text", "images": ["AAAA"] },
                ],
            })
        );
    }

    #[test]
    fn never_repeats_credentials() {
        let masked = mask_credentials(r#"invalid x-api-key: "sk-ant-api03-secret", token=eyJhbGciOiJIUzI1NiJ9.e30.x"#);
        assert!(!masked.contains("secret") && !masked.contains("eyJ"), "{masked}");
        assert_eq!(mask_credentials("model not found"), "model not found");
    }
}
