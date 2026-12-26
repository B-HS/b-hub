//! Where requests with a cookie may come from.

use axum::http::{
    HeaderMap, Method,
    header::{CONTENT_TYPE, ORIGIN},
};

use super::{
    Rbms, bearer_token,
    error::{Code, RbmsError, Result},
};
use crate::{
    AppState,
    site::{SiteAddress, SiteApp},
};

const JSON: &str = "application/json";

/// Where the pages of this application are.
pub fn address(state: &AppState) -> Result<&SiteAddress> {
    state.sites.at(Rbms::SITE).ok_or_else(|| Code::ServiceNotConfigured.into())
}

/// Keeps other sites from changing something with the cookie of a visitor, whatever else the request has. The game sends neither a
/// cookie nor an origin.
pub fn check_origin(address: &SiteAddress, method: &Method, headers: &HeaderMap) -> Result<()> {
    if method.is_safe() {
        return Ok(());
    }
    let has_cookie = address.session_cookie().read(headers).is_some();
    if has_cookie || headers.contains_key(ORIGIN) && bearer_token(headers).is_none() {
        require_own_page(address, headers)
    } else {
        Ok(())
    }
}

/// Accepts nothing but the pages of this application, even without a cookie. Somebody else's page could otherwise sign visitors in
/// to an account that is not theirs.
pub fn require_own_page(address: &SiteAddress, headers: &HeaderMap) -> Result<()> {
    if address.is_origin_of(headers, false) {
        Ok(())
    } else {
        Err(Code::Forbidden.into())
    }
}

/// Refuses passwords from forms, which every page can send anywhere without asking.
pub fn require_json(headers: &HeaderMap) -> Result<()> {
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let (essence, _) = content_type.split_once(';').unwrap_or((content_type, ""));
    if essence.trim().eq_ignore_ascii_case(JSON) {
        Ok(())
    } else {
        Err(RbmsError::invalid("body", "the body must be sent as application/json"))
    }
}
