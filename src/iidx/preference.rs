//! How somebody wants the table to look.

use garde::Validate;
use serde::{Deserialize, Serialize};

use super::{
    Iidx,
    error::{IidxError, Result},
    text::deserialize_name,
};
use crate::{error::is_missing_parent, javascript::number::deserialize_integer, time::Timestamp};

const MAX_LOGO_OPACITY: u8 = 100;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    user_id: String,
    preferences: Display,
}

#[derive(Clone, Debug, Deserialize, Serialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Display {
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    version_display: VersionDisplay,
    #[serde(deserialize_with = "deserialize_integer")]
    #[garde(range(max = MAX_LOGO_OPACITY))]
    logo_opacity: u8,
}

/// How a chart shows which version of the game it is from.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
enum VersionDisplay {
    Logo,
    Title,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            version_display: VersionDisplay::Logo,
            logo_opacity: 10,
        }
    }
}

impl Iidx {
    pub async fn preferences(&self, account_id: &str) -> Result<Preferences> {
        let preferences = sqlx::query_as!(
            Display,
            r#"SELECT version_display AS "version_display: VersionDisplay", logo_opacity FROM iidx_display_preference WHERE account_id = ?"#,
            account_id
        );
        let preferences = preferences.fetch_optional(&self.services.database).await?;
        Ok(Preferences {
            user_id: account_id.to_owned(),
            preferences: preferences.unwrap_or_default(),
        })
    }

    pub async fn save_preferences(&self, account_id: &str, preferences: Display) -> Result<Preferences> {
        let saved = sqlx::query!(
            "INSERT INTO iidx_display_preference (account_id, version_display, logo_opacity, updated_at) VALUES (?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE version_display = new.version_display, logo_opacity = new.logo_opacity, updated_at = new.updated_at",
            account_id,
            preferences.version_display,
            preferences.logo_opacity,
            Timestamp::now()
        );
        match saved.execute(&self.services.database).await {
            Err(error) if is_missing_parent(&error) => Err(IidxError::AuthRequired),
            Err(error) => Err(error.into()),
            Ok(_) => Ok(Preferences {
                user_id: account_id.to_owned(),
                preferences,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{extract::parse_json, golden};

    #[test]
    fn accepts_what_the_original_accepts() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/display-input.json")) {
            assert_eq!(output, parse_json::<Display>(input.to_string().as_bytes()).is_ok(), "{input}");
        }
        let body = br#"{"versionDisplay":{"logo":null},"logoOpacity":10}"#;
        assert!(parse_json::<Display>(body).is_err());
    }
}
