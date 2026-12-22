use std::convert::Infallible;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};

/// The address chain reported by the reverse proxy, stored with logs.
pub struct ForwardedFor(pub Option<String>);

impl ForwardedFor {
    /// The address of the client itself, which comes first in the chain.
    pub fn address(&self) -> &str {
        let first = self.0.as_deref().and_then(|chain| chain.split(',').next()).map(str::trim);
        first.filter(|address| !address.is_empty()).unwrap_or("unknown")
    }

    pub fn from_headers(headers: &HeaderMap) -> Self {
        let read = |name| headers.get(name)?.to_str().ok().map(str::to_owned);
        Self(read("x-forwarded-for").or_else(|| read("x-real-ip")))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ForwardedFor {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(Self::from_headers(&parts.headers))
    }
}
