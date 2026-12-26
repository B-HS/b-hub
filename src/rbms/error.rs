use std::borrow::Cow;

use axum::{
    Extension, Json,
    http::{HeaderValue, StatusCode, header::RETRY_AFTER},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use sqlx::error::DatabaseError;
use strum::EnumProperty;

use crate::{
    error::{AppError, ErrorReport, Invalid, error_number},
    heavy::Busy,
};

pub type Result<T, E = RbmsError> = std::result::Result<T, E>;

/// What is called wrong when a body as a whole cannot be read.
const ROOT_FIELD: &str = "body";

/// Every failure that the game and the pages know, with the sentence that they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, strum::EnumIter, strum::EnumProperty, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code, reason = "the routes that answer with some of these are not written yet")]
pub enum Code {
    #[error("요청 형식이 올바르지 않습니다.")]
    #[strum(props(status = 400))]
    ValidationError,
    #[error("인증이 필요합니다.")]
    #[strum(props(status = 401))]
    Unauthorized,
    #[error("권한이 없습니다.")]
    #[strum(props(status = 403))]
    Forbidden,
    #[error("요청한 리소스를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    NotFound,
    #[error("요청이 너무 많습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    RateLimited,
    #[error("해당 기능이 서버에 구성되어 있지 않습니다.")]
    #[strum(props(status = 503))]
    ServiceNotConfigured,
    #[error("서버 내부 오류가 발생했습니다.")]
    #[strum(props(status = 500))]
    InternalError,
    #[error("차트를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrChartNotFound,
    #[error("랭킹에 등록하지 않는 차트입니다.")]
    #[strum(props(status = 422))]
    IrChartBlocked,
    #[error("플레이어를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrPlayerNotFound,
    #[error("스코어를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrScoreNotFound,
    #[error("리플레이를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrReplayNotFound,
    #[error("설정 blob 을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrSettingNotFound,
    #[error("코스를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrCourseNotFound,
    #[error("난이도표를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrTableNotFound,
    #[error("폴더를 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    IrFolderNotFound,
    #[error("같은 이름의 폴더가 이미 있습니다.")]
    #[strum(props(status = 409))]
    IrFolderNameTaken,
    #[error("폴더 한도를 넘었습니다.")]
    #[strum(props(status = 409))]
    IrFolderLimitExceeded,
    #[error("다른 곳에서 먼저 고친 폴더입니다. 다시 불러와 주세요.")]
    #[strum(props(status = 409))]
    IrFolderConflict,
    #[error("이미 존재하는 계정입니다.")]
    #[strum(props(status = 409))]
    IrAccountExists,
    #[error("요청 본문이 허용 크기를 초과했습니다.")]
    #[strum(props(status = 413))]
    IrPayloadTooLarge,
    #[error("지원하지 않는 api_version 입니다.")]
    #[strum(props(status = 400))]
    IrApiVersionUnsupported,
    #[error("차트 패턴이 요청한 차트와 맞지 않습니다.")]
    #[strum(props(status = 400))]
    IrChartPatternInvalid,
    #[error("판별 기록이 연결한 점수 기록과 맞지 않습니다.")]
    #[strum(props(status = 400))]
    IrTraceMismatch,
    #[error("등록된 AI 키가 없습니다. 설정에서 키를 등록해 주세요.")]
    #[strum(props(status = 404))]
    AiCredentialNotFound,
    #[error("AI 키가 맞지 않거나 취소되었습니다. 설정에서 다시 등록해 주세요.")]
    #[strum(props(status = 400))]
    AiCredentialInvalid,
    #[error("AI 공급자가 이 키의 요청을 막았습니다. 키 권한 또는 모델 접근을 확인하세요.")]
    #[strum(props(status = 403))]
    AiProviderForbidden,
    #[error("선택한 AI 모델이 없거나 더 이상 제공되지 않습니다. 설정에서 모델을 다시 고르세요.")]
    #[strum(props(status = 422))]
    AiModelUnavailable,
    #[error("AI 공급자가 요청을 받아들이지 않았습니다. 다른 모델을 고르거나 잠시 뒤 다시 시도해 주세요.")]
    #[strum(props(status = 502))]
    AiProviderBadRequest,
    #[error("AI 공급자 계정의 잔액이나 지출 한도에 닿았습니다.")]
    #[strum(props(status = 402))]
    AiProviderQuota,
    #[error("AI 공급자가 요청을 잠시 막았습니다. 잠시 뒤 다시 시도해 주세요.")]
    #[strum(props(status = 429))]
    AiProviderRateLimited,
    #[error("AI 공급자에 연결하지 못했습니다. 잠시 뒤 다시 시도해 주세요.")]
    #[strum(props(status = 502))]
    AiProviderUnavailable,
    #[error("AI 모델이 답을 거절했습니다.")]
    #[strum(props(status = 422))]
    AiProviderRefused,
    #[error("AI 출력이 상한에 닿아 잘렸습니다.")]
    #[strum(props(status = 502))]
    AiOutputTruncated,
    #[error("AI 출력의 형식이 올바르지 않아 해석을 만들지 못했습니다.")]
    #[strum(props(status = 502))]
    AiOutputInvalid,
    #[error("AI 사용 한도에 닿았습니다.")]
    #[strum(props(status = 429))]
    AiUsageLimit,
    #[error("해석할 기록이 아직 모자랍니다. AI 를 부르지 않았습니다.")]
    #[strum(props(status = 422))]
    AiNotEnoughData,
    #[error("훈련곡을 찾을 수 없습니다.")]
    #[strum(props(status = 404))]
    TrainingChartNotFound,
    #[error("훈련곡을 더 보관할 수 없습니다. 먼저 훈련곡을 지워 주세요.")]
    #[strum(props(status = 409))]
    TrainingChartLimit,
    #[error("훈련곡 폴더를 만들 수 없습니다. 폴더를 하나 지운 뒤 다시 시도해 주세요.")]
    #[strum(props(status = 409))]
    TrainingFolderUnavailable,

    // The original server has none of the following.
    #[error("허용되지 않는 메서드입니다.")]
    #[strum(props(status = 405))]
    MethodNotAllowed,
    #[error("서버를 점검하고 있습니다. 잠시 후 다시 시도해 주세요.")]
    #[strum(props(status = 503))]
    ServiceUnavailable,
    #[error("로그인한 지 오래되었습니다. 다시 로그인해 주세요.")]
    #[strum(props(status = 403))]
    SessionNotFresh,
    #[error("게임 계정을 먼저 연결해 주세요.")]
    #[strum(props(status = 409))]
    GameAccountRequired,
    #[error("이미 연결된 계정이 있어 연결할 수 없습니다.")]
    #[strum(props(status = 409))]
    GameAccountLinked,
    #[error("게임 비밀번호를 먼저 정해 주세요.")]
    #[strum(props(status = 409))]
    GamePasswordRequired,
    #[error("다른 계정으로 로그인되어 있어 저장하지 않았습니다.")]
    #[strum(props(status = 409))]
    ViewerChanged,
}

/// A failure as this application answers it. The game deletes its token after a 401 and gives up a record after any other 4xx, so what
/// the server itself is to blame for has to be a 5xx.
#[derive(Clone, Debug)]
pub struct RbmsError {
    code: Code,
    details: Option<Box<Details>>,
    /// For the log only.
    cause: Option<String>,
    /// The seconds after which the client may try again.
    retry_after: Option<u64>,
}

/// The only details that clients are told.
#[derive(Clone, Debug, Default, Serialize)]
struct Details {
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<Cow<'static, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u64>,
}

#[derive(Serialize)]
struct Body {
    success: bool,
    error: Failure,
}

#[derive(Serialize)]
struct Failure {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Box<Details>>,
}

impl Code {
    fn status(self) -> StatusCode {
        self.get_int("status")
            .and_then(|status| StatusCode::from_u16(status.try_into().ok()?).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

impl From<Code> for RbmsError {
    fn from(code: Code) -> Self {
        Self {
            code,
            details: None,
            cause: None,
            retry_after: None,
        }
    }
}

#[allow(dead_code, reason = "the routes that use some of these are not written yet")]
impl RbmsError {
    /// Refuses a value of a request. The reason is a sentence that the game shows.
    pub fn invalid(field: impl Into<String>, reason: impl Into<Cow<'static, str>>) -> Self {
        Self::from(Code::ValidationError).with_field(field).with_reason(reason)
    }

    /// Something that nobody expected. The client only hears that it happened.
    pub fn internal(cause: impl Into<String>) -> Self {
        Self::from(Code::InternalError).with_cause(cause)
    }

    /// The place of something that another bundle still has to write. The game keeps its records and its token after this answer.
    pub fn unwritten() -> Self {
        Self::from(Code::ServiceNotConfigured).with_cause("this is not written yet")
    }

    /// The value that is refused.
    pub fn field(&self) -> Option<&str> {
        self.details.as_ref()?.field.as_deref()
    }

    /// Why it is refused.
    #[cfg(test)]
    pub fn reason(&self) -> Option<&str> {
        self.details.as_ref()?.reason.as_deref()
    }

    pub fn code(&self) -> Code {
        self.code
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.details.get_or_insert_default().field = Some(field.into());
        self
    }

    pub fn with_reason(mut self, reason: impl Into<Cow<'static, str>>) -> Self {
        self.details.get_or_insert_default().reason = Some(reason.into());
        self
    }

    /// Names the AI service that failed, with the number that it gave the request.
    pub fn with_provider(mut self, provider: impl Into<String>, request_id: Option<String>) -> Self {
        let details = self.details.get_or_insert_default();
        (details.provider, details.request_id) = (Some(provider.into()), request_id);
        self
    }

    /// Tells how long an AI service wants its users to wait.
    pub fn with_provider_wait(mut self, seconds: u64) -> Self {
        self.details.get_or_insert_default().retry_after_seconds = Some(seconds);
        self
    }

    /// Adds what only the log is told.
    pub fn with_cause(mut self, cause: impl Into<String>) -> Self {
        self.cause = Some(cause.into());
        self
    }

    pub fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after = Some(seconds);
        self
    }
}

impl IntoResponse for RbmsError {
    fn into_response(self) -> Response {
        let (status, code, message) = (self.code.status(), self.code.into(), self.code.to_string());
        if self.code == Code::InternalError {
            tracing::error!(error = self.cause.as_deref().unwrap_or_default(), "unhandled error");
        }
        let place = self.details.as_ref().and_then(|details| details.field.as_deref());
        let description = match (self.cause, place) {
            (Some(cause), _) if self.code == Code::InternalError => cause,
            (Some(cause), _) => format!("{message} ({cause})"),
            (None, Some(field)) => format!("{message} ({field})"),
            (None, None) => message.clone(),
        };
        let body = Body {
            success: false,
            error: Failure {
                code,
                message,
                details: self.details,
            },
        };
        let mut response = (status, Extension(ErrorReport { code, description }), Json(body)).into_response();
        if let Some(seconds) = self.retry_after {
            response.headers_mut().insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

/// Leaves out the sentence of the database, which can repeat a part of what somebody sent.
impl From<sqlx::Error> for RbmsError {
    fn from(error: sqlx::Error) -> Self {
        Self::internal(summary(&error))
    }
}

impl From<Busy> for RbmsError {
    fn from(busy: Busy) -> Self {
        AppError::from(busy).into()
    }
}

/// Failures that code shared with the rest of the hub noticed.
impl From<AppError> for RbmsError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::ValidationError(invalid) => refused(invalid),
            AppError::Unauthorized => Code::Unauthorized.into(),
            AppError::Forbidden => Code::Forbidden.into(),
            AppError::NotFound => Code::NotFound.into(),
            AppError::MethodNotAllowed => Code::MethodNotAllowed.into(),
            AppError::PayloadTooLarge => Code::IrPayloadTooLarge.into(),
            AppError::RateLimitExceeded => Code::RateLimited.into(),
            AppError::ServiceNotConfigured => Code::ServiceNotConfigured.into(),
            AppError::ServiceUnavailable(wait) => Self::from(Code::ServiceUnavailable).retry_after(wait.as_secs()),
            AppError::InternalError(source) => Self::internal(source.downcast_ref().map_or_else(|| source.to_string(), summary)),
            other => Self::internal(other.report().description),
        }
    }
}

/// Words a failure for the game, which shows the sentence and only keeps records to send again after a failure of the server.
pub fn answer(error: AppError) -> Response {
    RbmsError::from(error).into_response()
}

/// Only the first mistake is told, as the original server does.
fn refused(invalid: Invalid) -> RbmsError {
    let error = RbmsError::from(Code::ValidationError).with_cause(invalid.reason);
    match invalid.fields.into_iter().next() {
        Some(field) => error.with_field(wire_path(&field.path)).with_reason(<&str>::from(field.reason)),
        None => error.with_field(ROOT_FIELD),
    }
}

/// Writes a place the way this application names it: `toolItems[3].label` becomes `tool_items.3.label`.
fn wire_path(path: &str) -> String {
    let mut converted = String::with_capacity(path.len());
    for character in path.chars() {
        match character {
            '[' if converted.is_empty() => {}
            '[' => converted.push('.'),
            ']' => {}
            _ if character.is_ascii_uppercase() => {
                converted.push('_');
                converted.push(character.to_ascii_lowercase());
            }
            _ => converted.push(character),
        }
    }
    if converted.is_empty() { ROOT_FIELD.to_owned() } else { converted }
}

fn summary(error: &sqlx::Error) -> String {
    match error {
        sqlx::Error::Database(database) => {
            let number = error_number(error).unwrap_or_default();
            let state = DatabaseError::code(database.as_ref()).unwrap_or_default();
            format!("the database refused a statement with error {number} ({state})")
        }
        _ => format!("the database could not be used: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, time::Duration};

    use serde_json::{Value, json};
    use strum::IntoEnumIterator;

    use super::*;
    use crate::{extract::Reason, golden, rbms::testing::read, testing::local_database_url};

    /// What only this server answers with.
    const ADDED: [Code; 7] = [
        Code::MethodNotAllowed,
        Code::ServiceUnavailable,
        Code::SessionNotFresh,
        Code::GameAccountRequired,
        Code::GameAccountLinked,
        Code::GamePasswordRequired,
        Code::ViewerChanged,
    ];

    #[test]
    fn has_the_codes_of_the_original() {
        let codes = Code::iter().filter(|code| !ADDED.contains(code)).map(|code| {
            let expected = json!({ "message": code.to_string(), "status": code.status().as_u16() });
            (<&str>::from(code).to_owned(), expected.to_string())
        });
        let cases = golden::cases(include_str!("../../tools/compare/golden/rbms/error-code.json"));
        let original = cases
            .into_iter()
            .map(|(code, output)| (code.as_str().unwrap().to_owned(), output.to_string()));
        assert_eq!(codes.collect::<BTreeSet<_>>(), original.collect());
    }

    #[tokio::test]
    async fn tells_no_more_details_than_the_original() {
        let error = RbmsError::from(Code::AiProviderRateLimited)
            .with_provider("openai", Some("req_1".to_owned()))
            .with_provider_wait(20)
            .with_cause("only for the log");
        let answer = read(error).await;
        assert_eq!(
            answer.body.to_string(),
            r#"{"success":false,"error":{"code":"AI_PROVIDER_RATE_LIMITED","message":"AI 공급자가 요청을 잠시 막았습니다. 잠시 뒤 다시 시도해 주세요.","details":{"provider":"openai","request_id":"req_1","retry_after_seconds":20}}}"#
        );
        let answer = read(RbmsError::from(Code::IrChartBlocked)).await;
        assert_eq!(answer.body["error"].get("details"), None);
    }

    #[tokio::test]
    async fn translates_what_the_rest_of_the_hub_answers() {
        let answer = read(RbmsError::from(AppError::invalid_field("events[3].timeUs", Reason::OutOfRange))).await;
        assert_eq!(
            answer.body["error"]["details"],
            json!({ "field": "events.3.time_us", "reason": "out_of_range" })
        );
        let answer = read(RbmsError::from(AppError::ServiceUnavailable(Duration::from_secs(60)))).await;
        assert_eq!((answer.status, &answer.headers[RETRY_AFTER]), (503, &HeaderValue::from(60)));
        let answer = read(RbmsError::from(AppError::LastAdmin)).await;
        assert_eq!((answer.status, answer.body["error"].get("details")), (500, None::<&Value>));
    }

    #[tokio::test]
    async fn keeps_what_somebody_sent_out_of_the_log() {
        let database = sqlx::MySqlPool::connect(local_database_url().as_str()).await.unwrap();
        let error = sqlx::raw_sql("SELECT secret FROM rbms_account")
            .execute(&database)
            .await
            .unwrap_err();
        let expected = "the database refused a statement with error 1054 (42S22)";
        for error in [RbmsError::from(error), RbmsError::from(AppError::from(sqlx::Error::PoolTimedOut))] {
            assert_eq!(error.code(), Code::InternalError);
            let response = error.into_response();
            let report = response.extensions().get::<ErrorReport>().unwrap();
            assert!(
                [
                    expected,
                    "the database could not be used: pool timed out while waiting for an open connection"
                ]
                .contains(&report.description.as_str())
            );
        }
    }
}
