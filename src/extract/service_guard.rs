use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, header::AUTHORIZATION, request::Parts},
};

use crate::{
    AppState,
    error::{AppError, Result},
    token,
};

/// A device that authenticated with `X-Device-Key` and has quota left.
pub struct DeviceKey {
    /// Identifies the device in its log events.
    pub identity: String,
}

/// A request made by the scheduler with the secret for that.
pub struct Scheduler;

/// A request to an address that scheduled jobs had before. It may still come with the secret of the upload server.
pub struct PreviousScheduler;

/// A request made by the upload server with the shared secret.
pub struct FromUploadServer;

impl FromRequestParts<AppState> for DeviceKey {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let key = header(&parts.headers, "x-device-key").ok_or(AppError::LogDeviceKeyInvalid)?;
        let identity = state.logs.authenticate_device(key).await?;
        Ok(Self { identity })
    }
}

impl FromRequestParts<AppState> for Scheduler {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        match scheduler_secret(parts) {
            Some(provided) if state.jobs.is_scheduler(provided) => Ok(Self),
            _ => Err(AppError::Unauthorized),
        }
    }
}

impl FromRequestParts<AppState> for PreviousScheduler {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let expected = state.upload_server.secret.as_deref();
        let is_known =
            |provided| state.jobs.is_scheduler(provided) || expected.is_some_and(|expected| token::is_same_secret(provided, expected));
        match scheduler_secret(parts) {
            Some(provided) if is_known(provided) => Ok(Self),
            _ => Err(AppError::Unauthorized),
        }
    }
}

fn scheduler_secret(parts: &Parts) -> Option<&str> {
    bearer_token(&parts.headers).or_else(|| header(&parts.headers, "x-cron-secret"))
}

impl FromRequestParts<AppState> for FromUploadServer {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let expected = state.upload_server.secret.as_deref().ok_or(AppError::ServiceNotConfigured)?;
        let provided = bearer_token(&parts.headers).or_else(|| header(&parts.headers, "x-upload-server-secret"));
        if provided.is_some_and(|provided| token::is_same_secret(provided, expected)) {
            Ok(Self)
        } else {
            Err(AppError::Unauthorized)
        }
    }
}

pub fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}
