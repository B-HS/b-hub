use std::time::Duration;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::TimeDelta;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    Ai,
    provider::{ChatMessage, ModelInfo, Question, Role, accepted, with_body},
    stream::{self, EventStream},
};
use crate::{
    error::{AppError, Result},
    outbound::Outbound,
    time::Timestamp,
};

const CODEX_URL: &str = "https://chatgpt.com/backend-api/codex";
/// Where the same models answer with a key that is paid for by use.
const API_URL: &str = "https://api.openai.com/v1";
const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
const WHOAMI_URL: &str = "https://auth.openai.com/api/accounts/v1/user-auth-credential/whoami";
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const CLIENT_VERSION: &str = "0.144.1";
const ORIGINATOR: &str = "codex_cli_rs";
/// Tokens of this kind do not name their account.
const OPAQUE_TOKEN_PREFIX: &str = "at-";
/// Tokens that expire within this time are renewed before they are used.
const RENEWAL_MARGIN: TimeDelta = TimeDelta::minutes(5);
const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);

/// Offered when the provider does not list any models.
const DEFAULT_MODELS: [(&str, &str); 7] = [
    ("gpt-5.6-sol", "GPT-5.6 Sol"),
    ("gpt-5.6-terra", "GPT-5.6 Terra"),
    ("gpt-5.6-luna", "GPT-5.6 Luna"),
    ("gpt-5.5", "GPT-5.5"),
    ("gpt-5.4", "GPT-5.4"),
    ("gpt-5.4-mini", "GPT-5.4 Mini"),
    ("gpt-5.3-codex-spark", "GPT-5.3 Codex Spark"),
];

/// The credentials of a `ChatGPT` account, as they are stored after encryption.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexCredentials {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    pub access_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_refresh: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    exp: Option<i64>,
    #[serde(rename = "https://api.openai.com/auth")]
    account: Option<AccountClaims>,
}

#[derive(Deserialize)]
struct AccountClaims {
    chatgpt_account_id: Option<String>,
}

#[derive(Deserialize)]
struct RenewedTokens {
    access_token: String,
    refresh_token: Option<String>,
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct Refusal {
    error: Option<String>,
}

#[derive(Deserialize)]
struct Whoami {
    chatgpt_account_id: String,
}

/// Reads a token without checking its signature, which only the provider can do.
fn claims(token: &str) -> Option<Claims> {
    let payload = token.split('.').nth(1)?;
    let payload = BASE64_URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&payload).ok()
}

fn account_of(token: &str) -> Option<String> {
    claims(token)?.account?.chatgpt_account_id
}

impl CodexCredentials {
    fn expires_at(&self) -> Option<Timestamp> {
        Timestamp::from_millis(claims(&self.access_token)?.exp?.checked_mul(1000)?)
    }

    /// Tokens that do not tell when they expire are renewed before every use.
    fn is_expiring(&self, now: Timestamp) -> bool {
        self.expires_at().is_none_or(|expires_at| expires_at - now < RENEWAL_MARGIN)
    }

    /// Remembers the account, which later tokens might not name.
    pub fn with_account(self) -> Result<Self> {
        let account_id = self
            .account_id
            .clone()
            .or_else(|| account_of(self.id_token.as_deref()?))
            .ok_or_else(|| AppError::AiCredentialsInvalid("the id token does not name an account".to_owned()))?;
        Ok(Self {
            account_id: Some(account_id),
            ..self
        })
    }

    fn account(&self) -> Option<String> {
        let named = self.account_id.clone().filter(|id| !id.is_empty());
        named
            .or_else(|| account_of(self.id_token.as_deref()?))
            .or_else(|| account_of(&self.access_token))
    }
}

/// Access to the models of `OpenAI`, either with a `ChatGPT` login or with a key.
pub struct CodexClient {
    outbound: Outbound,
    access: Access,
}

enum Access {
    Account {
        token: String,
        account_id: String,
        is_renewable: bool,
    },
    Key(String),
}

#[derive(Deserialize)]
struct CodexModels {
    #[serde(default)]
    models: Vec<CodexModel>,
}

#[derive(Deserialize)]
struct CodexModel {
    slug: String,
    display_name: Option<String>,
    description: Option<String>,
    context_window: Option<u64>,
}

#[derive(Deserialize)]
struct ApiModels {
    #[serde(default)]
    data: Vec<ApiModel>,
}

#[derive(Deserialize)]
struct ApiModel {
    id: String,
    #[serde(default)]
    created: i64,
}

impl CodexClient {
    pub fn new(outbound: Outbound, credentials: CodexCredentials) -> Result<Self> {
        let account_id = credentials
            .account()
            .ok_or_else(|| AppError::AiCredentialsInvalid("the credentials do not name an account".to_owned()))?;
        Ok(Self {
            outbound,
            access: Access::Account {
                account_id,
                is_renewable: credentials.refresh_token.is_some(),
                token: credentials.access_token,
            },
        })
    }

    pub fn with_key(outbound: Outbound, key: String) -> Self {
        Self {
            outbound,
            access: Access::Key(key),
        }
    }

    async fn send(&self, request: RequestBuilder, to_error: fn(String) -> AppError) -> Result<Response> {
        let (request, is_renewable) = match &self.access {
            Access::Account {
                token,
                account_id,
                is_renewable,
            } => {
                let request = request.bearer_auth(token).header("chatgpt-account-id", account_id);
                (request.header("originator", ORIGINATOR), *is_renewable)
            }
            Access::Key(key) => (request.bearer_auth(key), false),
        };
        let response = request.send().await.map_err(|error| to_error(error.to_string()))?;
        if response.status() == StatusCode::UNAUTHORIZED && !is_renewable {
            return Err(AppError::AiReauthRequired(
                "provider rejected access token with 401, re-register required".to_owned(),
            ));
        }
        accepted(response, to_error).await
    }

    pub async fn models(&self) -> Result<Vec<ModelInfo>> {
        match self.access {
            Access::Account { .. } => self.account_models().await,
            Access::Key(_) => self.key_models().await,
        }
    }

    /// Lists the models that write texts, the latest first. The provider names all of its models without telling what they do.
    async fn key_models(&self) -> Result<Vec<ModelInfo>> {
        let request = self.outbound.get(format!("{API_URL}/models"));
        let response = self.send(request, AppError::AiModelFetchFailed).await?;
        let list: ApiModels = response
            .json()
            .await
            .map_err(|error| AppError::AiModelFetchFailed(error.to_string()))?;
        let mut models: Vec<_> = list.data.into_iter().filter(|model| writes_text(&model.id)).collect();
        models.sort_by(|one, other| other.created.cmp(&one.created).then_with(|| one.id.cmp(&other.id)));
        let models = models.into_iter().map(|model| ModelInfo {
            id: model.id,
            name: None,
            metadata: None,
        });
        Ok(models.collect())
    }

    async fn account_models(&self) -> Result<Vec<ModelInfo>> {
        let request = self.outbound.get(format!("{CODEX_URL}/models?client_version={CLIENT_VERSION}"));
        let response = self.send(request, AppError::AiModelFetchFailed).await?;
        let list: CodexModels = response
            .json()
            .await
            .map_err(|error| AppError::AiModelFetchFailed(error.to_string()))?;
        if list.models.is_empty() {
            let models = DEFAULT_MODELS.map(|(id, name)| ModelInfo {
                id: id.to_owned(),
                name: Some(name.to_owned()),
                metadata: None,
            });
            return Ok(models.into());
        }
        let models = list.models.into_iter().map(|model| {
            let description = model
                .description
                .filter(|text| !text.is_empty())
                .map(|text| ("description", json!(text)));
            let window = model
                .context_window
                .filter(|window| *window > 0)
                .map(|window| ("contextWindow", json!(window)));
            let metadata: Map<_, _> = [description, window]
                .into_iter()
                .flatten()
                .map(|(name, value)| (name.to_owned(), value))
                .collect();
            ModelInfo {
                id: model.slug,
                name: model.display_name,
                metadata: Some(metadata),
            }
        });
        Ok(models.collect())
    }

    pub async fn stream(&self, question: Question) -> Result<EventStream> {
        let model_id = question.model_id.clone();
        let mut body = json!({
            "model": question.model_id,
            "instructions": question.system.as_deref().unwrap_or_default(),
            "input": question.messages.iter().map(input).collect::<Vec<_>>(),
            "store": false,
            "stream": true,
            "tool_choice": "auto",
            "include": [],
        });
        let request = match self.access {
            Access::Account { .. } => self
                .outbound
                .request_patiently(Method::POST, format!("{CODEX_URL}/responses"))
                .header("session_id", Uuid::new_v4().to_string()),
            Access::Key(_) => {
                // Accounts have limits of their own instead, and refuse this.
                if let Some(max_tokens) = question.max_tokens {
                    body["max_output_tokens"] = json!(max_tokens);
                }
                self.outbound.request_patiently(Method::POST, format!("{API_URL}/responses"))
            }
        };
        let response = self.send(with_body(request, &body, question), AppError::AiCompletionFailed).await?;
        Ok(stream::from_codex(response, model_id))
    }
}

/// Tells by its name whether a model writes texts. Those for pictures, voices and searches have the same beginnings.
fn writes_text(id: &str) -> bool {
    const OTHERS: [&str; 10] = [
        "audio",
        "realtime",
        "image",
        "tts",
        "transcribe",
        "search",
        "instruct",
        "embedding",
        "moderation",
        "diarize",
    ];
    let is_reasoning = id
        .strip_prefix('o')
        .is_some_and(|rest| rest.starts_with(|letter: char| letter.is_ascii_digit()));
    (id.starts_with("gpt-") || is_reasoning) && !OTHERS.iter().any(|other| id.contains(other))
}

fn input(message: &ChatMessage) -> Value {
    let text_kind = if message.role == Role::Assistant {
        "output_text"
    } else {
        "input_text"
    };
    let images = message
        .images
        .iter()
        .map(|image| json!({ "type": "input_image", "image_url": format!("data:{};base64,{}", image.mime_type, image.placeholder) }));
    let content: Vec<_> = images.chain([json!({ "type": text_kind, "text": message.content })]).collect();
    json!({ "type": "message", "role": message.role, "content": content })
}

impl Ai {
    /// Finds out which account a token belongs to.
    pub(super) async fn codex_account(&self, access_token: &str) -> Result<String> {
        if let Some(account_id) = account_of(access_token) {
            return Ok(account_id);
        }
        let invalid = |reason: String| AppError::AiCredentialsInvalid(reason);
        if !access_token.starts_with(OPAQUE_TOKEN_PREFIX) {
            return Err(invalid("the access token does not name an account".to_owned()));
        }
        let request = self.outbound.get(WHOAMI_URL).bearer_auth(access_token);
        let response = request.send().await.map_err(|error| invalid(error.to_string()))?;
        let whoami: Whoami = accepted(response, AppError::AiCredentialsInvalid)
            .await?
            .json()
            .await
            .map_err(|error| invalid(error.to_string()))?;
        Ok(whoami.chatgpt_account_id)
    }

    /// Makes sure that credentials are still valid, renewing and storing them when they are about to expire.
    pub(super) async fn fresh_codex_credentials(&self, connection_id: i32, stored: CodexCredentials) -> Result<CodexCredentials> {
        let now = Timestamp::now();
        if stored.refresh_token.is_none() {
            return if stored.expires_at().is_some_and(|expires_at| expires_at <= now) {
                Err(AppError::AiReauthRequired(
                    "access token expired and no refresh token stored, re-register required".to_owned(),
                ))
            } else {
                Ok(stored)
            };
        }
        if !stored.is_expiring(now) {
            return Ok(stored);
        }
        let ai = self.clone();
        self.background
            .complete("renewal of ai credentials", async move {
                ai.renew_once(connection_id, &stored, now).await
            })
            .await
    }

    /// Renews credentials, unless another request has just done so. A refresh token works only once, so this has to run until the
    /// next one is stored.
    async fn renew_once(&self, connection_id: i32, stored: &CodexCredentials, now: Timestamp) -> Result<CodexCredentials> {
        let lock = self.renewals.get_with(connection_id, Default::default);
        let _guard = lock.lock().await;
        let (encrypted, current) = self.codex_credentials(connection_id).await?;
        if current.access_token != stored.access_token && !current.is_expiring(now) {
            return Ok(current);
        }
        let renewed = self.renew_codex_credentials(current).await?;
        self.replace_codex_credentials(connection_id, &encrypted, &renewed).await;
        Ok(renewed)
    }

    async fn renew_codex_credentials(&self, current: CodexCredentials) -> Result<CodexCredentials> {
        let refused = |reason: String| AppError::AiTokenRefreshFailed(reason);
        let response = self
            .outbound
            .post(TOKEN_URL)
            .timeout(TOKEN_TIMEOUT)
            .json(&json!({ "client_id": CLIENT_ID, "grant_type": "refresh_token", "refresh_token": current.refresh_token }))
            .send()
            .await
            .map_err(|error| refused(error.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let reason = response.json::<Refusal>().await.ok().and_then(|refusal| refusal.error);
            return Err(match reason {
                Some(reason) if is_final(&reason) => AppError::AiReauthRequired(refused(reason).to_string()),
                Some(reason) => refused(format!("{status}: {reason}")),
                None => refused(status.to_string()),
            });
        }
        let renewed: RenewedTokens = response.json().await.map_err(|error| refused(error.to_string()))?;
        Ok(CodexCredentials {
            access_token: renewed.access_token,
            refresh_token: renewed.refresh_token.or(current.refresh_token),
            id_token: renewed.id_token.or(current.id_token),
            account_id: current.account_id,
            last_refresh: Some(Timestamp::now().to_string()),
        })
    }

    /// Stores renewed credentials in place of the ones they were made from, unless the user has connected again in the meantime. Losing
    /// them locks the user out, so failures are recorded with the connection.
    async fn replace_codex_credentials(&self, connection_id: i32, replaced: &str, renewed: &CodexCredentials) {
        let stored = async {
            let encrypted = self.keys.encrypt(renewed).await?;
            let now = Timestamp::now();
            sqlx::query!(
                "UPDATE ai_providers SET credentials = ?, last_refreshed_at = ?, updated_at = ? WHERE id = ? AND credentials = ?",
                encrypted,
                now,
                now,
                connection_id,
                replaced
            )
            .execute(&self.database)
            .await?;
            Ok::<_, AppError>(())
        };
        if let Err(error) = stored.await {
            tracing::error!(%error, connection_id, "renewed credentials could not be stored");
            self.require_reconnecting(connection_id, replaced, "token rotated but persist failed")
                .await;
        }
    }

    /// Reads the credentials of a connection, both as they are stored and decrypted.
    async fn codex_credentials(&self, connection_id: i32) -> Result<(String, CodexCredentials)> {
        let encrypted = sqlx::query_scalar!("SELECT credentials FROM ai_providers WHERE id = ?", connection_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::AiProviderNotFound)?;
        let credentials = self.keys.decrypt(&encrypted).await?;
        Ok((encrypted, credentials))
    }
}

/// Whether a refresh token is no longer worth trying.
fn is_final(reason: &str) -> bool {
    let reason = reason.to_ascii_lowercase();
    reason == "invalid_grant" || reason.starts_with("refresh_token")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT_CLAIMS: &str = "https://api.openai.com/auth";

    fn token(claims: &Value) -> String {
        format!("header.{}.signature", BASE64_URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    fn credentials(access_token: String) -> CodexCredentials {
        CodexCredentials {
            id_token: None,
            access_token,
            refresh_token: None,
            account_id: None,
            last_refresh: None,
        }
    }

    #[test]
    fn finds_the_account_in_tokens() {
        let claims = json!({ ACCOUNT_CLAIMS: { "chatgpt_account_id": "account" } });
        assert_eq!(credentials(token(&claims)).account().as_deref(), Some("account"));
        let named = CodexCredentials {
            account_id: Some("named".to_owned()),
            ..credentials(token(&claims))
        };
        assert_eq!(named.account().as_deref(), Some("named"));
        assert_eq!(credentials("opaque".to_owned()).account(), None);
    }

    #[test]
    fn renews_tokens_in_advance() {
        let now = Timestamp::from_millis(1_000_000_000).unwrap();
        for (expires_in_seconds, expected) in [(600, false), (299, true), (-1, true)] {
            let claims = json!({ "exp": 1_000_000 + expires_in_seconds });
            assert_eq!(credentials(token(&claims)).is_expiring(now), expected, "{expires_in_seconds}");
        }
        assert!(credentials("opaque".to_owned()).is_expiring(now));
    }

    #[test]
    fn knows_the_models_that_write() {
        for id in ["gpt-5.6-sol", "gpt-5.3-codex", "gpt-4.1-mini", "o3", "o4-mini"] {
            assert!(writes_text(id), "{id}");
        }
        for id in [
            "gpt-image-1",
            "gpt-4o-realtime-preview",
            "gpt-4o-mini-tts",
            "gpt-4o-search-preview",
            "text-embedding-3-large",
            "omni-moderation-latest",
            "whisper-1",
            "sora-2",
        ] {
            assert!(!writes_text(id), "{id}");
        }
    }

    #[test]
    fn tells_final_refusals_apart() {
        assert!(is_final("invalid_grant") && is_final("refresh_token_reused"));
        assert!(!is_final("temporarily_unavailable"));
    }
}
