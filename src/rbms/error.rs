use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// Words a failure for the game, which shows the sentence and only keeps records to send again after a failure of the server.
pub fn answer(error: AppError) -> Response {
    let (code, message) = match error {
        AppError::Unauthorized => ("UNAUTHORIZED", "인증이 필요합니다."),
        AppError::Forbidden => ("FORBIDDEN", "권한이 없습니다."),
        AppError::NotFound => ("NOT_FOUND", "요청한 리소스를 찾을 수 없습니다."),
        AppError::MethodNotAllowed => ("METHOD_NOT_ALLOWED", "허용되지 않는 메서드입니다."),
        AppError::ValidationError(_) => ("VALIDATION_ERROR", "요청 형식이 올바르지 않습니다."),
        AppError::PayloadTooLarge => ("IR_PAYLOAD_TOO_LARGE", "요청 본문이 허용 크기를 초과했습니다."),
        AppError::RateLimitExceeded => ("RATE_LIMITED", "요청이 너무 많습니다. 잠시 후 다시 시도해 주세요."),
        AppError::ServiceNotConfigured => ("SERVICE_NOT_CONFIGURED", "해당 기능이 서버에 구성되어 있지 않습니다."),
        AppError::ServiceUnavailable(_) => ("SERVICE_UNAVAILABLE", "서버를 점검하고 있습니다. 잠시 후 다시 시도해 주세요."),
        AppError::InternalError(_) => ("INTERNAL_ERROR", "서버 내부 오류가 발생했습니다."),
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
            (AppError::Unauthorized, (401, "UNAUTHORIZED", "인증이 필요합니다.")),
            (AppError::Forbidden, (403, "FORBIDDEN", "권한이 없습니다.")),
            (AppError::NotFound, (404, "NOT_FOUND", "요청한 리소스를 찾을 수 없습니다.")),
            (
                AppError::MethodNotAllowed,
                (405, "METHOD_NOT_ALLOWED", "허용되지 않는 메서드입니다."),
            ),
            (
                AppError::invalid("on purpose"),
                (400, "VALIDATION_ERROR", "요청 형식이 올바르지 않습니다."),
            ),
            (
                AppError::PayloadTooLarge,
                (413, "IR_PAYLOAD_TOO_LARGE", "요청 본문이 허용 크기를 초과했습니다."),
            ),
            (
                AppError::RateLimitExceeded,
                (429, "RATE_LIMITED", "요청이 너무 많습니다. 잠시 후 다시 시도해 주세요."),
            ),
            (
                AppError::ServiceNotConfigured,
                (503, "SERVICE_NOT_CONFIGURED", "해당 기능이 서버에 구성되어 있지 않습니다."),
            ),
            (
                AppError::ServiceUnavailable(Duration::from_secs(1)),
                (503, "SERVICE_UNAVAILABLE", "서버를 점검하고 있습니다. 잠시 후 다시 시도해 주세요."),
            ),
            (
                AppError::InternalError("on purpose".into()),
                (500, "INTERNAL_ERROR", "서버 내부 오류가 발생했습니다."),
            ),
        ] {
            let (status, code, message) = read_failure(answer(error)).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }
}
