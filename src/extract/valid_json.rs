use axum::{
    body::Bytes,
    extract::{FromRequest, Request},
};
use serde::de::DeserializeOwned;
use validator::Validate;

use crate::error::{AppError, Result};

/// A JSON object body that has been deserialized and passed its `Validate` rules.
pub struct ValidJson<T>(pub T);

impl<T, S> FromRequest<S> for ValidJson<T>
where
    T: DeserializeOwned + Validate,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let body = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| AppError::ValidationError(rejection.body_text()))?;
        parse(&body).map(Self)
    }
}

/// Derived `Deserialize` implementations also accept arrays in place of objects, so those are rejected first.
fn parse<T: DeserializeOwned + Validate>(body: &[u8]) -> Result<T> {
    if !body.trim_ascii_start().starts_with(b"{") {
        return Err(AppError::ValidationError("the body must be a JSON object".to_owned()));
    }
    let value: T = serde_json::from_slice(body).map_err(|error| AppError::ValidationError(error.to_string()))?;
    value.validate().map_err(|errors| AppError::ValidationError(errors.to_string()))?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, Validate)]
    struct Named {
        #[validate(length(min = 1, max = 2))]
        name: String,
    }

    #[test]
    fn accepts_a_valid_object() {
        assert_eq!(parse::<Named>(r#" {"name":"가나","extra":1}"#.as_bytes()).unwrap().name, "가나");
    }

    #[test]
    fn rejects_everything_else() {
        for body in [
            "",
            "null",
            r#"["가"]"#,
            "{}",
            r#"{"name":1}"#,
            r#"{"name":""}"#,
            r#"{"name":"가나다"}"#,
            "{bad",
        ] {
            assert!(
                matches!(parse::<Named>(body.as_bytes()), Err(AppError::ValidationError(_))),
                "{body}"
            );
        }
    }
}
