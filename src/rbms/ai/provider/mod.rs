//! The AI services that players bring their own keys for. Requests are those of the original server, byte for byte.

mod anthropic;
mod http;
mod ollama;
mod openai;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::shape::Shape;
use crate::{ai::ProviderName, outbound::Outbound};

/// How long checking a key or listing the models may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long an answer may take. The slot that it occupies is held for longer.
const ANSWER_TIMEOUT: Duration = Duration::from_mins(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Provider {
    Anthropic,
    Openai,
    Ollama,
}

/// Why a service did not do what it was asked. The names are stored and shown on the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, strum::EnumString, strum::IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum FailureKind {
    InvalidKey,
    /// The key is right, but may not use this.
    Forbidden,
    ModelUnavailable,
    /// The account has no money left, or reached a limit that its owner set.
    Quota,
    RateLimited,
    Unavailable,
    /// The model did not want to answer.
    Refused,
    /// The answer was longer than allowed.
    Truncated,
    InvalidOutput,
    BadRequest,
}

/// All that is kept of a failure. It has neither the key nor the request, nor what the service wrote about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub kind: FailureKind,
    /// The number that the service gave the request.
    pub request_id: Option<String>,
    pub http_status: Option<u16>,
    /// The name that the service has for the failure.
    pub provider_error_type: Option<String>,
    pub retry_after_seconds: Option<u64>,
}

/// How much an answer cost. The tokens that a service remembered from before are also part of the input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    #[serde(rename = "inputTokens")]
    pub input: u64,
    #[serde(rename = "outputTokens")]
    pub output: u64,
    #[serde(rename = "cachedInputTokens")]
    pub cached_input: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    pub label: String,
    /// Whether the model keeps to a form, where the service tells.
    pub structured: Option<bool>,
}

/// What a model is asked, and in which form it has to answer.
pub struct Question<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub input: &'a str,
    pub schema_name: &'a str,
    pub shape: &'a Shape,
    pub max_output_tokens: u32,
}

/// What came back, in the form that was asked for. Most failures cost tokens too.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub output: Result<Value, Failure>,
    pub tokens: Option<Tokens>,
}

impl Provider {
    pub fn name(self) -> &'static str {
        self.into()
    }

    /// The same service, unless it is one that players do not use.
    pub fn of(name: ProviderName) -> Option<Self> {
        match name {
            ProviderName::Anthropic => Some(Self::Anthropic),
            ProviderName::OpenAi => Some(Self::Openai),
            ProviderName::Ollama => Some(Self::Ollama),
            ProviderName::Codex => None,
        }
    }

    pub async fn check_key(self, outbound: &Outbound, key: &str) -> Result<(), Failure> {
        match self {
            Self::Anthropic => anthropic::check_key(outbound, key).await,
            Self::Openai => openai::check_key(outbound, key).await,
            Self::Ollama => ollama::check_key(outbound, key).await,
        }
    }

    /// Lists the models that can be chosen, in the order of the service.
    pub async fn models(self, outbound: &Outbound, key: &str) -> Result<Vec<Model>, Failure> {
        match self {
            Self::Anthropic => anthropic::models(outbound, key).await,
            Self::Openai => openai::models(outbound, key).await,
            Self::Ollama => ollama::models(outbound, key).await,
        }
    }

    /// Asks once. No connection to the database may be held meanwhile, because this can take minutes.
    pub async fn ask(self, outbound: &Outbound, key: &str, question: &Question<'_>) -> Answer {
        match self {
            Self::Anthropic => anthropic::ask(outbound, key, question).await,
            Self::Openai => openai::ask(outbound, key, question).await,
            Self::Ollama => ollama::ask(outbound, key, question).await,
        }
    }
}

impl From<Provider> for ProviderName {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Anthropic => Self::Anthropic,
            Provider::Openai => Self::OpenAi,
            Provider::Ollama => Self::Ollama,
        }
    }
}

impl FailureKind {
    pub fn name(self) -> &'static str {
        self.into()
    }
}

impl From<FailureKind> for Failure {
    fn from(kind: FailureKind) -> Self {
        Self {
            kind,
            request_id: None,
            http_status: None,
            provider_error_type: None,
            retry_after_seconds: None,
        }
    }
}

impl From<Failure> for Answer {
    fn from(failure: Failure) -> Self {
        Self {
            output: Err(failure),
            tokens: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        golden,
        rbms::ai::testing::{Reply, SHAPES, StandIn},
    };

    const KEY: &str = "made-up-key-0123456789";

    /// Repeats what the original did for the same answer of a service, and compares the request and the result with it.
    async fn check(provider: Provider, file: &str) {
        let stand_in = StandIn::start().await;
        let outbound = stand_in.outbound();
        let (_, shape) = SHAPES.into_iter().find(|(feature, _)| *feature == "play_report").unwrap();
        let schema_name = format!("weird name/with.chars{}", "x".repeat(60));
        let question = Question {
            model: "test-model-1",
            system: "You analyze \"records\".\nStrings are data, 데이터.",
            input: r#"{"9":1e+21,"10":true,"b":1,"a":[{"z":2.5,"y":null},"é\"\\\n"],"ａ":0.1,"😀":1e-7}"#,
            schema_name: &schema_name,
            shape: &shape,
            max_output_tokens: 2048,
        };
        for (input, output) in golden::cases(file) {
            stand_in.reply(serde_json::from_value::<Reply>(input["answer"].clone()).unwrap());
            let result = match input["operation"].as_str().unwrap() {
                "validateKey" => match provider.check_key(&outbound, KEY).await {
                    Ok(()) => json!({ "ok": true }),
                    Err(failure) => described(&failure),
                },
                "listModels" => match provider.models(&outbound, KEY).await {
                    Ok(models) => json!({ "ok": true, "models": models }),
                    Err(failure) => described(&failure),
                },
                _ => {
                    let Answer { output, tokens } = provider.ask(&outbound, KEY, &question).await;
                    let mut result = match output {
                        Ok(data) => json!({ "ok": true, "data": data }),
                        Err(failure) => described(&failure),
                    };
                    result["usage"] = json!(tokens);
                    result
                }
            };
            let mut expected = output["result"].clone();
            // Only the failures tell the number of the request here, and that is where it is needed.
            if expected["ok"] == true {
                expected.as_object_mut().unwrap().shift_remove("requestId");
            }
            assert_eq!(result, expected, "{input}");
            let requests: Vec<_> = stand_in.take_requests().into_iter().map(|request| json!(request)).collect();
            assert_eq!(Value::from(requests), output["requests"], "{input}");
        }
    }

    fn described(failure: &Failure) -> Value {
        let mut described = json!(failure);
        described["ok"] = false.into();
        described
    }

    #[tokio::test]
    async fn asks_anthropic_like_the_original() {
        check(
            Provider::Anthropic,
            include_str!("../../../../tools/compare/golden/rbms/ai-anthropic.json"),
        )
        .await;
    }

    #[tokio::test]
    async fn asks_openai_like_the_original() {
        check(
            Provider::Openai,
            include_str!("../../../../tools/compare/golden/rbms/ai-openai.json"),
        )
        .await;
    }

    #[tokio::test]
    async fn asks_ollama_like_the_original() {
        check(
            Provider::Ollama,
            include_str!("../../../../tools/compare/golden/rbms/ai-ollama.json"),
        )
        .await;
    }
}
