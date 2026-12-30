use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, header::AUTHORIZATION, request::Parts},
};

use crate::{
    AppState,
    error::{AppError, Result},
};

/// A device that authenticated with `X-Device-Key` and has quota left.
pub struct DeviceKey {
    /// Identifies the device in its log events.
    pub identity: String,
}

/// A request made by the scheduler with the secret for that.
pub struct Scheduler;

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
        let provided = bearer_token(&parts.headers).or_else(|| header(&parts.headers, "x-cron-secret"));
        if provided.is_some_and(|provided| state.jobs.is_scheduler(provided)) {
            Ok(Self)
        } else {
            Err(AppError::Unauthorized)
        }
    }
}

pub fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// The token that a request sends for itself. The scheme may be written in any case.
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers.get(AUTHORIZATION)?.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}
