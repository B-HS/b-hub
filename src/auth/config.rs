use url::Url;

use super::ProviderId;
use crate::{console::Console, site::Sites, user_cleanup::UserCleanups};

/// Where the endpoints are mounted below the base address.
pub const BASE_PATH: &str = "/api/auth";

#[derive(Clone)]
pub struct AuthConfig {
    /// The public address of the server. Cookies are marked as secure when it uses HTTPS.
    pub base_url: Url,
    /// Signs cookies.
    pub secret: String,
    /// Shares cookies between all hosts below this domain.
    pub cookie_domain: Option<String>,
    /// Sites at or below these domains may use the endpoints with cookies and receive users after signing in.
    pub trusted_domains: Vec<String>,
    /// Additional complete origins whose users may sign in. Without a shared domain they also stand for the sites that manage a part
    /// of the hub, as local development servers do.
    pub trusted_origins: Vec<Url>,
    /// Receives users who did not say where to go, and may manage the hub.
    pub console: Console,
    pub github: Option<ProviderCredentials>,
    pub google: Option<ProviderCredentials>,
    /// The sites that users are handed over to once they are signed in here.
    pub sites: Sites,
    /// What else has to be done before a user is deleted.
    pub user_cleanups: UserCleanups,
}

#[derive(Clone)]
pub struct ProviderCredentials {
    pub client_id: String,
    pub client_secret: String,
    /// Permissions to ask for in addition to those needed to sign in.
    pub scopes: Vec<String>,
}

impl AuthConfig {
    pub fn credentials(&self, provider: ProviderId) -> Option<&ProviderCredentials> {
        match provider {
            ProviderId::Github => self.github.as_ref(),
            ProviderId::Google => self.google.as_ref(),
        }
    }

    pub fn uses_https(&self) -> bool {
        self.base_url.scheme() == "https"
    }

    /// The address of one of the endpoints.
    pub fn endpoint(&self, path: &str) -> Url {
        let mut url = self.base_url.clone();
        url.set_path(&format!("{BASE_PATH}{path}"));
        url
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::AppConfigs;

    pub fn config() -> AuthConfig {
        AuthConfig {
            base_url: "https://api.example.test".parse().unwrap(),
            secret: "test-secret".to_owned(),
            cookie_domain: Some(".example.test".to_owned()),
            trusted_domains: vec!["example.test".to_owned()],
            trusted_origins: vec!["http://localhost:3000".parse().unwrap()],
            console: Console::default(),
            github: None,
            google: None,
            sites: Sites::new(&AppConfigs::default()),
            user_cleanups: UserCleanups::default(),
        }
    }
}
