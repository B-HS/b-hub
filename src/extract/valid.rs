use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Path, Query, Request},
    http::{StatusCode, request::Parts},
};
use garde::Validate;
use serde::de::DeserializeOwned;

use crate::error::{AppError, Result};

/// A JSON object body that has been deserialized and passed its `Validate` rules.
pub struct ValidJson<T>(pub T);

/// Query parameters that have been deserialized and passed their `Validate` rules.
pub struct ValidQuery<T>(pub T);

/// The identifier in the path of a route with a single parameter.
pub struct Id<T = i32>(pub T);

impl<T, S> FromRequest<S> for ValidJson<T>
where
    T: DeserializeOwned + Validate<Context = ()>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let body = read_body(request, state).await?;
        parse_json(&body).map(Self)
    }
}

impl<T, S> FromRequestParts<S> for ValidQuery<T>
where
    T: DeserializeOwned + Validate<Context = ()>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let Query(value) = Query::<T>::try_from_uri(&parts.uri).map_err(|rejection| AppError::ValidationError(rejection.body_text()))?;
        validated(value).map(Self)
    }
}

impl<T, S> FromRequestParts<S> for Id<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let Path(id) = Path::from_request_parts(parts, state)
            .await
            .map_err(|rejection| AppError::ValidationError(rejection.body_text()))?;
        Ok(Self(id))
    }
}

/// Reads a whole body, up to the limit that applies to the route.
pub async fn read_body<S: Send + Sync>(request: Request, state: &S) -> Result<Bytes> {
    Bytes::from_request(request, state).await.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            AppError::PayloadTooLarge
        } else {
            AppError::ValidationError(rejection.body_text())
        }
    })
}

/// Reads a JSON object and checks its `Validate` rules. Derived `Deserialize` implementations also accept arrays in
/// place of objects, so those are rejected first.
pub fn parse_json<T: DeserializeOwned + Validate<Context = ()>>(body: &[u8]) -> Result<T> {
    if !body.trim_ascii_start().starts_with(b"{") {
        return Err(AppError::ValidationError("the body must be a JSON object".to_owned()));
    }
    let value = serde_json::from_slice(body).map_err(|error| AppError::ValidationError(error.to_string()))?;
    validated(value)
}

fn validated<T: Validate<Context = ()>>(value: T) -> Result<T> {
    value.validate().map_err(|report| AppError::ValidationError(report.to_string()))?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, Validate)]
    #[garde(allow_unvalidated)]
    struct Named {
        #[garde(length(chars, min = 1, max = 2))]
        name: String,
    }

    #[test]
    fn accepts_a_valid_object() {
        assert_eq!(
            parse_json::<Named>(r#" {"name":"가나","extra":1}"#.as_bytes()).unwrap().name,
            "가나"
        );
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
                matches!(parse_json::<Named>(body.as_bytes()), Err(AppError::ValidationError(_))),
                "{body}"
            );
        }
    }
}
