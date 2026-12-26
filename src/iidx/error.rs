use std::{error::Error, sync::Arc};

use axum::{
    Extension, Json,
    http::{HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde_json::json;
use strum::{EnumProperty, IntoStaticStr};

use super::catalog::SyncError;
use crate::{
    error::{AppError, ErrorReport},
    heavy::Busy,
};

pub type Result<T, E = IidxError> = std::result::Result<T, E>;
type Cause = Box<dyn Error + Send + Sync>;

/// A failure that the site and its browser extension know by its code, which is the name of the variant unless it says otherwise.
#[derive(Debug, thiserror::Error, EnumProperty, IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum IidxError {
    #[error("곡 목록을 불러오지 못했습니다.")]
    #[strum(props(status = 503))]
    CatalogUnavailable(#[source] sqlx::Error),
    #[error("곡 목록 동기화를 완료하지 못했습니다.")]
    #[strum(props(status = 503))]
    SyncFailed(#[source] Arc<SyncError>),
    #[error("원본 동기화는 잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    SyncCooldown,
    /// Nobody could find out who is signed in.
    #[error("인증 서비스를 사용할 수 없습니다.")]
    #[strum(props(status = 503))]
    AuthUnavailable(#[source] Cause),
    #[error("프로필을 불러오지 못했습니다.")]
    #[strum(props(status = 503))]
    ProfileUnavailable(#[source] Option<Cause>),
    #[error("사용자 목록을 불러오지 못했습니다.")]
    #[strum(props(status = 503))]
    UsersUnavailable(#[source] Cause),
    #[error("표시 설정을 사용할 수 없습니다.")]
    #[strum(props(status = 503))]
    PreferencesUnavailable(#[source] Cause),
    #[error("파일 저장소를 사용할 수 없습니다.")]
    #[strum(props(status = 503))]
    FileStorageUnavailable(#[source] Option<Cause>),

    #[error("허용되지 않은 출처의 요청입니다.")]
    #[strum(props(status = 403))]
    OriginNotAllowed,
    #[error("로그인 후 이용해 주세요.")]
    #[strum(props(status = 401))]
    AuthRequired,
    #[error("관리자만 할 수 있습니다.")]
    #[strum(props(status = 403))]
    AdminRequired,
    #[error("다른 계정으로 로그인되어 있어 저장하지 않았습니다.")]
    #[strum(props(status = 409))]
    ViewerChanged,
    #[error("다른 사용자로 보는 동안에는 바꿀 수 없습니다.")]
    #[strum(props(status = 403))]
    Impersonating,

    #[error("JSON 형식으로 요청해 주세요.")]
    #[strum(props(status = 415))]
    UnsupportedMediaType,
    #[error("요청 본문이 너무 큽니다.")]
    #[strum(props(status = 413))]
    PayloadTooLarge,
    #[error("요청 본문을 JSON으로 읽을 수 없습니다.")]
    #[strum(props(status = 400))]
    MalformedJson,
    #[error("입력값이 올바르지 않습니다.")]
    #[strum(props(status = 400))]
    InvalidInput,

    #[error("현재 기록할 수 없는 차트입니다.")]
    #[strum(props(status = 400))]
    ChartUnavailable,
    #[error("SP 기록만 가져올 수 있습니다.")]
    #[strum(props(status = 400))]
    UnsupportedStyle,
    #[error("잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    ImportCooldown,

    /// The same answer for profiles that are not public.
    #[error("프로필을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    ProfileNotFound,
    #[error("이미 사용 중인 핸들입니다.")]
    #[strum(props(status = 409))]
    HandleTaken,
    #[error("프로필 사진으로 사용할 수 없는 파일입니다.")]
    #[strum(props(status = 400))]
    InvalidAvatar,
    #[error("자기 자신은 팔로우할 수 없습니다.")]
    #[strum(props(status = 400))]
    CannotFollowSelf,
    #[error("사용자를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    UserNotFound,
    #[error("핸들 형식이 올바르지 않습니다.")]
    #[strum(serialize = "VALIDATION_ERROR", props(status = 400))]
    InvalidHandle,
    #[error("자기 자신은 차단할 수 없습니다.")]
    #[strum(serialize = "VALIDATION_ERROR", props(status = 400))]
    CannotBlockSelf,
    #[error("페이지 번호를 확인해 주세요.")]
    #[strum(serialize = "VALIDATION_ERROR", props(status = 400))]
    InvalidPage,

    #[error("파일을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    FileNotFound,
    #[error("파일과 용도를 올바르게 보내 주세요.")]
    #[strum(serialize = "VALIDATION_ERROR", props(status = 400))]
    InvalidUpload,
    #[error("multipart/form-data 형식으로 요청해 주세요.")]
    #[strum(serialize = "UNSUPPORTED_MEDIA_TYPE", props(status = 415))]
    UploadIsNoForm,
    #[error("파일 크기가 너무 큽니다.")]
    #[strum(serialize = "PAYLOAD_TOO_LARGE", props(status = 413))]
    FileTooLarge,
    #[error("지원하지 않는 이미지 형식입니다.")]
    #[strum(serialize = "UNSUPPORTED_MEDIA_TYPE", props(status = 415))]
    UnsupportedPicture,
    #[error("업로드가 너무 잦습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(serialize = "RATE_LIMITED", props(status = 429))]
    TooManyUploads,

    /// The board has another code than the rest for input that breaks a rule.
    #[error("입력값이 올바르지 않습니다.")]
    #[strum(serialize = "VALIDATION_ERROR", props(status = 400))]
    InvalidPost,
    #[error("본문 형식이 올바르지 않습니다.")]
    #[strum(props(status = 400))]
    InvalidContent,
    #[error("이 작업을 수행할 권한이 없습니다.")]
    #[strum(props(status = 403))]
    Forbidden,
    #[error("작성이 너무 잦습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(serialize = "RATE_LIMITED", props(status = 429))]
    TooManyPosts,
    #[error("게시글을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    PostNotFound,
    #[error("댓글을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    CommentNotFound,

    /// Only somebody who came through the hub can do this.
    #[error("GitHub 나 Google 로 로그인해 주세요.")]
    #[strum(props(status = 403))]
    HubSessionRequired,
    #[error("다시 로그인한 뒤에 할 수 있습니다.")]
    #[strum(props(status = 403))]
    SessionNotFresh,
    #[error("이메일 또는 비밀번호가 올바르지 않습니다.")]
    #[strum(props(status = 401))]
    InvalidEmailOrPassword,
    #[error("이용이 정지된 계정입니다.")]
    #[strum(props(status = 403))]
    BannedUser,
    #[error("이미 가입된 이메일입니다.")]
    #[strum(props(status = 422))]
    UserAlreadyExistsUseAnotherEmail,
    #[error("이미 연결된 계정이 있습니다.")]
    #[strum(props(status = 409))]
    AccountLinked,
    #[error("연결된 계정이 없습니다.")]
    #[strum(props(status = 404))]
    AccountRequired,
    #[error("이메일이 없는 계정에는 비밀번호를 정할 수 없습니다.")]
    #[strum(props(status = 409))]
    EmailRequired,
    #[error("비밀번호를 먼저 정해 주세요.")]
    #[strum(props(status = 409))]
    PasswordRequired,
    /// It holds the seconds after which the client may try again.
    #[error("요청이 너무 많습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    RateLimited(u64),
    /// The same for an account, whose password somebody got wrong too often.
    #[error("이 계정에 틀린 비밀번호가 여러 번 들어왔습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    TooManyAttempts(u64),

    #[error(transparent)]
    #[strum(props(status = 500))]
    Other(AppError),
}

impl From<sqlx::Error> for IidxError {
    fn from(error: sqlx::Error) -> Self {
        Self::Other(error.into())
    }
}

impl From<AppError> for IidxError {
    fn from(error: AppError) -> Self {
        Self::Other(error)
    }
}

impl From<Arc<SyncError>> for IidxError {
    fn from(error: Arc<SyncError>) -> Self {
        match *error {
            SyncError::Cooldown => Self::SyncCooldown,
            _ => Self::SyncFailed(error),
        }
    }
}

impl From<Busy> for IidxError {
    fn from(busy: Busy) -> Self {
        Self::Other(busy.into())
    }
}

impl IidxError {
    pub fn code(&self) -> &'static str {
        self.into()
    }

    pub fn status(&self) -> StatusCode {
        self.get_int("status")
            .and_then(|status| StatusCode::from_u16(status.try_into().ok()?).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// Gives a failure of the server the code that the pages of one part know. What the visitor did wrong stays as it is.
    pub fn or_unavailable(self, unavailable: impl FnOnce(Cause) -> Self) -> Self {
        match self {
            Self::Other(AppError::InternalError(cause)) => unavailable(cause),
            error => error,
        }
    }

    /// Words a body that breaks a rule for the board.
    pub fn for_board(self) -> Self {
        match self {
            Self::InvalidInput => Self::InvalidPost,
            error => error,
        }
    }

    pub const fn seconds_to_wait(&self) -> Option<u64> {
        match self {
            Self::RateLimited(seconds) | Self::TooManyAttempts(seconds) => Some(*seconds),
            _ => None,
        }
    }
}

impl IntoResponse for IidxError {
    fn into_response(self) -> Response {
        if let Self::Other(error) = self {
            return answer(error);
        }
        let (status, code, message) = (self.status(), self.code(), self.to_string());
        let mut description = message.clone();
        if let Some(cause) = self.source() {
            tracing::error!(error = cause, code, "a request to the application failed");
            description = cause.to_string();
        }
        let mut body = json!({ "success": false, "error": { "code": code, "message": message } });
        let wait = self.seconds_to_wait();
        if let Some(seconds) = wait {
            body["error"]["details"] = json!({ "retryAfter": seconds });
        }
        let mut response = (status, Extension(ErrorReport { code, description }), Json(body)).into_response();
        if let Some(seconds) = wait {
            response.headers_mut().insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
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
            let (status, code, message) = read_failure(IidxError::from(error).into_response()).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }

    #[tokio::test]
    async fn says_how_long_to_wait() {
        let response = IidxError::TooManyAttempts(42).into_response();
        assert_eq!(response.headers()[RETRY_AFTER], "42");
        assert_eq!(read_failure(response).await.0, 429);
    }
}
