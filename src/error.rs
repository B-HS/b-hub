use std::error::Error;

use axum::{
    Extension, Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use better_auth_port::AuthError;
use serde::Serialize;

use crate::storage::StorageError;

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
    #[error("요청 본문이 허용 크기를 초과했습니다")]
    PayloadTooLarge,
    #[error("요청 한도를 초과했습니다")]
    RateLimitExceeded,

    #[error("기상청 API 호출에 실패했습니다")]
    WeatherKmaApiError(String),
    #[error("유효하지 않은 격자 좌표입니다")]
    WeatherInvalidGrid,
    #[error("기상 데이터를 찾을 수 없습니다")]
    WeatherDataNotFound,
    #[error("날씨 API 키가 유효하지 않습니다")]
    WeatherKeyInvalid,
    #[error("날씨 API 일일 요청 한도를 초과했습니다")]
    WeatherKeyRateLimit,

    #[error("metrics 토큰이 유효하지 않습니다")]
    MetricsTokenInvalid,
    #[error("metrics 토큰의 권한이 부족합니다")]
    MetricsTokenForbidden,
    #[error("metrics 토큰을 찾을 수 없습니다")]
    MetricsTokenNotFound,
    #[error("metrics 토큰의 일일 전송 한도를 초과했습니다")]
    MetricsTokenRateLimit,
    #[error("metrics payload 크기가 허용 한도를 초과했습니다")]
    MetricsPayloadTooLarge,
    #[error("metrics 배치 크기가 허용 한도를 초과했습니다")]
    MetricsBatchTooLarge,
    #[error("metrics 디바이스를 찾을 수 없습니다")]
    MetricsDeviceNotFound,

    #[error("이력서를 찾을 수 없습니다")]
    ResumeNotFound,

    #[error("로그 이벤트를 찾을 수 없습니다")]
    LogEventNotFound,
    #[error("로그 배치 크기가 허용 한도를 초과했습니다")]
    LogBatchTooLarge,
    #[error("디바이스 인증 키가 유효하지 않습니다")]
    LogDeviceKeyInvalid,
    #[error("디바이스 로그 전송 한도를 초과했습니다")]
    LogDeviceKeyRateLimit,

    #[error("서비스가 구성되지 않았습니다")]
    ServiceNotConfigured,
    #[error("서버 내부 오류가 발생했습니다")]
    InternalError(#[source] Box<dyn Error + Send + Sync>),
}

/// What the log keeps about a failed request. It never reaches the client.
#[derive(Clone, Debug)]
pub struct ErrorReport {
    pub code: &'static str,
    pub description: String,
}

impl ErrorReport {
    /// Describes a failure that did not come from an [`AppError`], such as those of the authentication endpoints.
    pub fn for_status(status: StatusCode) -> Self {
        let error = match status {
            StatusCode::UNAUTHORIZED => AppError::Unauthorized,
            StatusCode::FORBIDDEN => AppError::Forbidden,
            StatusCode::NOT_FOUND => AppError::NotFound,
            StatusCode::METHOD_NOT_ALLOWED => AppError::MethodNotAllowed,
            StatusCode::TOO_MANY_REQUESTS => AppError::RateLimitExceeded,
            _ if status.is_client_error() => {
                let code = (&AppError::ValidationError(String::new())).into();
                let description = AppError::ValidationError(String::new()).to_string();
                return Self { code, description };
            }
            _ => AppError::InternalError(format!("HTTP {status}").into()),
        };
        error.report()
    }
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
            Self::ValidationError(_) | Self::WeatherInvalidGrid => StatusCode::BAD_REQUEST,
            Self::Unauthorized | Self::LogDeviceKeyInvalid | Self::WeatherKeyInvalid | Self::MetricsTokenInvalid => {
                StatusCode::UNAUTHORIZED
            }
            Self::Forbidden | Self::MetricsTokenForbidden => StatusCode::FORBIDDEN,
            Self::NotFound
            | Self::ResumeNotFound
            | Self::LogEventNotFound
            | Self::WeatherDataNotFound
            | Self::MetricsTokenNotFound
            | Self::MetricsDeviceNotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::PayloadTooLarge | Self::LogBatchTooLarge | Self::MetricsPayloadTooLarge | Self::MetricsBatchTooLarge => {
                StatusCode::PAYLOAD_TOO_LARGE
            }
            Self::RateLimitExceeded | Self::LogDeviceKeyRateLimit | Self::WeatherKeyRateLimit | Self::MetricsTokenRateLimit => {
                StatusCode::TOO_MANY_REQUESTS
            }
            Self::InternalError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::WeatherKmaApiError(_) => StatusCode::BAD_GATEWAY,
            Self::ServiceNotConfigured => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    fn report(&self) -> ErrorReport {
        let description = match self {
            Self::ValidationError(reason) | Self::WeatherKmaApiError(reason) => format!("{self} ({reason})"),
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

/// Failures of the infrastructure are never the client's fault, so all of them become internal errors.
macro_rules! internal {
    ($($error:ty),+ $(,)?) => {
        $(impl From<$error> for AppError {
            fn from(error: $error) -> Self {
                Self::InternalError(error.into())
            }
        })+
    };
}

internal!(
    AuthError,
    StorageError,
    mongodb::error::Error,
    serde_json::Error,
    sqlx::Error,
    std::io::Error
);
