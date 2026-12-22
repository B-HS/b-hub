use std::time::Duration;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const LIFETIME: Duration = Duration::from_mins(10);

/// Permits the upload server to store one image on behalf of a user.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadToken {
    asset_id: Uuid,
    s3_key: String,
    upload_token: String,
    expires_at: i64,
}

/// Creates and checks the tokens that this server and the upload server agree on.
pub struct UploadTokens<'a> {
    secret: &'a str,
}

impl<'a> UploadTokens<'a> {
    pub fn new(secret: Option<&'a str>) -> Result<Self> {
        secret.map(|secret| Self { secret }).ok_or(AppError::ServiceNotConfigured)
    }

    pub fn issue(&self, user_id: &str) -> UploadToken {
        let asset_id = Uuid::new_v4();
        let s3_key = image_key(asset_id);
        let expires_at = (Timestamp::now() + chrono::TimeDelta::from_std(LIFETIME).expect("the lifetime is short")).millis();
        let signature = BASE64_URL_SAFE_NO_PAD.encode(self.mac(asset_id, user_id, expires_at).finalize().into_bytes());
        let user = BASE64_URL_SAFE_NO_PAD.encode(user_id);
        UploadToken {
            asset_id,
            s3_key,
            upload_token: format!("{expires_at}.{user}.{signature}"),
            expires_at,
        }
    }

    /// Returns the id of the user for whom the token was issued.
    pub fn verify(&self, token: &str, asset_id: Uuid) -> Result<String> {
        self.read(token, asset_id).ok_or(AppError::Unauthorized)
    }

    fn read(&self, token: &str, asset_id: Uuid) -> Option<String> {
        let (expires_at, rest) = token.split_once('.')?;
        let (user, signature) = rest.split_once('.')?;
        let expires_at = expires_at.parse().ok()?;
        let user_id = String::from_utf8(BASE64_URL_SAFE_NO_PAD.decode(user).ok()?).ok()?;
        let signature = BASE64_URL_SAFE_NO_PAD.decode(signature).ok()?;
        self.mac(asset_id, &user_id, expires_at).verify_slice(&signature).ok()?;
        (Timestamp::now().millis() <= expires_at).then_some(user_id)
    }

    fn mac(&self, asset_id: Uuid, user_id: &str, expires_at: i64) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(self.secret.as_bytes()).expect("keys of any length are valid");
        mac.update(format!("{asset_id}.{}.{user_id}.{expires_at}", image_key(asset_id)).as_bytes());
        mac
    }
}

/// The upload server converts every image to WebP.
pub fn image_key(asset_id: Uuid) -> String {
    format!("{asset_id}.webp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_its_own_tokens() {
        let tokens = UploadTokens::new(Some("secret")).unwrap();
        let issued = tokens.issue("사용자");
        assert_eq!(tokens.verify(&issued.upload_token, issued.asset_id).unwrap(), "사용자");
        assert!(tokens.verify(&issued.upload_token, Uuid::new_v4()).is_err());
        assert!(tokens.verify("1.2.3", issued.asset_id).is_err());
        assert!(tokens.verify("", issued.asset_id).is_err());
        assert!(
            UploadTokens::new(Some("other"))
                .unwrap()
                .verify(&issued.upload_token, issued.asset_id)
                .is_err()
        );
        assert!(UploadTokens::new(None).is_err());
    }

    #[test]
    fn refuses_expired_tokens() {
        let tokens = UploadTokens::new(Some("secret")).unwrap();
        let asset_id = Uuid::new_v4();
        let signature = BASE64_URL_SAFE_NO_PAD.encode(tokens.mac(asset_id, "a", 1).finalize().into_bytes());
        assert!(tokens.verify(&format!("1.YQ.{signature}"), asset_id).is_err());
    }
}
