use percent_encoding::utf8_percent_encode;
use strum::IntoStaticStr;

use crate::{
    auth::{INTERNAL_ERROR, STATE_MISMATCH, TOO_MANY_REQUESTS},
    uri::COMPONENT,
};

/// Installed applications wait for an address that begins like this.
const APP: &str = "lazyenvironment://auth";

/// Why nobody was signed in, in the codes that the installed applications show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum SignInFailure {
    OauthCodeMissing,
    OauthStateMismatch,
    OauthExchangeFailed,
    OauthProfileFailed,
    ServiceNotConfigured,
    InternalError,
}

impl SignInFailure {
    /// Finds the step that failed in the sign-in of the hub.
    pub fn of_hub(code: &str) -> Self {
        match code {
            STATE_MISMATCH | "cookies_blocked" => Self::OauthStateMismatch,
            // GitHub sent the user back without a code, mostly because they refused.
            "no_code"
            | "access_denied"
            | "invalid_request"
            | "invalid_scope"
            | "server_error"
            | "temporarily_unavailable"
            | "unauthorized_client"
            | "oauth_error" => Self::OauthCodeMissing,
            "invalid_code" => Self::OauthExchangeFailed,
            "provider_not_found" | "oauth_provider_not_found" => Self::ServiceNotConfigured,
            TOO_MANY_REQUESTS | INTERNAL_ERROR => Self::InternalError,
            // The hub knows who it is, but does not let them in.
            _ => Self::OauthProfileFailed,
        }
    }

    /// Leads back to the application, which tells the user.
    pub fn address(self) -> String {
        format!("{APP}#error={}", <&str>::from(self))
    }
}

/// Leads back to the application with what it needs from now on.
pub fn address_of_app(token: &str, login: &str) -> String {
    let encode = |value| utf8_percent_encode(value, COMPONENT);
    format!("{APP}#token={}&login={}", encode(token), encode(login))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leads_back_to_the_application() {
        assert_eq!(address_of_app("a.b-c_d", "octo"), "lazyenvironment://auth#token=a.b-c_d&login=octo");
        assert_eq!(
            address_of_app("t", "이름 & #1"),
            "lazyenvironment://auth#token=t&login=%EC%9D%B4%EB%A6%84%20%26%20%231"
        );
        for (code, expected) in [
            ("state_mismatch", "OAUTH_STATE_MISMATCH"),
            ("access_denied", "OAUTH_CODE_MISSING"),
            ("invalid_code", "OAUTH_EXCHANGE_FAILED"),
            ("email_not_found", "OAUTH_PROFILE_FAILED"),
            ("BANNED_USER", "OAUTH_PROFILE_FAILED"),
            ("provider_not_found", "SERVICE_NOT_CONFIGURED"),
            ("too_many_requests", "INTERNAL_ERROR"),
            ("internal_error", "INTERNAL_ERROR"),
        ] {
            let address = SignInFailure::of_hub(code).address();
            assert_eq!(address, format!("lazyenvironment://auth#error={expected}"));
        }
    }
}
