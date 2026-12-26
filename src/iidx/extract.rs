//! What handlers of this application take from a request. All of these fail in its own words.

use axum::{
    RequestExt,
    body::Bytes,
    extract::{FromRef, FromRequest, FromRequestParts, OptionalFromRequestParts, Request},
    http::{
        HeaderMap, StatusCode,
        header::{CONTENT_TYPE, ORIGIN},
        request::Parts,
    },
    response::{IntoResponse, Response},
};
use chrono::TimeDelta;
use garde::Validate;
use serde::de::{DeserializeOwned, IgnoredAny};

use super::{
    Account, Iidx,
    error::{IidxError, Result},
    import::Channel,
};
use crate::{
    AppState,
    access::{Action, Resource},
    domain::Domain,
    extract::{SiteAccount, parse_json},
    heavy::{self, Lane},
    site::Site,
    site_session::{SignedIn, Visitor},
    time::Timestamp,
};

const JSON: &str = "application/json";
const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
/// Whose page a request comes from. Another tab may have signed in as somebody else meanwhile.
const VIEWER_HEADER: &str = "x-viewer-id";
/// Set by a page that got the records from the extension and not from a file.
const CHANNEL_HEADER: &str = "x-import-channel";
const EXTENSION_CHANNEL: &str = "extension";
/// How long after signing in somebody may change what keeps others out.
const FRESH_FOR: TimeDelta = TimeDelta::days(1);

/// Somebody who is signed in and has an account. Use `Option` where signing in is optional.
///
/// Requests that change something only count when they come from the site itself, which is checked first.
pub struct IidxViewer {
    pub account: Account,
    /// Never set for somebody who signed in with a password.
    pub is_admin: bool,
}

/// Somebody who changes something, from a page that was shown to the same account.
pub struct IidxWriter(pub IidxViewer);

/// Somebody who hands over records of the game, from a page or from a browser extension that may do it itself.
pub struct Importer {
    pub account: Account,
    pub channel: Channel,
}

/// An administrator who changes something.
pub struct IidxAdmin(#[allow(dead_code, reason = "no route tells administrators apart yet")] pub Account);

/// Somebody who came through the hub, even without an account. Their page may say which user of the hub it was shown to.
pub struct HubSession(pub Visitor);

/// The same for changes of an account, whose page may also say which one it was shown to.
pub struct HubOwner(pub HubSession);

/// A JSON body that was read and passed its rules.
pub struct IidxJson<T>(pub T);

/// The same for a body that is so large that reading it would keep others waiting.
pub struct LargeIidxJson<T>(pub T);

impl From<SiteAccount<Iidx>> for Option<IidxViewer> {
    fn from(SiteAccount { account, signed_in }: SiteAccount<Iidx>) -> Self {
        let is_admin = matches!(&signed_in, SignedIn::Hub(visitor) if visitor.can(Resource::Iidx, Action::Write));
        account.map(|account| IidxViewer { account, is_admin })
    }
}

impl OptionalFromRequestParts<AppState> for IidxViewer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Option<Self>, Response> {
        let found = <SiteAccount<Iidx> as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        Ok(found.and_then(Into::into))
    }
}

impl FromRequestParts<AppState> for IidxViewer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        <Self as OptionalFromRequestParts<AppState>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| IidxError::AuthRequired.into_response())
    }
}

/// A page that does not say whom it was shown to is let through, as in the original.
fn check_viewer(headers: &HeaderMap, account: Option<&Account>) -> Result<()> {
    match headers.get(VIEWER_HEADER) {
        Some(viewer) if account.is_none_or(|account| viewer != account.id.as_str()) => Err(IidxError::ViewerChanged),
        _ => Ok(()),
    }
}

impl FromRequestParts<AppState> for IidxWriter {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let viewer = <IidxViewer as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        check_viewer(&parts.headers, Some(&viewer.account)).map_err(IntoResponse::into_response)?;
        Ok(Self(viewer))
    }
}

impl FromRequestParts<AppState> for Importer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let origin = parts
            .headers
            .get(ORIGIN)
            .and_then(|origin| origin.to_str().ok())
            .unwrap_or_default();
        let is_extension = Iidx::from_ref(state).extension_origins.contain(origin);
        if is_extension && let Some(address) = state.sites.at(Site::Iidx) {
            // From here on it counts as a page of the site, whose cookie it sends.
            let origin = address.page(None).origin().ascii_serialization();
            let origin = origin.parse().expect("an origin can be sent as a header");
            parts.headers.insert(ORIGIN, origin);
        }
        let is_from_extension = is_extension
            || parts
                .headers
                .get(CHANNEL_HEADER)
                .is_some_and(|channel| channel == EXTENSION_CHANNEL);
        let IidxWriter(viewer) = <IidxWriter as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        Ok(Self {
            account: viewer.account,
            channel: if is_from_extension { Channel::Extension } else { Channel::File },
        })
    }
}

impl FromRequestParts<AppState> for IidxAdmin {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let viewer = <IidxViewer as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        if !viewer.is_admin {
            return Err(IidxError::AdminRequired.into_response());
        }
        check_viewer(&parts.headers, Some(&viewer.account)).map_err(IntoResponse::into_response)?;
        Ok(Self(viewer.account))
    }
}

impl FromRequestParts<AppState> for HubSession {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let found = <SiteAccount<Iidx> as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        Self::check(parts, found.signed_in).map_err(IntoResponse::into_response)
    }
}

impl FromRequestParts<AppState> for HubOwner {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let found = <SiteAccount<Iidx> as FromRequestParts<AppState>>::from_request_parts(parts, state).await?;
        let session = HubSession::check(parts, found.signed_in).map_err(IntoResponse::into_response)?;
        check_viewer(&parts.headers, found.account.as_ref()).map_err(IntoResponse::into_response)?;
        Ok(Self(session))
    }
}

impl HubSession {
    fn check(parts: &Parts, signed_in: SignedIn) -> Result<Self> {
        let visitor = signed_in.into_visitor().ok_or(IidxError::HubSessionRequired)?;
        if visitor.is_replaced(Site::Iidx, &parts.headers) {
            return Err(IidxError::ViewerChanged);
        }
        Ok(Self(visitor))
    }

    /// Only somebody who has just proved who they are may change who else gets into an account.
    pub fn require_fresh(&self) -> Result<()> {
        if Timestamp::now() - self.0.signed_in_at < FRESH_FOR {
            Ok(())
        } else {
            Err(IidxError::SessionNotFresh)
        }
    }
}

impl<T: DeserializeOwned + Validate<Context = ()>> FromRequest<AppState> for IidxJson<T> {
    type Rejection = IidxError;

    async fn from_request(request: Request, _: &AppState) -> Result<Self> {
        if !is_json(request.headers()) {
            return Err(IidxError::UnsupportedMediaType);
        }
        parse(&read_bytes(request).await?).map(Self)
    }
}

impl<T: DeserializeOwned + Validate<Context = ()> + Send + 'static> FromRequest<AppState> for LargeIidxJson<T> {
    type Rejection = IidxError;

    async fn from_request(request: Request, _: &AppState) -> Result<Self> {
        if !is_json(request.headers()) {
            return Err(IidxError::UnsupportedMediaType);
        }
        let body = read_bytes(request).await?;
        heavy::run(Domain::Iidx, Lane::Shared, move || parse(&body)).await?.map(Self)
    }
}

pub fn is_json(headers: &HeaderMap) -> bool {
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let (essence, _) = content_type.split_once(';').unwrap_or((content_type, ""));
    essence.trim().eq_ignore_ascii_case(JSON)
}

/// Reads a body up to the limit of its route.
pub async fn read_bytes(request: Request) -> Result<Bytes> {
    request.extract::<Bytes, _>().await.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            IidxError::PayloadTooLarge
        } else {
            IidxError::MalformedJson
        }
    })
}

/// Tells what is no JSON at all from what only breaks a rule.
fn parse<T: DeserializeOwned + Validate<Context = ()>>(body: &[u8]) -> Result<T> {
    let body = body.strip_prefix(BYTE_ORDER_MARK).unwrap_or(body);
    parse_json(body).map_err(|_| {
        let is_readable = str::from_utf8(body).is_ok_and(|body| serde_json::from_str::<IgnoredAny>(body).is_ok());
        if is_readable {
            IidxError::InvalidInput
        } else {
            IidxError::MalformedJson
        }
    })
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, extract::DefaultBodyLimit};

    use super::*;
    use crate::iidx::{
        input::NewName,
        testing::{ADMIN, IidxServer, OWNER, Request as Sent},
    };

    #[test]
    fn tells_what_cannot_be_read_from_what_is_wrong() {
        let code = |body: &[u8]| parse::<NewName>(body).map(|name| name.name).map_err(|error| error.code());
        assert_eq!(code("\u{feff}{\"name\":\" 이름 \"}".as_bytes()).as_deref(), Ok("이름"));
        for body in ["", "{", "{bad", "{\"name\":\"a\"} x", "nul"] {
            assert_eq!(code(body.as_bytes()), Err("MALFORMED_JSON"), "{body}");
        }
        assert_eq!(code(b"{\"name\":\"\xff\"}"), Err("MALFORMED_JSON"));
        let long = format!(r#"{{"name":"{}"}}"#, "가".repeat(41));
        for body in [
            "null",
            "[]",
            r#"["name"]"#,
            "{}",
            r#"{"name":1}"#,
            r#"{"name":" 　"}"#,
            r#"{"name":"a","more":1}"#,
            &long,
        ] {
            assert_eq!(code(body.as_bytes()), Err("INVALID_INPUT"), "{body}");
        }
        assert!(code(format!(r#"{{"name":" {} "}}"#, "가".repeat(40)).as_bytes()).is_ok());
        assert!(code(format!(r#"{{"name":"{}"}}"#, "😀".repeat(40)).as_bytes()).is_ok());
        assert_eq!(
            code(format!(r#"{{"name":"{}"}}"#, "😀".repeat(41)).as_bytes()),
            Err("INVALID_INPUT")
        );
    }

    #[tokio::test]
    async fn guards_check_in_the_order_of_the_original() {
        let server = Box::pin(IidxServer::start("iidx_guards")).await;
        let page = server.sign_in(OWNER).await;
        let admin_page = server.sign_in(ADMIN).await;
        let write = || Sent::post("/records");
        for (request, writer, admin) in [
            (write(), Some("ORIGIN_NOT_ALLOWED"), Some("ORIGIN_NOT_ALLOWED")),
            (write().session(&page), Some("ORIGIN_NOT_ALLOWED"), Some("ORIGIN_NOT_ALLOWED")),
            (
                write().session(&page).header("origin", "https://evil.example.test"),
                Some("ORIGIN_NOT_ALLOWED"),
                Some("ORIGIN_NOT_ALLOWED"),
            ),
            (write().on_page(), Some("AUTH_REQUIRED"), Some("AUTH_REQUIRED")),
            (write().on_page().session("unknown"), Some("AUTH_REQUIRED"), Some("AUTH_REQUIRED")),
            // Neither the cookie of another application nor that of the hub counts.
            (
                write().on_page().header("cookie", &format!("__Host-rbms.session={page}")),
                Some("AUTH_REQUIRED"),
                Some("AUTH_REQUIRED"),
            ),
            (write().on_page().session(&page), None, Some("ADMIN_REQUIRED")),
            (
                write().on_page().session(&page).header("x-viewer-id", OWNER),
                None,
                Some("ADMIN_REQUIRED"),
            ),
            (
                write().on_page().session(&page).header("x-viewer-id", ADMIN),
                Some("VIEWER_CHANGED"),
                Some("ADMIN_REQUIRED"),
            ),
            // The password of an account makes nobody an administrator, even if its user is one.
            (write().on_page().session(&admin_page), None, Some("ADMIN_REQUIRED")),
            (write().on_page().session("hub-admin"), None, None),
            (
                write().on_page().session("hub-admin").header("x-viewer-id", OWNER),
                Some("VIEWER_CHANGED"),
                Some("VIEWER_CHANGED"),
            ),
            (write().on_page().session("hub-other"), Some("AUTH_REQUIRED"), Some("AUTH_REQUIRED")),
            (
                write().on_page().session("hub-looking"),
                Some("IMPERSONATING"),
                Some("IMPERSONATING"),
            ),
        ] {
            assert_eq!(server.refusal_of::<IidxWriter>(&request).await.as_deref(), writer, "{request:?}");
            assert_eq!(server.refusal_of::<IidxAdmin>(&request).await.as_deref(), admin, "{request:?}");
        }
        // Reading takes no origin.
        assert_eq!(server.refusal_of::<IidxViewer>(&Sent::get("/records").session(&page)).await, None);
        assert_eq!(
            server.refusal_of::<IidxViewer>(&Sent::get("/records").session("hub-looking")).await,
            None
        );
        server.server.state.app_databases.iidx.close().await;
        assert_eq!(
            server.refusal_of::<IidxWriter>(&write().on_page().session(&page)).await.as_deref(),
            Some("AUTH_UNAVAILABLE")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn reads_bodies_up_to_a_limit() {
        for (content_type, body, expected) in [
            ("application/json", "{}", Ok(())),
            ("Application/JSON; charset=utf-8", "{}", Ok(())),
            ("text/plain", "{}", Err("UNSUPPORTED_MEDIA_TYPE")),
            ("", "{}", Err("UNSUPPORTED_MEDIA_TYPE")),
            ("application/json", "{         }", Err("PAYLOAD_TOO_LARGE")),
        ] {
            let mut request = Request::new(Body::from(body));
            request.headers_mut().insert(CONTENT_TYPE, content_type.parse().unwrap());
            DefaultBodyLimit::max(8).apply(&mut request);
            let read = if is_json(request.headers()) {
                read_bytes(request).await.map(drop)
            } else {
                Err(IidxError::UnsupportedMediaType)
            };
            assert_eq!(read.map_err(|error| error.code()), expected, "{content_type} {body}");
        }
    }
}
