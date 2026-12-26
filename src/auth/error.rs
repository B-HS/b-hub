use std::{
    borrow::Cow,
    fmt::{self, Display, Formatter},
};

use axum::{
    Json,
    http::{StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// The refusal of a request, with the code that clients of better-auth know it by.
#[derive(Debug)]
pub struct Refusal {
    status: StatusCode,
    code: &'static str,
    message: Cow<'static, str>,
}

impl Refusal {
    pub const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message: Cow::Borrowed(message),
        }
    }

    pub fn unsupported_provider(provider: &str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "PROVIDER_NOT_SUPPORTED",
            message: format!("Provider {provider} is not supported.").into(),
        }
    }
}

impl Display for Refusal {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl From<Refusal> for AuthError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("the authentication database failed")]
    Database(#[from] sqlx::Error),
    #[error("Unauthorized")]
    Unauthorized,
    #[error("Session is not fresh")]
    SessionNotFresh,
    #[error("Invalid origin")]
    InvalidOrigin,
    #[error("Missing or null Origin")]
    MissingOrigin,
    #[error("Invalid {0}")]
    InvalidRedirect(&'static str),
    #[error("Provider not found")]
    ProviderNotFound,
    #[error("{0}")]
    InvalidInput(String),
    #[error("Email can not be updated")]
    EmailNotUpdatable,
    #[error("{0} is not allowed to be set")]
    FieldNotAllowed(String),
    #[error("Account not found")]
    AccountNotFound,
    #[error("You can't unlink your last account")]
    LastAccount,
    #[error("{0}")]
    Refused(Refusal),
    #[error("Too many requests. Please try again later.")]
    TooManyRequests { retry_after_seconds: u64 },
}

#[derive(Serialize)]
struct ErrorBody {
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

impl AuthError {
    /// Writes down what nobody who asked can be told.
    pub fn log(&self) {
        if let Self::Database(error) = self {
            tracing::error!(%error, "the authentication database failed");
        }
    }

    fn parts(&self) -> (StatusCode, Option<&'static str>) {
        match self {
            Self::Database(_) => (StatusCode::INTERNAL_SERVER_ERROR, None),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, Some("UNAUTHORIZED")),
            Self::SessionNotFresh => (StatusCode::FORBIDDEN, Some("SESSION_NOT_FRESH")),
            Self::InvalidOrigin => (StatusCode::FORBIDDEN, Some("INVALID_ORIGIN")),
            Self::MissingOrigin => (StatusCode::FORBIDDEN, Some("MISSING_OR_NULL_ORIGIN")),
            Self::InvalidRedirect(field) => {
                let code = match *field {
                    "errorCallbackURL" => "INVALID_ERROR_CALLBACK_URL",
                    "newUserCallbackURL" => "INVALID_NEW_USER_CALLBACK_URL",
                    _ => "INVALID_CALLBACK_URL",
                };
                (StatusCode::FORBIDDEN, Some(code))
            }
            Self::ProviderNotFound => (StatusCode::NOT_FOUND, Some("PROVIDER_NOT_FOUND")),
            Self::InvalidInput(_) => (StatusCode::BAD_REQUEST, Some("VALIDATION_ERROR")),
            Self::EmailNotUpdatable => (StatusCode::BAD_REQUEST, Some("EMAIL_CAN_NOT_BE_UPDATED")),
            Self::FieldNotAllowed(_) => (StatusCode::BAD_REQUEST, Some("FIELD_NOT_ALLOWED")),
            Self::AccountNotFound => (StatusCode::BAD_REQUEST, Some("ACCOUNT_NOT_FOUND")),
            Self::LastAccount => (StatusCode::BAD_REQUEST, Some("FAILED_TO_UNLINK_LAST_ACCOUNT")),
            Self::Refused(refusal) => (refusal.status, Some(refusal.code)),
            Self::TooManyRequests { .. } => (StatusCode::TOO_MANY_REQUESTS, None),
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        self.log();
        let (status, code) = self.parts();
        let body = Json(ErrorBody {
            message: self.to_string(),
            code,
        });
        match self {
            Self::TooManyRequests { retry_after_seconds } => {
                let seconds = retry_after_seconds.to_string();
                (status, [("x-retry-after", seconds.clone()), (RETRY_AFTER.as_str(), seconds)], body).into_response()
            }
            _ => (status, body).into_response(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_when_to_try_again() {
        let response = AuthError::TooManyRequests { retry_after_seconds: 7 }.into_response();
        for name in ["x-retry-after", "retry-after"] {
            assert_eq!(response.headers()[name], "7", "{name}");
        }
        assert!(!AuthError::Unauthorized.into_response().headers().contains_key(RETRY_AFTER));
    }
}
