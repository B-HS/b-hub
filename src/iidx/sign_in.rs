//! What the client of better-auth on the pages is told when signing in fails.

use axum::{
    Json,
    http::{HeaderName, HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::error::IidxError;
use crate::error::ErrorReport;

/// The client reads this one instead of the usual header.
const WAIT_HEADER: HeaderName = HeaderName::from_static("x-retry-after");

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    #[error("Invalid origin")]
    InvalidOrigin,
    #[error("Missing or null Origin")]
    MissingOrNullOrigin,
    #[error("Content-Type \"{0}\" is not allowed. Allowed types: application/json")]
    UnsupportedMediaType(String),
    #[error("Invalid JSON in request body")]
    BadRequest,
    #[error("{0}")]
    ValidationError(String),
    #[error("Invalid email")]
    InvalidEmail,
    #[error("Password too short")]
    PasswordTooShort,
    #[error("Password too long")]
    PasswordTooLong,
    /// Nobody could find out who is signed in.
    #[error("the session could not be read")]
    Unavailable,
    #[error(transparent)]
    Other(#[from] IidxError),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after: Option<u64>,
}

impl SignInError {
    /// The status, the code and the sentence. Too many requests have no code and a failed server no sentence, as in the original.
    fn parts(&self) -> (StatusCode, Option<&'static str>, Option<String>) {
        let (status, code) = match self {
            Self::InvalidOrigin => (StatusCode::FORBIDDEN, "INVALID_ORIGIN"),
            Self::MissingOrNullOrigin => (StatusCode::FORBIDDEN, "MISSING_OR_NULL_ORIGIN"),
            Self::UnsupportedMediaType(_) => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "UNSUPPORTED_MEDIA_TYPE"),
            Self::BadRequest => (StatusCode::BAD_REQUEST, "BAD_REQUEST"),
            Self::ValidationError(_) => (StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            Self::InvalidEmail => (StatusCode::BAD_REQUEST, "INVALID_EMAIL"),
            Self::PasswordTooShort => (StatusCode::BAD_REQUEST, "PASSWORD_TOO_SHORT"),
            Self::PasswordTooLong => (StatusCode::BAD_REQUEST, "PASSWORD_TOO_LONG"),
            Self::Unavailable | Self::Other(IidxError::Other(_)) => {
                return (StatusCode::SERVICE_UNAVAILABLE, Some("SERVICE_UNAVAILABLE"), None);
            }
            Self::Other(error) => {
                let code = (!matches!(error, IidxError::RateLimited(_))).then_some(error.code());
                let message = match error {
                    IidxError::RateLimited(_) => "Too many requests. Please try again later.".to_owned(),
                    IidxError::InvalidEmailOrPassword => "Invalid email or password".to_owned(),
                    IidxError::UserAlreadyExistsUseAnotherEmail => "User already exists. Use another email.".to_owned(),
                    _ => error.to_string(),
                };
                return (error.status(), code, Some(message));
            }
        };
        (status, Some(code), Some(self.to_string()))
    }
}

impl IntoResponse for SignInError {
    fn into_response(self) -> Response {
        let (status, code, message) = self.parts();
        if let Self::Other(IidxError::Other(error)) = &self {
            tracing::error!(%error, "signing in failed");
        }
        let retry_after = match &self {
            Self::Other(error) => error.seconds_to_wait(),
            _ => None,
        };
        let body = Json(ErrorBody {
            message,
            code,
            // Only what has a code of its own is explained on the pages.
            retry_after: retry_after.filter(|_| code.is_some()),
        });
        let mut response = (status, body).into_response();
        if let Some(code) = code {
            let description = match &self {
                Self::Other(IidxError::Other(error)) => error.report().description,
                _ => self.to_string(),
            };
            response.extensions_mut().insert(ErrorReport { code, description });
        }
        if let Some(seconds) = retry_after {
            for name in [WAIT_HEADER, RETRY_AFTER] {
                response.headers_mut().insert(name, HeaderValue::from(seconds));
            }
        }
        response
    }
}
