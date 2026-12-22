use better_auth_port::ProviderCredentials;
use serde::Deserialize;

use crate::outbound::Outbound;

pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// What Google sends when it renews the access to an account.
#[derive(Deserialize)]
pub struct Renewal {
    pub access_token: String,
    #[serde(default)]
    pub expires_in: u32,
}

/// Exchanges a refresh token for a new access token.
pub async fn renew(outbound: &Outbound, credentials: &ProviderCredentials, refresh_token: &str) -> reqwest::Result<Renewal> {
    outbound
        .post(TOKEN_URL)
        .form(&[
            ("client_id", credentials.client_id.as_str()),
            ("client_secret", credentials.client_secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}
