use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// A failure that the installed applications read.
#[derive(Debug)]
pub struct Failure(pub AppError);

impl<E: Into<AppError>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        answer(self.0)
    }
}

/// Words a failure for the installed applications, which show the sentence as it is. They know no other failure than a missing
/// address when the method is wrong.
pub fn answer(error: AppError) -> Response {
    let error = match error {
        AppError::MethodNotAllowed => AppError::NotFound,
        error => error,
    };
    let (code, message) = match error {
        AppError::Unauthorized => ("UNAUTHORIZED", "Authentication is required."),
        AppError::NotFound => ("NOT_FOUND", "The requested resource was not found."),
        AppError::ValidationError(_) => ("VALIDATION_ERROR", "The request payload is invalid."),
        AppError::PayloadTooLarge => ("PAYLOAD_TOO_LARGE", "The request payload is too large."),
        AppError::RateLimitExceeded => ("RATE_LIMITED", "Too many requests. Please try again later."),
        AppError::ServiceNotConfigured => ("SERVICE_NOT_CONFIGURED", "This service is not configured on the server."),
        AppError::ServiceUnavailable(_) => ("SERVICE_UNAVAILABLE", "The service is temporarily unavailable."),
        AppError::InternalError(_) => ("INTERNAL_ERROR", "An unexpected error occurred."),
        _ => return error.into_response(),
    };
    error.answer_as(code, message)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::testing::read_failure;

    #[tokio::test]
    async fn answers_in_its_own_words() {
        for (error, expected) in [
            (AppError::Unauthorized, (401, "UNAUTHORIZED", "Authentication is required.")),
            (AppError::NotFound, (404, "NOT_FOUND", "The requested resource was not found.")),
            (
                AppError::invalid("on purpose"),
                (400, "VALIDATION_ERROR", "The request payload is invalid."),
            ),
            (
                AppError::PayloadTooLarge,
                (413, "PAYLOAD_TOO_LARGE", "The request payload is too large."),
            ),
            (
                AppError::RateLimitExceeded,
                (429, "RATE_LIMITED", "Too many requests. Please try again later."),
            ),
            (
                AppError::ServiceNotConfigured,
                (503, "SERVICE_NOT_CONFIGURED", "This service is not configured on the server."),
            ),
            (
                AppError::ServiceUnavailable(Duration::from_secs(1)),
                (503, "SERVICE_UNAVAILABLE", "The service is temporarily unavailable."),
            ),
            (
                AppError::InternalError("on purpose".into()),
                (500, "INTERNAL_ERROR", "An unexpected error occurred."),
            ),
            (
                AppError::MethodNotAllowed,
                (404, "NOT_FOUND", "The requested resource was not found."),
            ),
        ] {
            let (status, code, message) = read_failure(answer(error)).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }
}
