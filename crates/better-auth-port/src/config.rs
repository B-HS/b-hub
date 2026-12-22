use url::Url;

use crate::{AccessControl, ProviderId};

/// Where the endpoints are mounted below the base address.
pub(crate) const BASE_PATH: &str = "/api/auth";

pub struct AuthConfig {
    /// The public address of the server. Cookies are marked as secure when it uses HTTPS.
    pub base_url: Url,
    /// Signs cookies.
    pub secret: String,
    /// Shares cookies between all hosts below this domain.
    pub cookie_domain: Option<String>,
    /// Sites below these domains may use the endpoints with cookies and receive users after signing in.
    pub trusted_domains: Vec<String>,
    /// Additional complete origins, such as a local development server.
    pub trusted_origins: Vec<Url>,
    pub github: Option<ProviderCredentials>,
    pub google: Option<ProviderCredentials>,
    /// Decides who may administrate users.
    pub access: AccessControl,
}

#[derive(Clone)]
pub struct ProviderCredentials {
    pub client_id: String,
    pub client_secret: String,
    /// Permissions to ask for in addition to those needed to sign in.
    pub scopes: Vec<String>,
}

impl AuthConfig {
    pub(crate) fn credentials(&self, provider: ProviderId) -> Option<&ProviderCredentials> {
        match provider {
            ProviderId::Github => self.github.as_ref(),
            ProviderId::Google => self.google.as_ref(),
        }
    }

    pub(crate) fn uses_https(&self) -> bool {
        self.base_url.scheme() == "https"
    }

    /// The address of one of the endpoints.
    pub(crate) fn endpoint(&self, path: &str) -> Url {
        let mut url = self.base_url.clone();
        url.set_path(&format!("{BASE_PATH}{path}"));
        url
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn config() -> AuthConfig {
        AuthConfig {
            base_url: "https://api.example.test".parse().unwrap(),
            secret: "test-secret".to_owned(),
            cookie_domain: Some(".example.test".to_owned()),
            trusted_domains: vec!["example.test".to_owned()],
            trusted_origins: vec!["http://localhost:3000".parse().unwrap()],
            github: None,
            google: None,
            access: AccessControl::default(),
        }
    }
}
