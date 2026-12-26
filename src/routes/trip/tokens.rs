//! The page on which users make and revoke the tokens of their programs.

use axum::{
    extract::{Request, State},
    http::StatusCode,
};
use serde::Serialize;

use super::{
    developer_api::read_json,
    request::Ids,
    visitor::{TripUser, Visitor},
};
use crate::{
    extract::may_read_json,
    response::Success,
    trip::{ApiToken, INVALID, Input, IssuedToken, NewToken, Result, Trip},
};

#[derive(Serialize)]
pub struct Tokens {
    items: Vec<ApiToken>,
}

#[derive(Serialize)]
pub struct Revoked {
    revoked: bool,
}

pub async fn list(State(trip): State<Trip>, visitor: Visitor) -> Result<Success<Tokens>> {
    let items = trip.api_tokens(&visitor.id).await?;
    Ok(Success(Tokens { items }))
}

pub async fn create(State(trip): State<Trip>, user: TripUser, request: Request) -> Result<(StatusCode, Success<IssuedToken>)> {
    if !may_read_json(&request) {
        return Err(INVALID.into());
    }
    let new = NewToken::read(&read_json(request).await?)?;
    let issued = trip.issue_api_token(&user.id, new).await?;
    Ok((StatusCode::CREATED, Success(issued)))
}

pub async fn revoke(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Result<Success<Revoked>> {
    trip.revoke_api_token(&user.id, &id).await?;
    Ok(Success(Revoked { revoked: true }))
}
