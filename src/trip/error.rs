use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// Words a failure for the site, which translates the sentence by its key.
pub fn answer(error: AppError) -> Response {
    let (code, message) = match error {
        AppError::Unauthorized => ("UNAUTHORIZED", "error.unauthorized"),
        AppError::Forbidden => ("FORBIDDEN", "error.forbidden"),
        AppError::NotFound => ("NOT_FOUND", "error.notFound"),
        AppError::MethodNotAllowed => ("METHOD_NOT_ALLOWED", "error.notFound"),
        AppError::ValidationError(_) => ("VALIDATION_ERROR", "error.invalidInput"),
        AppError::PayloadTooLarge => ("PAYLOAD_TOO_LARGE", "error.requestTooLarge"),
        AppError::RateLimitExceeded => ("RATE_LIMITED", "error.rateLimited"),
        AppError::ServiceNotConfigured => ("SERVICE_NOT_CONFIGURED", "error.internal"),
        AppError::ServiceUnavailable(_) => ("SERVICE_UNAVAILABLE", "error.internal"),
        AppError::InternalError(_) => ("INTERNAL_ERROR", "error.internal"),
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
            (AppError::Unauthorized, (401, "UNAUTHORIZED", "error.unauthorized")),
            (AppError::Forbidden, (403, "FORBIDDEN", "error.forbidden")),
            (AppError::NotFound, (404, "NOT_FOUND", "error.notFound")),
            (AppError::MethodNotAllowed, (405, "METHOD_NOT_ALLOWED", "error.notFound")),
            (AppError::invalid("on purpose"), (400, "VALIDATION_ERROR", "error.invalidInput")),
            (AppError::PayloadTooLarge, (413, "PAYLOAD_TOO_LARGE", "error.requestTooLarge")),
            (AppError::RateLimitExceeded, (429, "RATE_LIMITED", "error.rateLimited")),
            (AppError::ServiceNotConfigured, (503, "SERVICE_NOT_CONFIGURED", "error.internal")),
            (
                AppError::ServiceUnavailable(Duration::from_secs(1)),
                (503, "SERVICE_UNAVAILABLE", "error.internal"),
            ),
            (
                AppError::InternalError("on purpose".into()),
                (500, "INTERNAL_ERROR", "error.internal"),
            ),
        ] {
            let (status, code, message) = read_failure(answer(error)).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }
}
