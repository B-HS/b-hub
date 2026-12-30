use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension, Json,
    http::{
        HeaderValue, StatusCode,
        header::{CONTENT_LENGTH, RETRY_AFTER},
    },
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::{Number, Value, json};
use sqlx::error::DatabaseError;
use strum::EnumProperty;

pub use crate::database::error_number;
use crate::{access::Permission, auth::AuthError, extract::Reason, storage::StorageError};

/// The number of the error for transactions that the database undid because they were waiting for each other.
const DEADLOCK: u16 = 1213;
/// The number of the error for statements that waited too long for what another transaction has locked.
pub const LOCK_WAIT_TIMEOUT: u16 = 1205;
/// How often a transaction is tried in total.
const MAX_ATTEMPTS: usize = 5;
/// When somebody may ask again who found no room for a stored file.
const STORAGE_PAUSE: Duration = Duration::from_secs(3);
/// How often a transaction may wait in vain. Each time takes seconds, during which it keeps a connection.
const MAX_LOCK_WAITS: usize = 2;

pub type Result<T, E = AppError> = std::result::Result<T, E>;

/// Every failure an endpoint can answer with. The variant name is the `error.code` clients branch on.
#[derive(Debug, thiserror::Error, strum::EnumProperty, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum AppError {
    #[error("요청 데이터가 유효하지 않습니다")]
    #[strum(props(status = 400))]
    ValidationError(Invalid),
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
    #[error("그사이 다른 곳에서 내용이 바뀌었습니다")]
    #[strum(props(status = 412))]
    PreconditionFailed,
    #[error("요청 본문이 허용 크기를 초과했습니다")]
    #[strum(props(status = 413))]
    PayloadTooLarge,
    #[error("바꾸려는 내용의 ETag 를 If-Match 로 보내야 합니다")]
    #[strum(props(status = 428))]
    PreconditionRequired,
    #[error("요청 한도를 초과했습니다")]
    #[strum(props(status = 429))]
    RateLimitExceeded,
    #[error("발급할 수 있는 개수를 초과했습니다")]
    #[strum(props(status = 400))]
    CredentialLimitExceeded,
    #[error("API 토큰이 유효하지 않거나 만료되었습니다")]
    #[strum(props(status = 401))]
    ApiTokenInvalid,
    #[error("API 토큰에 {0} 권한이 없습니다")]
    #[strum(props(status = 403))]
    ApiTokenPermissionMissing(Permission),
    #[error("API 토큰으로는 부를 수 없는 주소입니다")]
    #[strum(props(status = 403))]
    ApiTokenNotAccepted,
    #[error("마지막 관리자는 삭제할 수 없습니다")]
    #[strum(props(status = 409))]
    LastAdmin,

    #[error("게시글을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    BlogPostNotFound,
    #[error("다른 곳에서 글이 바뀌었습니다")]
    #[strum(props(status = 409))]
    BlogPostConflict,
    #[error("카테고리를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    BlogCategoryNotFound,
    #[error("같은 이름의 카테고리가 이미 있습니다")]
    #[strum(props(status = 409))]
    BlogCategoryDuplicate,
    #[error("글이 있는 카테고리는 삭제할 수 없습니다")]
    #[strum(props(status = 409))]
    BlogCategoryHasPosts,
    #[error("같은 이름의 태그가 이미 있습니다")]
    #[strum(props(status = 409))]
    BlogTagDuplicate,
    #[error("사용 중인 이미지는 삭제할 수 없습니다")]
    #[strum(props(status = 409))]
    BlogImageInUse,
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
    #[error("다시 인증해야 하는 AI 연결은 켤 수 없습니다")]
    #[strum(props(status = 409))]
    AiProviderNeedsReauth,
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
    DriveDuplicateFile(Option<ExistingFile>),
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
    #[error("Google Drive 파일 다운로드에 실패했습니다")]
    #[strum(props(status = 502))]
    DriveL3DownloadFailed,
    #[error("모든 스토리지 계층에서 파일을 가져올 수 없습니다")]
    #[strum(props(status = 500))]
    DriveAllTiersFailed,
    #[error("업로드 이벤트 처리에 실패했습니다")]
    #[strum(props(status = 500))]
    DriveUploadEventFailed,

    #[error("페이지를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoPageNotFound,
    #[error("휴지통에 있는 페이지입니다")]
    #[strum(props(status = 409))]
    MemoPageInTrash,
    #[error("읽기 전용 페이지입니다")]
    #[strum(props(status = 409))]
    MemoPageReadOnly,
    #[error("기본 폴더는 바꾸거나 옮기거나 지울 수 없습니다")]
    #[strum(props(status = 409))]
    MemoSystemFolder,
    #[error("페이지를 자기 아래로 옮길 수 없습니다")]
    #[strum(props(status = 400))]
    MemoTreeCycle,
    #[error("페이지를 더 깊이 넣을 수 없습니다")]
    #[strum(props(status = 400))]
    MemoTreeTooDeep,
    #[error("폴더에는 본문이 없습니다")]
    #[strum(props(status = 409))]
    MemoPageHasNoText,
    #[error("본문의 변경 내용을 읽을 수 없습니다")]
    #[strum(props(status = 400))]
    MemoInvalidUpdate,
    /// The client has to send everything that the hub does not have.
    #[error("앞서 쓴 내용이 도착하지 않았습니다")]
    #[strum(props(status = 409))]
    MemoDocumentBehind,
    #[error("본문이 너무 큽니다")]
    #[strum(props(status = 413))]
    MemoDocumentTooLarge,
    /// Somebody has used something in the text that this client would delete, because it does not know it.
    #[error("새 버전의 앱이 필요합니다")]
    #[strum(props(status = 409))]
    MemoClientOutdated,
    #[error("블록을 찾을 수 없거나 고칠 수 없는 블록입니다")]
    #[strum(props(status = 404))]
    MemoBlockNotFound,
    #[error("바꿀 글을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoTextNotFound,
    #[error("바꿀 글이 여러 곳에 있습니다")]
    #[strum(props(status = 409))]
    MemoTextAmbiguous,
    #[error("그때의 메모를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoVersionNotFound,
    #[error("웹훅을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoWebhookNotFound,
    #[error("hub 가 쓰는 색인 모델이 아닙니다")]
    #[strum(props(status = 409))]
    MemoOtherModel,
    #[error("이 기기가 색인하도록 고르지 않았습니다")]
    #[strum(props(status = 409))]
    MemoIndexedElsewhere,
    #[error("대화를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoAskNotFound,
    #[error("이미 쓰고 있는 주소입니다")]
    #[strum(props(status = 409))]
    MemoSlugTaken,
    #[error("기본 폴더, 스마트 폴더, 템플릿은 배포할 수 없습니다")]
    #[strum(props(status = 409))]
    MemoCannotPublish,
    #[error("복제를 허용하지 않은 페이지입니다")]
    #[strum(props(status = 403))]
    MemoCannotCopy,
    #[error("휴지통에 있는 것만 완전히 지울 수 있습니다")]
    #[strum(props(status = 409))]
    MemoNotInTrash,
    #[error("태그를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoTagNotFound,
    #[error("조건은 스마트 폴더에만 있습니다")]
    #[strum(props(status = 409))]
    MemoNoSmartFolder,
    #[error("스마트 폴더에는 넣을 수 없습니다")]
    #[strum(props(status = 409))]
    MemoSmartFolderIsNoPlace,
    #[error("폴더만 할 수 있습니다")]
    #[strum(props(status = 409))]
    MemoNoFolder,
    #[error("안에 폴더가 있습니다")]
    #[strum(props(status = 409))]
    MemoFolderHasFolders,
    #[error("첨부한 파일을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoFileNotFound,
    #[error("보기를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoViewNotFound,
    #[error("데이터베이스의 소스를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoSourceNotFound,
    #[error("속성을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoPropertyNotFound,
    #[error("선택지를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoOptionNotFound,
    #[error("데이터베이스가 아닙니다")]
    #[strum(props(status = 409))]
    MemoNoDatabase,
    #[error("데이터베이스의 행이 아닙니다")]
    #[strum(props(status = 409))]
    MemoNoRow,
    #[error("데이터베이스에는 페이지만 넣을 수 있습니다")]
    #[strum(props(status = 409))]
    MemoRowsArePages,
    #[error("하나 남은 소스는 지우거나 옮길 수 없습니다")]
    #[strum(props(status = 409))]
    MemoLastSource,
    #[error("하나 남은 보기는 지울 수 없습니다")]
    #[strum(props(status = 409))]
    MemoLastView,
    #[error("속성에 맞지 않는 조건입니다")]
    #[strum(props(status = 400))]
    MemoFilterInvalid,
    #[error("템플릿이 아니거나, 템플릿으로 쓸 수 없거나, 템플릿과 함께 쓸 수 없는 것이 있습니다")]
    #[strum(props(status = 409))]
    MemoNoTemplate,
    #[error("수식에 틀린 곳이 있거나, 스스로를 읽습니다")]
    #[strum(props(status = 400))]
    MemoFormulaInvalid,
    #[error("제목 속성은 지우거나 종류를 바꿀 수 없고, 제목은 페이지에서 고칩니다")]
    #[strum(props(status = 409))]
    MemoTitleProperty,
    #[error("같은 이름이 이미 있습니다")]
    #[strum(props(status = 409))]
    MemoNameTaken,
    #[error("속성의 종류에 맞지 않는 설정입니다")]
    #[strum(props(status = 400))]
    MemoPropertyConfig,
    #[error("속성에 넣을 수 없는 값입니다")]
    #[strum(props(status = 400))]
    MemoValueInvalid,
    #[error("그 사이에 바뀌었습니다")]
    #[strum(props(status = 409))]
    MemoConflict,
    #[error("예약을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoScheduleNotFound,
    #[error("기기를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoDeviceNotFound,
    #[error("잠긴 메모입니다. 기기에서 열어 고쳐야 합니다")]
    #[strum(props(status = 409))]
    MemoPageLocked,
    #[error("잠기지 않은 메모입니다")]
    #[strum(props(status = 409))]
    MemoPageNotLocked,
    #[error("태그나 댓글이 있거나, 공유하거나 배포했거나, 빠른 메모나 템플릿이면 잠글 수 없습니다")]
    #[strum(props(status = 409))]
    MemoCannotLock,
    #[error("그 사이에 본문이 바뀌었습니다")]
    #[strum(props(status = 412))]
    MemoStaleDocument,
    #[error("잠금 열쇠를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoVaultNotFound,
    #[error("잠금 비밀번호가 이미 있습니다")]
    #[strum(props(status = 409))]
    MemoVaultExists,
    #[error("다시 로그인한 지 10분 안에만 할 수 있습니다")]
    #[strum(props(status = 403))]
    MemoSignInAgain,
    #[error("이 페이지에 그렇게 할 권한이 없습니다")]
    #[strum(props(status = 403))]
    MemoNotAllowed,
    #[error("기본 폴더, 스마트 폴더, 잠긴 메모, 템플릿은 공유할 수 없습니다")]
    #[strum(props(status = 409))]
    MemoCannotShare,
    #[error("함께 보는 사람이 아닙니다")]
    #[strum(props(status = 404))]
    MemoMemberNotFound,
    /// It can only be changed there.
    #[error("위의 폴더에서 받은 권한입니다")]
    #[strum(props(status = 409))]
    MemoAccessInherited,
    #[error("초대나 요청을 찾을 수 없거나 끝났습니다")]
    #[strum(props(status = 404))]
    MemoInviteNotFound,
    #[error("다른 이메일로 보낸 초대입니다")]
    #[strum(props(status = 403))]
    MemoInviteForOther,
    #[error("다른 사람의 공간으로는 옮길 수 없습니다")]
    #[strum(props(status = 409))]
    MemoOtherSpace,
    #[error("댓글을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoCommentNotFound,
    /// Whoever has made it can make another one.
    #[error("제안한 뒤에 원래 글이 바뀌었습니다")]
    #[strum(props(status = 409))]
    MemoSuggestionStale,
    #[error("버튼이나 자동화를 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoAutomationNotFound,
    #[error("연결을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MemoConnectionNotFound,
    #[error("지금은 답을 받지 않는 양식입니다")]
    #[strum(props(status = 409))]
    MemoFormClosed,
    #[error("이미 쓰고 있는 id입니다")]
    #[strum(props(status = 409))]
    MemoIdTaken,
    #[error("페이지를 더 만들 수 없습니다")]
    #[strum(props(status = 422))]
    MemoLimitReached,
    /// The client has to read everything again.
    #[error("동기화 위치가 만료되었습니다")]
    #[strum(props(status = 410))]
    MemoCursorExpired,

    #[error("메일 계정을 찾을 수 없습니다")]
    #[strum(props(status = 404))]
    MailAccountNotFound,
    #[error("사용이 중지된 메일 계정입니다")]
    #[strum(props(status = 409))]
    MailAccountInactive,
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
    #[error("다른 곳에서 이력서가 바뀌었습니다")]
    #[strum(props(status = 409))]
    ResumeConflict,
    #[error("사이트에 표시 중인 이력서입니다")]
    #[strum(props(status = 409))]
    ResumeShownOnSite,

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
    /// Nothing is wrong with the request. It holds when the client may try again.
    #[error("지금은 사용할 수 없습니다. 잠시 후 다시 시도해 주세요")]
    #[strum(props(status = 503))]
    ServiceUnavailable(Duration),
    #[error("서버 내부 오류가 발생했습니다")]
    #[strum(props(status = 500))]
    InternalError(#[source] Box<dyn Error + Send + Sync>),
}

/// What is wrong with the input of a request.
#[derive(Clone, Debug, Default)]
pub struct Invalid {
    /// For the log only. It does not repeat the values of a body, because some of them are passwords and keys.
    pub reason: String,
    /// The values that a form can point to, as far as they are known.
    pub fields: Vec<InvalidField>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InvalidField {
    /// Where the value is, as in `tools[3].label`.
    pub path: String,
    pub reason: Reason,
    /// The length or number that the value has to keep to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Number>,
}

impl Invalid {
    /// Describes values in the log by the same names as in the answer.
    pub fn values(fields: Vec<InvalidField>) -> Self {
        let reasons: Vec<_> = fields.iter().map(ToString::to_string).collect();
        Self {
            reason: reasons.join(", "),
            fields,
        }
    }

    /// Adds the mistakes in another part of the same request. One that both found is named once.
    pub fn and(mut self, other: Self) -> Self {
        if other.reason != self.reason {
            self.reason = format!("{}, {}", self.reason, other.reason);
        }
        let new: Vec<_> = other.fields.into_iter().filter(|field| !self.fields.contains(field)).collect();
        self.fields.extend(new);
        self
    }
}

impl Display for InvalidField {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self.path.as_str() {
            "" => write!(formatter, "{}", self.reason),
            path => write!(formatter, "{path}: {}", self.reason),
        }
    }
}

impl InvalidField {
    pub fn new(path: impl Into<String>, reason: Reason) -> Self {
        Self {
            path: path.into(),
            reason,
            limit: None,
        }
    }

    pub fn with_limit(self, limit: impl Into<Number>) -> Self {
        Self {
            limit: Some(limit.into()),
            ..self
        }
    }
}

/// The file that the user already has instead of the one they sent.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExistingFile {
    pub asset_id: i32,
    pub original_name: String,
    pub folder_id: Option<String>,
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
                let error = AppError::ValidationError(Invalid::default());
                return Self {
                    code: error.code(),
                    description: error.to_string(),
                };
            }
            _ => AppError::InternalError(format!("HTTP {status}").into()),
        };
        error.report()
    }
}

/// The failure behind an answer in the words of the hub. An application takes it to answer in its own.
#[derive(Clone)]
struct Unworded(Arc<AppError>);

/// An unexpected error that the log has already.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Logged(String);

/// Lets an application word the failures that its handlers and their extractors answered in the words of the hub.
pub fn reword(mut response: Response, answer: impl FnOnce(AppError) -> Response) -> Response {
    let Some(error) = response
        .extensions_mut()
        .remove()
        .and_then(|Unworded(error)| Arc::into_inner(error))
    else {
        return response;
    };
    let mut reworded = answer(error);
    let headers = reworded.headers_mut();
    // The length is that of the body before.
    response.headers_mut().remove(CONTENT_LENGTH);
    for name in response
        .headers()
        .keys()
        .filter(|name| !headers.contains_key(*name))
        .cloned()
        .collect::<Vec<_>>()
    {
        for value in response.headers().get_all(&name) {
            headers.append(&name, value.clone());
        }
    }
    reworded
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<InvalidField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    existing: Option<ExistingFile>,
}

impl AppError {
    /// Whether trying again would end the same way.
    pub fn is_lasting(&self) -> bool {
        !matches!(self, Self::InternalError(_))
    }

    /// Refuses input. The reason only goes to the log.
    pub fn invalid(reason: impl Into<String>) -> Self {
        Self::ValidationError(Invalid {
            reason: reason.into(),
            fields: Vec::new(),
        })
    }

    /// Refuses one value and tells the client which one it is.
    pub fn invalid_field(path: impl Into<String>, reason: Reason) -> Self {
        Self::invalid_fields(vec![InvalidField::new(path, reason)])
    }

    /// Refuses several values and tells the client which ones they are.
    pub fn invalid_fields(fields: Vec<InvalidField>) -> Self {
        Self::ValidationError(Invalid::values(fields))
    }

    fn status(&self) -> StatusCode {
        status_of(self)
    }

    /// The code that clients branch on.
    pub fn code(&self) -> &'static str {
        self.into()
    }

    pub fn report(&self) -> ErrorReport {
        let description = match self {
            Self::ValidationError(Invalid { reason, .. })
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

    /// Answers with the code and the sentence that the clients of an application know.
    pub fn answer_as(self, code: &'static str, message: &str) -> Response {
        self.answer(ErrorDetail {
            code,
            message: message.to_owned(),
            fields: Vec::new(),
            existing: None,
        })
    }

    /// What a client is told about one of several things that it asked for at once.
    pub fn describe(&self) -> Value {
        let fields = match self {
            Self::ValidationError(invalid) => invalid.fields.clone(),
            _ => Vec::new(),
        };
        json!(ErrorDetail {
            code: self.code(),
            message: self.to_string(),
            fields,
            existing: None,
        })
    }

    fn answer(&self, error: ErrorDetail) -> Response {
        if let Self::InternalError(source) = self
            && !source.is::<Logged>()
        {
            tracing::error!(error = source.as_ref() as &dyn Error, "unhandled error");
            // The answer does not say what went wrong, and tests collect no logs.
            #[cfg(test)]
            println!("unhandled error: {source:?}");
        }
        let report = ErrorReport {
            code: error.code,
            ..self.report()
        };
        let body = ErrorBody { success: false, error };
        let mut response = (self.status(), Extension(report), Json(body)).into_response();
        if let Self::ServiceUnavailable(wait) = self {
            response.headers_mut().insert(RETRY_AFTER, HeaderValue::from(wait.as_secs()));
        }
        response
    }
}

impl IntoResponse for AppError {
    fn into_response(mut self) -> Response {
        let (code, message) = (self.code(), self.to_string());
        let (fields, existing) = match &mut self {
            Self::ValidationError(invalid) => (invalid.fields.clone(), None),
            Self::DriveDuplicateFile(existing) => (Vec::new(), existing.take()),
            _ => (Vec::new(), None),
        };
        let mut response = self.answer(ErrorDetail {
            code,
            message,
            fields,
            existing,
        });
        let error = match self {
            Self::InternalError(source) => Self::InternalError(Box::new(Logged(source.to_string()))),
            error => error,
        };
        response.extensions_mut().insert(Unworded(Arc::new(error)));
        response
    }
}

/// Whether something was not stored because the same is there already, maybe since another request has just added it.
pub fn is_duplicate(error: &sqlx::Error) -> bool {
    error.as_database_error().is_some_and(DatabaseError::is_unique_violation)
}

/// Whether something was not stored because what it refers to is not there, maybe since another request has just deleted it.
pub fn is_missing_parent(error: &sqlx::Error) -> bool {
    error.as_database_error().is_some_and(DatabaseError::is_foreign_key_violation)
}

/// The status that the variants of an error name in their `status` property.
pub fn status_of(error: &impl EnumProperty) -> StatusCode {
    error
        .get_int("status")
        .and_then(|status| StatusCode::from_u16(status.try_into().ok()?).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

/// Runs a transaction, and runs it again when another one was in its way. Either both were waiting for each other, which happens
/// to transactions that add rows next to each other, or the other one kept its locks for too long. All statements have to be in
/// one transaction that `run` starts, because a wait that was too long only undoes the last statement.
pub async fn retry_locked<T, F>(run: impl Fn() -> F) -> sqlx::Result<T>
where
    F: Future<Output = sqlx::Result<T>>,
{
    let mut lock_waits = 0;
    for _ in 1..MAX_ATTEMPTS {
        let outcome = run().await;
        match outcome.as_ref().err().and_then(error_number) {
            Some(DEADLOCK) => {}
            Some(LOCK_WAIT_TIMEOUT) if lock_waits + 1 < MAX_LOCK_WAITS => lock_waits += 1,
            _ => return outcome,
        }
    }
    run().await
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

impl From<StorageError> for AppError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::NoRoom => Self::ServiceUnavailable(STORAGE_PAUSE),
            error => Self::InternalError(error.into()),
        }
    }
}

internal!(AuthError, serde_json::Error, sqlx::Error, std::io::Error);

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    use axum::body::to_bytes;
    use serde_json::{Value, json};
    use sqlx::MySqlPool;
    use tokio::time::sleep;

    use super::*;
    use crate::testing::TestServer;

    /// Changes a tag, but only waits for a second if somebody else has locked it.
    async fn rename_tag(database: &MySqlPool, attempts: &AtomicUsize) -> sqlx::Result<()> {
        attempts.fetch_add(1, Ordering::Relaxed);
        let mut transaction = database.begin().await?;
        sqlx::query("SET SESSION innodb_lock_wait_timeout = 1")
            .execute(&mut *transaction)
            .await?;
        sqlx::query("UPDATE tags SET tag = 'renamed' WHERE tagId = 1")
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await
    }

    #[tokio::test]
    async fn waits_again_for_a_lock_but_not_forever() {
        let server = TestServer::start("retry_locked").await;
        let (database, attempts) = (&server.database, AtomicUsize::new(0));
        let lock = "SELECT tagId FROM tags WHERE tagId = 1 FOR UPDATE";

        let mut other = database.begin().await.unwrap();
        sqlx::query(lock).execute(&mut *other).await.unwrap();
        let release = async {
            sleep(Duration::from_millis(1500)).await;
            other.rollback().await.unwrap();
        };
        let (renamed, ()) = tokio::join!(retry_locked(|| rename_tag(database, &attempts)), release);
        renamed.unwrap();
        assert_eq!(attempts.swap(0, Ordering::Relaxed), 2);

        let mut other = database.begin().await.unwrap();
        sqlx::query(lock).execute(&mut *other).await.unwrap();
        let error = retry_locked(|| rename_tag(database, &attempts)).await.unwrap_err();
        assert_eq!(error_number(&error), Some(LOCK_WAIT_TIMEOUT));
        assert_eq!(attempts.load(Ordering::Relaxed), MAX_LOCK_WAITS);
        other.rollback().await.unwrap();
        server.stop().await;
    }

    async fn body(error: AppError) -> (StatusCode, Value) {
        let response = error.into_response();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn answers_as_before_when_there_is_nothing_to_add() {
        let (status, body) = body(AppError::invalid("the value 'secret' is wrong")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body,
            json!({ "success": false, "error": { "code": "VALIDATION_ERROR", "message": "요청 데이터가 유효하지 않습니다" } })
        );
    }

    #[tokio::test]
    async fn names_the_values_that_were_refused() {
        let (_, body) = body(AppError::invalid_field("dtend", Reason::BeforeStart)).await;
        assert_eq!(body["error"]["fields"], json!([{ "path": "dtend", "reason": "before_start" }]));
    }

    #[tokio::test]
    async fn names_several_values_and_their_limits() {
        let error = AppError::invalid_fields(vec![
            InvalidField::new("title", Reason::Required),
            InvalidField::new("keyword", Reason::TooLong).with_limit(100),
        ]);
        assert!(error.report().description.ends_with("(title: required, keyword: too_long)"));
        let (_, body) = body(error).await;
        assert_eq!(
            body["error"]["fields"],
            json!([{ "path": "title", "reason": "required" }, { "path": "keyword", "reason": "too_long", "limit": 100 }])
        );
    }

    #[tokio::test]
    async fn names_the_file_that_exists() {
        let existing = ExistingFile {
            asset_id: 1,
            original_name: "가.txt".to_owned(),
            folder_id: None,
        };
        let (status, found) = body(AppError::DriveDuplicateFile(Some(existing))).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            found["error"]["existing"],
            json!({ "assetId": 1, "originalName": "가.txt", "folderId": null })
        );
        let (_, unknown) = body(AppError::DriveDuplicateFile(None)).await;
        assert_eq!(unknown["error"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn gives_new_codes_their_status() {
        for (error, code, status) in [
            (AppError::CredentialLimitExceeded, "CREDENTIAL_LIMIT_EXCEEDED", 400),
            (AppError::BlogCategoryDuplicate, "BLOG_CATEGORY_DUPLICATE", 409),
            (AppError::BlogCategoryHasPosts, "BLOG_CATEGORY_HAS_POSTS", 409),
            (AppError::BlogTagDuplicate, "BLOG_TAG_DUPLICATE", 409),
            (AppError::BlogImageInUse, "BLOG_IMAGE_IN_USE", 409),
            (AppError::AiProviderNeedsReauth, "AI_PROVIDER_NEEDS_REAUTH", 409),
            (AppError::MailAccountInactive, "MAIL_ACCOUNT_INACTIVE", 409),
            (AppError::ResumeConflict, "RESUME_CONFLICT", 409),
            (AppError::ResumeShownOnSite, "RESUME_SHOWN_ON_SITE", 409),
        ] {
            assert_eq!((error.code(), error.status().as_u16()), (code, status));
        }
    }
}
