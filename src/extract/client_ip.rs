use std::convert::Infallible;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};

/// As much as the logs have room for.
const MAX_LENGTH: usize = 45;

/// The address chain reported by the reverse proxy, stored with logs.
pub struct ForwardedFor(pub Option<String>);

impl ForwardedFor {
    /// The address of the client itself, which comes first in the chain.
    pub fn address(&self) -> &str {
        self.0.as_deref().and_then(first_address).unwrap_or("unknown")
    }

    pub fn from_headers(headers: &HeaderMap) -> Self {
        let read = |name| {
            let chain = headers.get(name)?.to_str().ok()?;
            Some(chain.chars().take(MAX_LENGTH).collect())
        };
        Self(read("x-forwarded-for").or_else(|| read("x-real-ip")))
    }
}

/// The client is the first address that a chain of proxies reports.
pub fn first_address(chain: &str) -> Option<&str> {
    chain.split(',').next().map(str::trim).filter(|address| !address.is_empty())
}

impl<S: Send + Sync> FromRequestParts<S> for ForwardedFor {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(Self::from_headers(&parts.headers))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn takes_the_client_from_a_proxy_chain() {
        assert_eq!(first_address("203.0.113.1, 10.0.0.1"), Some("203.0.113.1"));
        assert_eq!(first_address(""), None);
    }

    #[test]
    fn keeps_as_much_of_the_chain_as_can_be_stored() {
        let read = |chain| {
            ForwardedFor::from_headers(&HeaderMap::from_iter([(
                "x-forwarded-for".parse().unwrap(),
                HeaderValue::from_static(chain),
            )]))
        };
        assert_eq!(read("203.0.113.1, 10.0.0.1").0.as_deref(), Some("203.0.113.1, 10.0.0.1"));
        let long = read("203.0.113.1, 198.51.100.100, 198.51.100.101, 198.51.100.102");
        assert_eq!(long.0.as_deref(), Some("203.0.113.1, 198.51.100.100, 198.51.100.101, "));
        assert_eq!(long.address(), "203.0.113.1");
    }
}
