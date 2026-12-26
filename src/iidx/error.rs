use std::error::Error;

use axum::{
    Extension, Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::error::{AppError, ErrorReport};

/// A failure that the site and its browser extension know by its code.
#[derive(Debug, thiserror::Error)]
pub enum IidxError {
    #[error("곡 목록을 불러오지 못했습니다.")]
    CatalogUnavailable(#[source] sqlx::Error),
}

impl IidxError {
    const fn code(&self) -> &'static str {
        match self {
            Self::CatalogUnavailable(_) => "CATALOG_UNAVAILABLE",
        }
    }

    const fn status(&self) -> StatusCode {
        match self {
            Self::CatalogUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

impl IntoResponse for IidxError {
    fn into_response(self) -> Response {
        let (status, code, message) = (self.status(), self.code(), self.to_string());
        let mut description = message.clone();
        if let Some(cause) = self.source() {
            tracing::error!(error = cause, code, "a request to the application failed");
            description = cause.to_string();
        }
        let body = json!({ "success": false, "error": { "code": code, "message": message } });
        (status, Extension(ErrorReport { code, description }), Json(body)).into_response()
    }
}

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
    async fn tells_the_cause_only_to_the_log() {
        let response = IidxError::CatalogUnavailable(sqlx::Error::PoolTimedOut).into_response();
        let report = response.extensions().get::<ErrorReport>().unwrap();
        assert_eq!(report.code, "CATALOG_UNAVAILABLE");
        assert_eq!(report.description, sqlx::Error::PoolTimedOut.to_string());
        let expected = (503, "CATALOG_UNAVAILABLE".to_owned(), "곡 목록을 불러오지 못했습니다.".to_owned());
        assert_eq!(read_failure(response).await, expected);
    }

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
