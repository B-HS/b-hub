use axum::{
    extract::{FromRequest, FromRequestParts, Multipart, OriginalUri, Request},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{CONTENT_TYPE, LOCATION, SET_COOKIE},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use better_auth_port::User;
use maud::{DOCTYPE, Html, html};
use percent_encoding::{percent_decode_str, utf8_percent_encode};
use url::form_urlencoded;

use super::{csrf, filters::Filters};
use crate::{
    AppState,
    error::{AppError, ErrorReport, Result},
    extract::CurrentUser,
    uri::COMPONENT,
};

/// Asks before forms are sent that cannot be undone. The security policy only allows exactly this script.
const CONFIRM_SCRIPT: &str = "document.addEventListener('submit',function(e){var f=e.target;if(f&&f.getAttribute&&f.hasAttribute('data-confirm')&&!window.confirm(f.getAttribute('data-confirm')))e.preventDefault();},true);";
const CONFIRM_DESTRUCTIVE: &str = "이 작업은 되돌릴 수 없습니다. 계속할까요?";
const SAVED: &str = "저장되었습니다.";
const REVEAL_COOKIE: &str = "hub_reveal";
const REVEAL_SECONDS: u32 = 60;
const THEME_SECONDS: u32 = 365 * 24 * 60 * 60;

type Navigation = &'static [(&'static str, &'static [(&'static str, &'static str)])];

const ADMIN_NAVIGATION: Navigation = &[
    ("Overview", &[("/admin", "Dashboard")]),
    (
        "Identity",
        &[
            ("/admin/users", "Users"),
            ("/admin/sessions", "Sessions"),
            ("/admin/api/tokens", "API Tokens"),
            ("/admin/api/logs", "Request Logs"),
        ],
    ),
    (
        "Blog",
        &[
            ("/admin/blog/posts", "Posts"),
            ("/admin/blog/comments", "Comments"),
            ("/admin/blog/categories", "Categories"),
            ("/admin/blog/tags", "Tags"),
            ("/admin/blog/images", "Images"),
            ("/admin/blog/tools", "Tools"),
        ],
    ),
    ("Social", &[("/admin/messages", "Messages"), ("/admin/messages/follows", "Follows")]),
    (
        "Weather",
        &[
            ("/admin/weather/keys", "API Keys"),
            ("/admin/weather/logs", "Request Logs"),
            ("/admin/weather/cache", "Forecast Cache"),
        ],
    ),
    (
        "Mail",
        &[
            ("/admin/mail/accounts", "Accounts"),
            ("/admin/mail/sync-sessions", "Sync Sessions"),
            ("/admin/mail/sync-logs", "Sync Logs"),
            ("/admin/mail/messages", "Messages"),
            ("/admin/mail/uploads", "Uploads"),
        ],
    ),
    (
        "Spotify",
        &[
            ("/admin/spotify/accounts", "Accounts"),
            ("/admin/spotify/keys", "API Keys"),
            ("/admin/spotify/widget-tokens", "Widget Tokens"),
        ],
    ),
    (
        "AI",
        &[
            ("/admin/ai/providers", "Providers"),
            ("/admin/ai/sessions", "Sessions"),
            ("/admin/ai/prompts", "Prompts"),
        ],
    ),
    (
        "Observability",
        &[("/admin/logs", "Log Events"), ("/admin/metrics/tokens", "Metrics Tokens")],
    ),
    (
        "Other",
        &[
            ("/admin/resumes", "Resumes"),
            ("/admin/calendar/events", "Calendar Events"),
            ("/admin/calendar/groups", "Calendar Groups"),
            ("/admin/calendar/subscriptions", "Calendar Subs"),
            ("/admin/calendar/deleted", "Calendar Tombstones"),
            ("/admin/drive/assets", "Drive Assets"),
            ("/admin/drive/folders", "Drive Folders"),
            ("/admin/drive/lifecycle-logs", "Drive Lifecycle"),
        ],
    ),
];
const MANAGE_NAVIGATION: Navigation = &[
    ("Overview", &[("/manage", "Overview")]),
    (
        "Mail",
        &[
            ("/manage/mail/accounts", "Accounts"),
            ("/manage/mail/messages", "Messages"),
            ("/manage/mail/sync", "Sync"),
        ],
    ),
    (
        "Calendar",
        &[
            ("/manage/calendar/events", "Events"),
            ("/manage/calendar/groups", "Groups"),
            ("/manage/calendar/subscription", "Subscription"),
        ],
    ),
    ("Drive", &[("/manage/drive/folders", "Folders"), ("/manage/drive/assets", "Assets")]),
    ("Resume", &[("/manage/resume", "Resumes")]),
    (
        "Spotify",
        &[
            ("/manage/spotify/accounts", "Accounts"),
            ("/manage/spotify/keys", "API Keys"),
            ("/manage/spotify/widget-tokens", "Widget Tokens"),
        ],
    ),
    ("AI", &[("/manage/ai/providers", "Providers")]),
    ("Access", &[("/manage/tokens", "API Tokens")]),
    ("Weather", &[("/manage/weather/keys", "API Keys")]),
];

/// The two groups of pages: one for administrators, and one where users manage what belongs to them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Admin,
    Manage,
}

impl Site {
    pub fn root(self) -> &'static str {
        match self {
            Self::Admin => "/admin",
            Self::Manage => "/manage",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Admin => "Admin",
            Self::Manage => "Manage",
        }
    }

    pub fn brand(self) -> &'static str {
        match self {
            Self::Admin => "hyun-hub Admin",
            Self::Manage => "hyun-hub",
        }
    }

    fn theme_cookie(self) -> &'static str {
        match self {
            Self::Admin => "admin_theme",
            Self::Manage => "manage_theme",
        }
    }

    fn navigation(self) -> Navigation {
        match self {
            Self::Admin => ADMIN_NAVIGATION,
            Self::Manage => MANAGE_NAVIGATION,
        }
    }

    /// Accepts addresses of this group of pages only.
    pub fn own_path<'a>(self, path: Option<&'a str>, fallback: &'a str) -> &'a str {
        path.filter(|path| path.starts_with(self.root())).unwrap_or(fallback)
    }
}

/// What a page says about the action that led to it.
struct Notice {
    is_failure: bool,
    message: &'static str,
}

/// Why an action failed, as far as users are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Problem {
    Csrf,
    Sync,
    NotFound,
    Forbidden,
    Validation,
    Conflict,
    AiCredentialsInvalid,
    AiReauthRequired,
    NotConfigured,
    ConnectionFailed,
    Unknown,
}

impl Problem {
    fn message(self) -> &'static str {
        match self {
            Self::Csrf => "보안 토큰이 만료되었습니다. 페이지를 새로고침한 뒤 다시 시도해 주세요.",
            Self::Sync => "동기화에 실패했습니다.",
            Self::NotFound => "대상을 찾을 수 없습니다.",
            Self::Forbidden => "권한이 없습니다.",
            Self::Validation => "입력값이 올바르지 않습니다.",
            Self::Conflict => "이미 존재하거나 충돌하는 값입니다.",
            Self::AiCredentialsInvalid => "AI 자격증명 검증에 실패했습니다. 입력값을 확인한 뒤 다시 시도해 주세요.",
            Self::AiReauthRequired => "AI 프로바이더 재인증이 필요합니다. 자격증명을 다시 등록해 주세요.",
            Self::NotConfigured => "해당 기능이 아직 구성되지 않았습니다.",
            Self::ConnectionFailed => "연결 테스트에 실패했습니다. 계정 연결 정보를 확인해 주세요.",
            Self::Unknown => "작업에 실패했습니다.",
        }
    }
}

impl From<AppError> for Problem {
    fn from(error: AppError) -> Self {
        if let AppError::InternalError(source) = &error {
            tracing::error!(error = source.as_ref() as &dyn std::error::Error, "an action on a page failed");
        }
        let code = error.code();
        match error {
            AppError::Forbidden => Self::Forbidden,
            AppError::ValidationError(_) => Self::Validation,
            AppError::AiCredentialsInvalid(_) => Self::AiCredentialsInvalid,
            AppError::AiReauthRequired(_) => Self::AiReauthRequired,
            AppError::ServiceNotConfigured => Self::NotConfigured,
            _ if code.ends_with("NOT_FOUND") => Self::NotFound,
            _ if [
                "CONFLICT",
                "DUPLICATE",
                "HAS_EVENTS",
                "CIRCULAR_REF",
                "QUOTA_EXCEEDED",
                "LIMIT_EXCEEDED",
            ]
            .iter()
            .any(|ending| code.ends_with(ending)) =>
            {
                Self::Conflict
            }
            _ => Self::Unknown,
        }
    }
}

impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        AppError::from(error).into()
    }
}

/// The page that is being shown and the user who looks at it.
pub struct Page {
    pub site: Site,
    pub user: User,
    pub filters: Filters,
    csrf_token: String,
    theme: Option<&'static str>,
    revealed: Option<String>,
    /// The path for which a revealed secret was shown, so that it is never shown again.
    forgets_revealed_at: Option<&'static str>,
    saved_message: &'static str,
}

/// A page that only administrators may see. Everyone else is sent to the login.
pub struct AdminPage(pub Page);

/// A page for every signed-in user.
pub struct ManagePage(pub Page);

/// The heading of a page and its place in the navigation.
#[derive(Default)]
pub struct Heading<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub path: &'a str,
    /// Links to the pages above this one.
    pub parents: &'a [(&'a str, &'a str)],
    /// What to call this page after the links to the pages above it, if not by its title.
    pub name: Option<&'a str>,
}

/// A button that changes something.
#[derive(Default)]
pub struct Action<'a> {
    pub path: String,
    pub label: &'a str,
    pub is_destructive: bool,
    /// Asked before the change. Destructive actions always ask.
    pub question: Option<&'a str>,
    pub fields: &'a [(&'a str, &'a str)],
    /// The page to show afterwards.
    pub return_to: Option<&'a str>,
}

fn redirect(status: StatusCode, location: &str) -> Response {
    (status, [(LOCATION, location)]).into_response()
}

pub fn see_other(location: &str) -> Response {
    redirect(StatusCode::SEE_OTHER, location)
}

/// Returns to a page that tells how an action went.
pub fn finish(path: &str, outcome: Result<(), Problem>) -> Response {
    let separator = if path.contains('?') { '&' } else { '?' };
    match outcome {
        Ok(()) => see_other(&format!("{path}{separator}flash=ok")),
        Err(problem) => {
            let code: &str = problem.into();
            see_other(&format!("{path}{separator}flash=err&code={code}"))
        }
    }
}

fn cookie(name: &str, value: &str, seconds: u32, path: &str, is_hidden: bool) -> HeaderValue {
    let value = utf8_percent_encode(value, COMPONENT);
    let hidden = if is_hidden { " HttpOnly;" } else { "" };
    let cookie = format!("{name}={value}; Max-Age={seconds}; Path={path};{hidden} Secure; SameSite=Lax");
    HeaderValue::from_str(&cookie).expect("escaped values are valid")
}

/// Returns to a page that shows a secret once.
pub fn reveal(path: &str, secret: &str) -> Response {
    let cookie = cookie(REVEAL_COOKIE, secret, REVEAL_SECONDS, path, true);
    (
        StatusCode::SEE_OTHER,
        [
            (LOCATION, HeaderValue::from_str(path).expect("paths are valid")),
            (SET_COOKIE, cookie),
        ],
    )
        .into_response()
}

/// Remembers whether pages are dark.
pub fn choose_theme(site: Site, filters: &Filters) -> Response {
    let theme = if filters.text("to") == Some("light") { "light" } else { "dark" };
    let mut response = see_other(site.own_path(filters.text("returnTo"), site.root()));
    let cookie = cookie(site.theme_cookie(), theme, THEME_SECONDS, site.root(), false);
    response.headers_mut().insert(SET_COOKIE, cookie);
    response
}

fn read_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = headers.get_all("cookie").iter().filter_map(|header| header.to_str().ok());
    let value = cookies
        .flat_map(|header| header.split(';'))
        .find_map(|cookie| cookie.trim().strip_prefix(name)?.strip_prefix('='))?;
    Some(percent_decode_str(value).decode_utf8_lossy().into_owned())
}

fn is_active(current: &str, path: &str, root: &str) -> bool {
    current == path || (path != root && current.strip_prefix(path).is_some_and(|rest| rest.starts_with('/')))
}

/// The frame of small pages without navigation, such as the login.
pub fn card(site: Site, title: &str, content: &Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="ko" {
            head {
                meta charset="UTF-8";
                meta name="viewport" content="width=device-width, initial-scale=1.0";
                meta name="robots" content="noindex,nofollow";
                title { (title) }
                link rel="icon" href="/favicon.ico";
                link rel="stylesheet" href={ (site.root()) "/styles.css" };
            }
            body {
                div.login-shell {
                    div.login-card { (content) }
                }
            }
        }
    }
}

fn forbidden(user: &User) -> Response {
    let content = html! {
        div.login-title { "접근 권한 없음" }
        p.login-sub { (user.email) " 계정에는 어드민 권한이 없습니다." }
        a.btn.outline href="/" { "홈으로" }
    };
    (StatusCode::FORBIDDEN, card(Site::Admin, "Forbidden", &content)).into_response()
}

impl Page {
    async fn open(parts: &mut Parts, state: &AppState, site: Site) -> Result<Self, Response> {
        let user = <Option<CurrentUser> as FromRequestParts<AppState>>::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let Some(user) = user else {
            let OriginalUri(here) = OriginalUri::from_request_parts(parts, state)
                .await
                .unwrap_or_else(|never| match never {});
            let here = here.path_and_query().map_or("", |here| here.as_str());
            let next = utf8_percent_encode(here, COMPONENT);
            return Err(see_other(&format!("{}/login?next={next}", site.root())));
        };
        parts.extensions.insert(user.clone());
        if site == Site::Admin && !user.is_admin() {
            return Err(forbidden(&user.0));
        }
        let theme = read_cookie(&parts.headers, site.theme_cookie());
        Ok(Self {
            site,
            csrf_token: state.csrf.token(&user.0.id),
            user: user.0,
            filters: Filters::parse(parts.uri.query()),
            theme: ["light", "dark"].into_iter().find(|name| theme.as_deref() == Some(name)),
            revealed: read_cookie(&parts.headers, REVEAL_COOKIE).filter(|secret| !secret.is_empty()),
            forgets_revealed_at: None,
            saved_message: SAVED,
        })
    }

    /// Changes what the page says after an action has succeeded.
    pub fn saying(self, saved_message: &'static str) -> Self {
        Self { saved_message, ..self }
    }

    /// Takes the secret that the last action has created for the page at the given path.
    pub fn take_revealed(&mut self, path: &'static str) -> Option<String> {
        let revealed = self.revealed.take()?;
        self.forgets_revealed_at = Some(path);
        Some(revealed)
    }

    fn notice(&self) -> Option<Notice> {
        match self.filters.text("flash")? {
            "ok" => Some(Notice {
                is_failure: false,
                message: self.saved_message,
            }),
            "err" => {
                let problem = self.filters.text("code").and_then(|code| code.parse().ok());
                Some(Notice {
                    is_failure: true,
                    message: problem.unwrap_or(Problem::Unknown).message(),
                })
            }
            _ => None,
        }
    }

    /// The part of every form that proves where it comes from.
    pub fn csrf_field(&self) -> Html {
        html! { input type="hidden" name=(csrf::FIELD) value=(self.csrf_token); }
    }

    pub fn action(&self, action: &Action<'_>) -> Html {
        let question = action.question.or(action.is_destructive.then_some(CONFIRM_DESTRUCTIVE));
        html! {
            form method="post" action=(action.path) data-confirm=[question] {
                (self.csrf_field())
                @for (name, value) in action.fields {
                    input type="hidden" name=(name) value=(value);
                }
                @if let Some(return_to) = action.return_to {
                    input type="hidden" name="returnTo" value=(return_to);
                }
                button class={ "btn sm " (if action.is_destructive { "destructive" } else { "outline" }) } type="submit" { (action.label) }
            }
        }
    }

    pub fn show(&self, heading: &Heading<'_>, content: &Html) -> Response {
        let page = html! {
            (DOCTYPE)
            html lang="ko" data-theme=[self.theme] {
                head {
                    meta charset="UTF-8";
                    meta name="viewport" content="width=device-width, initial-scale=1.0";
                    meta name="robots" content="noindex,nofollow";
                    title { (heading.title) " · " (self.site.name()) }
                    link rel="icon" href="/favicon.ico";
                    link rel="stylesheet" href={ (self.site.root()) "/styles.css" };
                }
                body {
                    div.app {
                        (self.sidebar(heading.path))
                        main.main {
                            (self.top_bar(heading))
                            section.section {
                                @if !heading.parents.is_empty() { (parents(heading)) }
                                header.section-head {
                                    h1.section-title { (heading.title) }
                                    @if !heading.subtitle.is_empty() { p.section-sub { (heading.subtitle) } }
                                }
                                @if let Some(notice) = self.notice() {
                                    div class={ "banner " (if notice.is_failure { "err" } else { "ok" }) }
                                        role=(if notice.is_failure { "alert" } else { "status" }) { (notice.message) }
                                }
                                (content)
                            }
                        }
                    }
                    script { (Html::from_already_escaped_const(CONFIRM_SCRIPT)) }
                }
            }
        };
        let mut response = page.into_response();
        if let Some(path) = self.forgets_revealed_at {
            let cookie = HeaderValue::from_str(&format!("{REVEAL_COOKIE}=; Max-Age=0; Path={path}")).expect("paths are valid");
            response.headers_mut().insert(SET_COOKIE, cookie);
        }
        response
    }

    fn sidebar(&self, current: &str) -> Html {
        let root = self.site.root();
        html! {
            aside.sidebar aria-label={ (self.site.name()) " navigation" } {
                a.sidebar-brand href=(root) { (self.site.brand()) }
                @for (title, links) in self.site.navigation() {
                    div {
                        div.sidebar-group { (title) }
                        @for (path, label) in *links {
                            a.sidebar-link.active[is_active(current, path, root)] href=(path) { (label) }
                        }
                    }
                }
            }
        }
    }

    fn top_bar(&self, heading: &Heading<'_>) -> Html {
        let (next, label) = if self.theme == Some("dark") {
            ("light", "라이트 모드")
        } else {
            ("dark", "다크 모드")
        };
        let return_to = utf8_percent_encode(heading.path, COMPONENT);
        let role = self.user.role.as_deref().unwrap_or("user");
        html! {
            div.topbar {
                span.topbar-title { (heading.title) }
                span.topbar-user {
                    a.btn.ghost.sm.theme-toggle href={ (self.site.root()) "/theme?to=" (next) "&returnTo=" (return_to) } aria-label="테마 전환" {
                        (label)
                    }
                    span { (self.user.email) }
                    span class={ "badge " (if role == "admin" { "destructive" } else { "secondary" }) } { (role) }
                }
            }
        }
    }
}

fn parents(heading: &Heading<'_>) -> Html {
    html! {
        nav.crumbs aria-label="Breadcrumb" {
            @for (path, label) in heading.parents {
                span {
                    a href=(path) { (label) }
                    span.sep { " / " }
                }
            }
            span { span { (heading.name.unwrap_or(heading.title)) } }
        }
    }
}

impl FromRequestParts<AppState> for AdminPage {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        Page::open(parts, state, Site::Admin).await.map(Self)
    }
}

impl FromRequestParts<AppState> for ManagePage {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        Page::open(parts, state, Site::Manage).await.map(Self)
    }
}

/// The fields of a form that was sent from one of our pages to the user who sends it.
pub struct Form {
    fields: Vec<(String, String)>,
    pub files: Vec<UploadedPart>,
}

/// A file in a form.
pub struct UploadedPart {
    pub field: String,
    pub name: String,
    pub mime_type: String,
    pub content: axum::body::Bytes,
}

impl Form {
    pub fn text(&self, name: &str) -> Option<&str> {
        let (_, value) = self.fields.iter().find(|(key, _)| key == name)?;
        Some(value.trim()).filter(|value| !value.is_empty())
    }

    /// Reads a field as it was sent, including spaces around it.
    pub fn raw(&self, name: &str) -> Option<&str> {
        let (_, value) = self.fields.iter().find(|(key, _)| key == name)?;
        Some(value)
    }

    pub fn number<T: std::str::FromStr>(&self, name: &str) -> Option<T> {
        self.text(name)?.parse().ok()
    }

    pub fn is_checked(&self, name: &str) -> bool {
        matches!(self.text(name), Some("true" | "on" | "1"))
    }

    /// The page to show after the action.
    pub fn return_to<'a>(&'a self, site: Site, fallback: &'a str) -> &'a str {
        site.own_path(self.raw("returnTo"), fallback)
    }

    async fn read(request: Request, state: &AppState) -> Result<Self> {
        let is_multipart = request
            .headers()
            .get(CONTENT_TYPE)
            .is_some_and(|kind| kind.as_bytes().starts_with(b"multipart/form-data"));
        if !is_multipart {
            let body = axum::body::Bytes::from_request(request, state)
                .await
                .map_err(|_| AppError::PayloadTooLarge)?;
            return Ok(Self {
                fields: form_urlencoded::parse(&body).into_owned().collect(),
                files: Vec::new(),
            });
        }
        let invalid = |error: axum::extract::multipart::MultipartError| AppError::ValidationError(error.body_text());
        let mut multipart = Multipart::from_request(request, state)
            .await
            .map_err(|rejection| AppError::ValidationError(rejection.body_text()))?;
        let mut form = Self {
            fields: Vec::new(),
            files: Vec::new(),
        };
        while let Some(part) = multipart.next_field().await.map_err(invalid)? {
            let field = part.name().unwrap_or_default().to_owned();
            match part.file_name().map(str::to_owned) {
                Some(name) => form.files.push(UploadedPart {
                    field,
                    name,
                    mime_type: part.content_type().unwrap_or_default().to_owned(),
                    content: part.bytes().await.map_err(invalid)?,
                }),
                None => form.fields.push((field, part.text().await.map_err(invalid)?)),
            }
        }
        Ok(form)
    }
}

impl FromRequest<AppState> for Form {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Response> {
        let (mut parts, body) = request.into_parts();
        let user = <Option<CurrentUser> as FromRequestParts<AppState>>::from_request_parts(&mut parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let form = Self::read(Request::from_parts(parts, body), state)
            .await
            .map_err(IntoResponse::into_response)?;
        let token = form.raw(csrf::FIELD).unwrap_or_default();
        if user.is_some_and(|user| state.csrf.is_valid(token, &user.0.id)) {
            return Ok(form);
        }
        let mut response = (StatusCode::FORBIDDEN, "CSRF token mismatch").into_response();
        response.extensions_mut().insert(ErrorReport::for_status(StatusCode::FORBIDDEN));
        Err(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_the_current_page() {
        assert!(is_active("/admin", "/admin", "/admin"));
        assert!(!is_active("/admin/users", "/admin", "/admin"));
        assert!(is_active("/admin/users/1", "/admin/users", "/admin"));
        assert!(!is_active("/admin/usersx", "/admin/users", "/admin"));
    }

    #[test]
    fn stays_on_the_same_site() {
        assert_eq!(Site::Admin.own_path(Some("/admin/users?page=2"), "/admin"), "/admin/users?page=2");
        for path in [Some("https://evil.test"), Some("/manage"), None] {
            assert_eq!(Site::Admin.own_path(path, "/admin"), "/admin");
        }
    }

    #[test]
    fn reads_cookies() {
        let mut headers = HeaderMap::new();
        headers.insert("cookie", "a=1; hub_reveal=%ED%82%A4; ab=2".parse().unwrap());
        assert_eq!(read_cookie(&headers, "hub_reveal").as_deref(), Some("키"));
        assert_eq!(read_cookie(&headers, "hub").as_deref(), None);
    }

    #[test]
    fn explains_problems() {
        assert_eq!(Problem::from(AppError::MailAccountNotFound), Problem::NotFound);
        assert_eq!(Problem::from(AppError::DriveFolderNameDuplicate), Problem::Conflict);
        assert_eq!("connection_failed".parse(), Ok(Problem::ConnectionFailed));
    }
}
