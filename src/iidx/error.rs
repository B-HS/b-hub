use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// Words a failure for the site and its browser extension, which branch on the code.
pub fn answer(error: AppError) -> Response {
    let (code, message) = match error {
        AppError::RateLimitExceeded => ("RATE_LIMITED", "요청이 너무 많습니다. 잠시 후 다시 시도해 주세요."),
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
            (
                AppError::RateLimitExceeded,
                (429, "RATE_LIMITED", "요청이 너무 많습니다. 잠시 후 다시 시도해 주세요."),
            ),
            (AppError::NotFound, (404, "NOT_FOUND", "요청한 리소스를 찾을 수 없습니다")),
            (
                AppError::ServiceUnavailable(Duration::from_secs(1)),
                (503, "SERVICE_UNAVAILABLE", "지금은 사용할 수 없습니다. 잠시 후 다시 시도해 주세요"),
            ),
        ] {
            let (status, code, message) = read_failure(answer(error)).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }
}
