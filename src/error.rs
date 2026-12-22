use std::error::Error;

use axum::{
    Extension, Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use better_auth_port::AuthError;
use serde::Serialize;

pub type Result<T, E = AppError> = std::result::Result<T, E>;

/// Every failure an endpoint can answer with. The variant name is the `error.code` clients branch on.
#[derive(Debug, thiserror::Error, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum AppError {
    #[error("요청 데이터가 유효하지 않습니다")]
    ValidationError(String),
    #[error("인증이 필요합니다")]
    Unauthorized,
    #[error("접근 권한이 없습니다")]
    Forbidden,
    #[error("요청한 리소스를 찾을 수 없습니다")]
    NotFound,
    #[error("허용되지 않는 메서드입니다")]
    MethodNotAllowed,
    #[error("서버 내부 오류가 발생했습니다")]
    InternalError(#[source] Box<dyn Error + Send + Sync>),
}

/// What the log keeps about a failed request. It never reaches the client.
#[derive(Clone, Debug)]
pub struct ErrorReport {
    pub code: &'static str,
    pub description: String,
}

#[derive(Serialize)]
struct ErrorBody {
    success: bool,
    error: ErrorDetail,
}

#[derive(Serialize)]
struct ErrorDetail {
    code: &'static str,
    message: String,
}

impl AppError {
    fn status(&self) -> StatusCode {
        match self {
            Self::ValidationError(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn report(&self) -> ErrorReport {
        let description = match self {
            Self::ValidationError(reason) => format!("{self} ({reason})"),
            Self::InternalError(source) => source.to_string(),
            _ => self.to_string(),
        };
        ErrorReport {
            code: self.into(),
            description,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if let Self::InternalError(source) = &self {
            tracing::error!(error = source.as_ref() as &dyn Error, "unhandled error");
        }
        let report = self.report();
        let body = ErrorBody {
            success: false,
            error: ErrorDetail {
                code: report.code,
                message: self.to_string(),
            },
        };
        (self.status(), Extension(report), Json(body)).into_response()
    }
}

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        Self::InternalError(error.into())
    }
}

impl From<AuthError> for AppError {
    fn from(error: AuthError) -> Self {
        Self::InternalError(error.into())
    }
}
