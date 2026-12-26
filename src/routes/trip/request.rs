use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Path, Request},
    http::request::Parts,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    error::AppError,
    extract::read_body,
    trip::{Fields, Input, Result, TripError},
};

/// The body of a request. It is read by the handler, which first makes sure that the visitor may do what it asks for.
pub struct Body(Bytes);

/// The identifiers in a path. A path that cannot be read leads to nothing.
pub struct Ids<T>(pub T);

impl Body {
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.0).map_err(|_| TripError::malformed_json())
    }

    pub fn read<T: Input>(&self) -> Result<T> {
        Ok(T::read(&self.json()?)?)
    }

    /// Reads the only field of a body that says whether something is so.
    pub fn flag(&self, name: &str) -> Result<bool> {
        Ok(Fields::of(&self.json()?)?.flag(name)?)
    }
}

impl<S: Send + Sync> FromRequest<S> for Body {
    type Rejection = TripError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        Ok(Self(read_body(request, state).await?))
    }
}

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Ids<T> {
    type Rejection = TripError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let ids = Path::from_request_parts(parts, state).await;
        ids.map(|Path(ids)| Self(ids)).map_err(|_| AppError::NotFound.into())
    }
}
