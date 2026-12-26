//! Keys, models, limits and usage of the AI services.

use std::sync::LazyLock;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    routing::{get, post, put},
};
use garde::Validate;
use regex::Regex;
use serde::{Deserialize, Deserializer, de::Error};

use crate::{
    AppState,
    extract::Reason,
    javascript::{
        number::{deserialize_integer, deserialize_optional_integer},
        text,
    },
    rbms::{
        Code, Rbms, RbmsError, Result,
        ai::{Credential, Model, OperatorLimits, Provider, Summary, UserSetting},
        extract::{AdminSession, RbmsPath, SiteAccount, read_json},
        limits::{Limit, body},
    },
    response::Success,
    time::Timestamp,
};

const MIN_KEY_LENGTH: usize = 8;
const MAX_KEY_LENGTH: usize = 512;
const MAX_MODEL_LENGTH: usize = 128;
const MAX_DAILY_CALLS: i32 = 1000;
const MAX_CONCURRENT_RUNS: i32 = 5;
const MAX_MONTHLY_TOKENS: i64 = 1_000_000_000_000;

static MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9._:/@-]+$").expect("the expression is valid"));

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/me/ai/credentials", get(list_credentials))
        .route("/fe/me/ai/credentials/{provider}", put(register).patch(choose_model).delete(forget))
        .route("/fe/me/ai/credentials/{provider}/validate", post(check_again))
        .route("/fe/me/ai/credentials/{provider}/models", get(list_models))
        .route("/fe/me/ai/settings", get(show_setting).put(change_setting))
        .route("/fe/me/ai/usage", get(show_usage))
        .route("/admin/ai/limits", get(show_limits).put(change_limits))
        .layer(DefaultBodyLimit::max(body::AI))
}

#[derive(Deserialize, Validate)]
struct NewKey {
    #[garde(custom(check_key))]
    api_key: String,
}

#[derive(Deserialize, Validate)]
struct ChosenModel {
    #[garde(custom(check_model))]
    model: String,
}

/// Both have to be there, because one that is `null` is taken away.
#[derive(Deserialize, Validate)]
struct NewSetting {
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 1, max = MAX_MONTHLY_TOKENS)))]
    monthly_token_limit: Option<i64>,
    #[serde(deserialize_with = "deserialize_provider")]
    #[garde(skip)]
    default_provider: Option<Provider>,
}

#[derive(Deserialize, Validate)]
struct NewLimits {
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = MAX_DAILY_CALLS))]
    daily_calls: i32,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(min = 1, max = MAX_CONCURRENT_RUNS))]
    concurrent_runs: i32,
    #[serde(deserialize_with = "deserialize_optional_integer")]
    #[garde(inner(range(min = 1, max = MAX_MONTHLY_TOKENS)))]
    default_monthly_token_limit: Option<i64>,
}

/// Reads the name as a text first, so that a mistake is found at the right place.
fn deserialize_provider<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Provider>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    name.map(|name| name.parse().map_err(D::Error::custom)).transpose()
}

fn check_key(key: &str, (): &()) -> garde::Result {
    let key = text::trim(key);
    match text::length(key) {
        ..MIN_KEY_LENGTH => Err(Reason::TooShort.with_limit(MIN_KEY_LENGTH)),
        MIN_KEY_LENGTH..=MAX_KEY_LENGTH if key.bytes().all(|byte| byte.is_ascii_graphic()) => Ok(()),
        MIN_KEY_LENGTH..=MAX_KEY_LENGTH => Err(Reason::InvalidFormat.into()),
        _ => Err(Reason::TooLong.with_limit(MAX_KEY_LENGTH)),
    }
}

fn check_model(model: &str, (): &()) -> garde::Result {
    if model.len() > MAX_MODEL_LENGTH {
        Err(Reason::TooLong.with_limit(MAX_MODEL_LENGTH))
    } else if MODEL.is_match(model) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

fn read_provider(name: &str) -> Result<Provider> {
    name.parse()
        .map_err(|_| RbmsError::from(Code::ValidationError).with_field("provider"))
}

async fn list_credentials(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Vec<Credential>>> {
    Ok(Success(rbms.ai.credentials(&account.id).await?))
}

async fn register(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(provider): RbmsPath<String>,
    request: Request,
) -> Result<Success<Credential>> {
    rbms.limits.count(Limit::AiCredential, &account.id)?;
    let provider = read_provider(&provider)?;
    let NewKey { api_key } = read_json(request).await?;
    Ok(Success(rbms.ai.register(&account.id, provider, text::trim(&api_key)).await?))
}

async fn choose_model(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(provider): RbmsPath<String>,
    request: Request,
) -> Result<Success<Credential>> {
    rbms.limits.count(Limit::AiSettingWrite, &account.id)?;
    let provider = read_provider(&provider)?;
    let ChosenModel { model } = read_json(request).await?;
    Ok(Success(rbms.ai.choose_model(&account.id, provider, &model).await?))
}

async fn forget(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, RbmsPath(provider): RbmsPath<String>) -> Result<StatusCode> {
    rbms.limits.count(Limit::AiSettingWrite, &account.id)?;
    rbms.ai.forget(&account.id, read_provider(&provider)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn check_again(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(provider): RbmsPath<String>,
) -> Result<Success<Credential>> {
    rbms.limits.count(Limit::AiCredential, &account.id)?;
    Ok(Success(rbms.ai.check_again(&account.id, read_provider(&provider)?).await?))
}

async fn list_models(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(provider): RbmsPath<String>,
) -> Result<Success<Vec<Model>>> {
    rbms.limits.count(Limit::AiModels, &account.id)?;
    Ok(Success(rbms.ai.models(&account.id, read_provider(&provider)?).await?))
}

async fn show_setting(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<UserSetting>> {
    Ok(Success(rbms.ai.user_setting(&account.id).await?))
}

async fn change_setting(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Success<UserSetting>> {
    rbms.limits.count(Limit::AiSettingWrite, &account.id)?;
    let input: NewSetting = read_json(request).await?;
    let setting = UserSetting {
        monthly_token_limit: input.monthly_token_limit,
        default_provider: input.default_provider,
        updated_at: None,
    };
    Ok(Success(rbms.ai.set_user_setting(&account.id, setting).await?))
}

async fn show_usage(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Summary>> {
    let limits = rbms.ai.limits(&account.id).await?;
    Ok(Success(rbms.ai.usage(&account.id, limits, Timestamp::now()).await?))
}

async fn show_limits(State(rbms): State<Rbms>, _: AdminSession) -> Result<Success<OperatorLimits>> {
    Ok(Success(rbms.ai.operator_limits().await?))
}

async fn change_limits(State(rbms): State<Rbms>, AdminSession(admin): AdminSession, request: Request) -> Result<Success<OperatorLimits>> {
    rbms.limits.count(Limit::AiSettingWrite, &admin.id)?;
    let input: NewLimits = read_json(request).await?;
    let limits = OperatorLimits {
        daily_calls: input.daily_calls,
        concurrent_runs: input.concurrent_runs,
        default_monthly_token_limit: input.default_monthly_token_limit,
        updated_at: None,
    };
    let account = rbms.account_of_admin(&admin).await?;
    let account_id = account.as_ref().map(|account| account.id.as_str());
    Ok(Success(rbms.ai.set_operator_limits(limits, account_id).await?))
}

#[cfg(test)]
mod tests;
