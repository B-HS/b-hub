use url::Url;

use crate::config::{ConfigError, optional};

/// The settings of this application. All of them are optional, so that only what needs a missing one is unavailable. The hub starts
/// without the application when one of them cannot be read.
#[derive(Default)]
#[allow(dead_code, reason = "the routes that need some of these are not written yet")]
pub struct RbmsConfig {
    /// Where visitors find the application. Addresses are made with it, because requests can claim any host.
    pub public_url: Option<Url>,
    /// The version that the game shows.
    pub server_version: Option<String>,
    /// Names the rules that decide which records are accepted. The game sends the records that were refused once more after it has
    /// changed, so it is no version of the hub.
    pub rules_version: Option<String>,
    /// Whether scores need the hash of the build that they were played with.
    pub is_build_hash_required: bool,
    /// The keys that wrap the keys for AI services, as JSON. Whoever uses them finds out whether they can be read.
    pub ai_credential_keks: Option<String>,
    pub ai_credential_kek_current: Option<String>,
    /// Where the match server is, and the key that its tickets are signed with. Matches are off while one of them is unusable.
    pub match_server_url: Option<String>,
    pub match_ticket_private_key: Option<String>,
}

impl RbmsConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            public_url: optional("RBMS_PUBLIC_URL")?,
            server_version: optional("RBMS_SERVER_VERSION")?,
            rules_version: optional("RBMS_RULES_VERSION")?,
            is_build_hash_required: flag("RBMS_REQUIRE_BUILD_HASH", optional("RBMS_REQUIRE_BUILD_HASH")?)?,
            ai_credential_keks: optional("RBMS_AI_CREDENTIAL_KEKS")?,
            ai_credential_kek_current: optional("RBMS_AI_CREDENTIAL_KEK_CURRENT")?,
            match_server_url: optional("RBMS_MATCH_SERVER_URL")?,
            match_ticket_private_key: optional("RBMS_MATCH_TICKET_PRIVATE_KEY")?,
        })
    }
}

fn flag(name: &'static str, value: Option<String>) -> Result<bool, ConfigError> {
    match value.unwrap_or_default().to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "" | "false" | "0" => Ok(false),
        _ => Err(ConfigError::Invalid(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_flags_like_the_original_server() {
        for (value, expected) in [
            (None, false),
            (Some("true"), true),
            (Some("1"), true),
            (Some("False"), false),
            (Some("0"), false),
        ] {
            assert_eq!(flag("FLAG", value.map(str::to_owned)).unwrap(), expected, "{value:?}");
        }
        assert!(flag("FLAG", Some("yes".to_owned())).is_err());
    }
}
