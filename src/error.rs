use std::error::Error;

use axum::{
    Extension, Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use strum::EnumProperty;

use crate::{auth::AuthError, storage::StorageError};

pub type Result<T, E = AppError> = std::result::Result<T, E>;

/// Every failure an endpoint can answer with. The variant name is the `error.code` clients branch on.
#[derive(Debug, thiserror::Error, strum::EnumProperty, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum AppError {
    #[error("요청 데이터가 유효하지 않습니다")]
    #[strum(props(status = 400))]
    ValidationError(String),
    #[error("인증이 필요합니다")]
    #[strum(props(status = 401))]
    Unauthorized,
    #[error("접근 권한이 없습니다")]
    #[strum(props(status = 403))]
    Forbidden,
    #[error("요청한 리소스를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    NotFound,
    #[error("허용되지 않는 메서드입니다")]
    #[strum(props(status = 405))]
    MethodNotAllowed,
    #[error("요청 본문이 허용 크기를 초과했습니다")]
    #[strum(props(status = 413))]
    PayloadTooLarge,
    #[error("요청 한도를 초과했습니다")]
    #[strum(props(status = 429))]
    RateLimitExceeded,

    #[error("게시글을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    BlogPostNotFound,
    #[error("다른 곳에서 글이 바뀌었습니다")]
    #[strum(props(status = 409))]
    BlogPostConflict,
    #[error("카테고리를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    BlogCategoryNotFound,
    #[error("댓글을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    BlogCommentNotFound,
    #[error("다른 곳에서 사이트 링크가 바뀌었습니다")]
    #[strum(props(status = 409))]
    BlogSiteLinkConflict,

    #[error("기상청 API 호출에 실패했습니다")]
    #[strum(props(status = 502))]
    WeatherKmaApiError(String),
    #[error("유효하지 않은 격자 좌표입니다")]
    #[strum(props(status = 400))]
    WeatherInvalidGrid,
    #[error("기상 데이터를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    WeatherDataNotFound,
    #[error("날씨 API 키가 유효하지 않습니다")]
    #[strum(props(status = 401))]
    WeatherKeyInvalid,
    #[error("날씨 API 일일 요청 한도를 초과했습니다")]
    #[strum(props(status = 429))]
    WeatherKeyRateLimit,

    #[error("metrics 토큰이 유효하지 않습니다")]
    #[strum(props(status = 401))]
    MetricsTokenInvalid,
    #[error("metrics 토큰의 권한이 부족합니다")]
    #[strum(props(status = 403))]
    MetricsTokenForbidden,
    #[error("metrics 토큰을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MetricsTokenNotFound,
    #[error("metrics 토큰의 일일 전송 한도를 초과했습니다")]
    #[strum(props(status = 429))]
    MetricsTokenRateLimit,
    #[error("metrics payload 크기가 허용 한도를 초과했습니다")]
    #[strum(props(status = 413))]
    MetricsPayloadTooLarge,
    #[error("metrics 배치 크기가 허용 한도를 초과했습니다")]
    #[strum(props(status = 413))]
    MetricsBatchTooLarge,
    #[error("metrics 디바이스를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MetricsDeviceNotFound,

    #[error("AI 프로바이더 연결을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    AiProviderNotFound,
    #[error("AI 프로바이더 자격증명이 유효하지 않습니다")]
    #[strum(props(status = 401))]
    AiCredentialsInvalid(String),
    #[error("AI 프로바이더 재인증이 필요합니다. 자격증명을 다시 등록해주세요")]
    #[strum(props(status = 401))]
    AiReauthRequired(String),
    #[error("AI OAuth 토큰 갱신에 실패했습니다")]
    #[strum(props(status = 502))]
    AiTokenRefreshFailed(String),
    #[error("AI 모델 목록 조회에 실패했습니다")]
    #[strum(props(status = 502))]
    AiModelFetchFailed(String),
    #[error("AI 세션을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    AiSessionNotFound,
    #[error("AI 프롬프트를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    AiPromptNotFound,
    #[error("AI 첨부파일을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    AiAttachmentNotFound,
    #[error("AI 첨부파일 크기가 제한을 초과했습니다")]
    #[strum(props(status = 413))]
    AiAttachmentTooLarge,
    #[error("허용되지 않는 AI 첨부파일 형식입니다")]
    #[strum(props(status = 422))]
    AiAttachmentInvalidType,
    #[error("AI 응답 생성에 실패했습니다")]
    #[strum(props(status = 502))]
    AiCompletionFailed(String),

    #[error("Spotify 계정을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    SpotifyAccountNotFound,
    #[error("Spotify API 호출에 실패했습니다")]
    #[strum(props(status = 502))]
    SpotifyApiError(String),
    #[error("Spotify API 키가 유효하지 않습니다")]
    #[strum(props(status = 401))]
    SpotifyKeyInvalid,
    #[error("Spotify 위젯 토큰을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    SpotifyWidgetTokenNotFound,
    #[error("Spotify 위젯 토큰이 비활성화되었습니다")]
    #[strum(props(status = 403))]
    SpotifyWidgetTokenInactive,

    #[error("캘린더 이벤트를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    CalendarEventNotFound,
    #[error("캘린더 구독을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    CalendarSubscriptionNotFound,
    #[error("ICS 데이터 파싱에 실패했습니다")]
    #[strum(props(status = 422))]
    CalendarIcsParseFailed,
    #[error("ICS 데이터가 크기 제한을 초과했습니다")]
    #[strum(props(status = 413))]
    CalendarIcsTooLarge,
    #[error("캘린더 그룹을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    CalendarGroupNotFound,
    #[error("이벤트가 있는 그룹은 삭제할 수 없습니다")]
    #[strum(props(status = 409))]
    CalendarGroupHasEvents,
    #[error("유효하지 않은 날짜 범위입니다")]
    #[strum(props(status = 400))]
    CalendarInvalidDateRange,

    #[error("파일을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    DriveAssetNotFound,
    #[error("파일 크기가 제한을 초과했습니다")]
    #[strum(props(status = 413))]
    DriveFileTooLarge,
    #[error("허용되지 않는 파일 형식입니다")]
    #[strum(props(status = 422))]
    DriveInvalidMimeType,
    #[error("동일한 파일이 이미 존재합니다")]
    #[strum(props(status = 409))]
    DriveDuplicateFile,
    #[error("저장 공간 한도를 초과했습니다")]
    #[strum(props(status = 413))]
    DriveQuotaExceeded,
    #[error("폴더를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    DriveFolderNotFound,
    #[error("순환 참조가 발생하는 이동입니다")]
    #[strum(props(status = 400))]
    DriveFolderCircularRef,
    #[error("같은 위치에 동일한 이름의 폴더가 존재합니다")]
    #[strum(props(status = 409))]
    DriveFolderNameDuplicate,
    #[error("Google Drive 파일 업로드에 실패했습니다")]
    #[strum(props(status = 500))]
    DriveL3UploadFailed,
    #[error("Google Drive 파일 다운로드에 실패했습니다")]
    #[strum(props(status = 502))]
    DriveL3DownloadFailed,
    #[error("모든 스토리지 계층에서 파일을 가져올 수 없습니다")]
    #[strum(props(status = 500))]
    DriveAllTiersFailed,
    #[error("업로드 이벤트 처리에 실패했습니다")]
    #[strum(props(status = 500))]
    DriveUploadEventFailed,

    #[error("메일 계정을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailAccountNotFound,
    #[error("메일 계정 등록 한도를 초과했습니다")]
    #[strum(props(status = 400))]
    MailAccountLimitExceeded,
    #[error("이미 연결된 메일 계정입니다")]
    #[strum(props(status = 409))]
    MailAccountAlreadyExists,
    #[error("메일 계정 인증 정보가 유효하지 않습니다")]
    #[strum(props(status = 401))]
    MailCredentialsInvalid,
    #[error("OAuth 계정 소유권이 일치하지 않습니다")]
    #[strum(props(status = 500))]
    MailOauthAccountMismatch,
    #[error("메일 폴더를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailFolderNotFound,
    #[error("메일 메시지를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailMessageNotFound,
    #[error("첨부 파일을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailAttachmentNotFound,
    #[error("첨부 파일을 내려받지 못했습니다")]
    #[strum(props(status = 502))]
    MailAttachmentDownloadFailed(String),
    #[error("메일 서버 연결에 실패했습니다")]
    #[strum(props(status = 502))]
    MailProviderError(String),
    #[error("메일 발송에 실패했습니다")]
    #[strum(props(status = 502))]
    MailSendFailed(String),
    #[error("파일 크기가 제한을 초과했습니다")]
    #[strum(props(status = 413))]
    MailUploadTooLarge,
    #[error("허용되지 않는 파일 형식입니다")]
    #[strum(props(status = 422))]
    MailUploadInvalidType,
    #[error("보안상 허용되지 않는 파일 확장자입니다")]
    #[strum(props(status = 422))]
    MailUploadBlockedExtension,
    #[error("업로드된 파일을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailUploadNotFound,

    #[error("이미지 생성에 실패했습니다")]
    #[strum(props(status = 500))]
    ImageGenerateFailed,

    #[error("이력서를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    ResumeNotFound,

    #[error("기사를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    TrenderArticleNotFound,
    #[error("리포트를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    TrenderReportNotFound,
    #[error("등록되지 않은 수집 대상입니다")]
    #[strum(props(status = 404))]
    TrenderProviderNotFound,
    #[error("수집 요청의 서명이 유효하지 않습니다")]
    #[strum(props(status = 401))]
    TrenderSignatureInvalid,
    #[error("수집 배치 크기가 허용 한도를 초과했습니다")]
    #[strum(props(status = 413))]
    TrenderBatchTooLarge,

    #[error("로그 이벤트를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    LogEventNotFound,
    #[error("로그 배치 크기가 허용 한도를 초과했습니다")]
    #[strum(props(status = 413))]
    LogBatchTooLarge,
    #[error("디바이스 인증 키가 유효하지 않습니다")]
    #[strum(props(status = 401))]
    LogDeviceKeyInvalid,
    #[error("디바이스 로그 전송 한도를 초과했습니다")]
    #[strum(props(status = 429))]
    LogDeviceKeyRateLimit,

    #[error("서비스가 구성되지 않았습니다")]
    #[strum(props(status = 503))]
    ServiceNotConfigured,
    #[error("서버 내부 오류가 발생했습니다")]
    #[strum(props(status = 500))]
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
        self.get_int("status")
            .and_then(|status| StatusCode::from_u16(status.try_into().ok()?).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// The code that clients branch on.
    pub fn code(&self) -> &'static str {
        self.into()
    }

    pub fn report(&self) -> ErrorReport {
        let description = match self {
            Self::ValidationError(reason)
            | Self::WeatherKmaApiError(reason)
            | Self::SpotifyApiError(reason)
            | Self::AiCredentialsInvalid(reason)
            | Self::AiReauthRequired(reason)
            | Self::AiTokenRefreshFailed(reason)
            | Self::AiModelFetchFailed(reason)
            | Self::AiCompletionFailed(reason)
            | Self::MailAttachmentDownloadFailed(reason)
            | Self::MailProviderError(reason)
            | Self::MailSendFailed(reason) => format!("{self} ({reason})"),
            Self::InternalError(source) => source.to_string(),
            _ => self.to_string(),
        };
        ErrorReport {
            code: self.code(),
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
