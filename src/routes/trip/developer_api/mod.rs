//! What programs ask with a token of a user. Browsers do not take part in this, so cookies mean nothing here.

mod request;
#[cfg(test)]
mod tests;

use axum::{
    Router,
    extract::{RawQuery, Request, State},
    http::header::{CACHE_CONTROL, CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use url::form_urlencoded;

pub use self::request::read_json;
use self::request::{Order, Program};
use super::request::Ids;
use crate::{
    AppState,
    error::AppError,
    time::Timestamp,
    trip::{Action, ApiToken, DOCUMENT, Result, Scope, Trip, TripError, answer, etag},
};

const DEFAULT_PAGE_SIZE: u32 = 20;
const MAX_PAGE_SIZE: u32 = 100;
const MAX_PAGE: u32 = 1_000_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/token", get(show_token))
        .route("/trips", get(list).post(create))
        .route("/trips/{id}", get(show).put(replace).delete(remove))
        .route("/openapi.json", get(document))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}

#[derive(Serialize)]
struct Introspection {
    token: TokenView,
    capabilities: Vec<String>,
    subject: Subject,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenView {
    id: String,
    label: String,
    scopes: Vec<String>,
    prefix: String,
    last4: String,
    created_at: Timestamp,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Subject {
    user_id: String,
}

async fn document() -> Response {
    let headers = [(CONTENT_TYPE, "application/json"), (CACHE_CONTROL, "public, max-age=300")];
    (headers, DOCUMENT).into_response()
}

async fn show_token(program: Program) -> Result<Response> {
    program.require(Scope::InspectToken)?;
    let ApiToken {
        id,
        token_prefix,
        token_last4,
        label,
        scopes,
        expires_at,
        last_used_at,
        created_at,
        ..
    } = program.access.token.clone();
    Ok(program.show(Introspection {
        capabilities: scopes.0.clone(),
        token: TokenView {
            id,
            label,
            scopes: scopes.0,
            prefix: token_prefix,
            last4: token_last4,
            created_at,
            expires_at,
            last_used_at,
        },
        subject: Subject {
            user_id: program.access.user_id.clone(),
        },
    }))
}

async fn list(State(trip): State<Trip>, program: Program, RawQuery(query): RawQuery) -> Result<Response> {
    program.require(Scope::ReadTrips)?;
    let query = query.unwrap_or_default();
    let page = read_number(&query, "page", 1, MAX_PAGE)?;
    let page_size = read_number(&query, "page_size", DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)?;
    Ok(program.show(trip.owned_trips(&program.access.user_id, page, page_size).await?))
}

async fn show(State(trip): State<Trip>, program: Program, Ids(id): Ids<String>) -> Result<Response> {
    program.require(Scope::ReadTrips)?;
    let found = trip.owned_trip(&id, &program.access.user_id).await?;
    let tag = etag(found.revision);
    Ok(program.answer(200, Some(&tag), found))
}

async fn create(State(trip): State<Trip>, program: Program, request: Request) -> Result<Response> {
    program.require(Scope::WriteTrips)?;
    let order = Order::with_body(request).await?;
    let (key, mutation) = order.into_mutation(|_, body| Action::Create { body });
    program.carry_out(&trip, &key, &mutation).await
}

async fn replace(State(trip): State<Trip>, program: Program, Ids(trip_id): Ids<String>, request: Request) -> Result<Response> {
    program.require(Scope::WriteTrips)?;
    let order = Order::with_body(request).await?;
    let (key, mutation) = order.into_mutation(|conditions, body| Action::Replace { trip_id, conditions, body });
    program.carry_out(&trip, &key, &mutation).await
}

async fn remove(State(trip): State<Trip>, program: Program, Ids(trip_id): Ids<String>, request: Request) -> Result<Response> {
    program.require(Scope::WriteTrips)?;
    let order = Order::without_body(&request)?;
    let (key, mutation) = order.into_mutation(|conditions, _| Action::Remove { trip_id, conditions });
    program.carry_out(&trip, &key, &mutation).await
}

/// Reads a number that is written plainly, without a sign or zeros before it. The first one counts.
fn read_number(query: &str, name: &str, default: u32, max: u32) -> Result<u32> {
    let Some((_, text)) = form_urlencoded::parse(query.as_bytes()).find(|(key, _)| key == name) else {
        return Ok(default);
    };
    let is_plain = text.bytes().all(|byte| byte.is_ascii_digit()) && !text.starts_with('0');
    let number = text.parse().ok().filter(|number| is_plain && *number <= max);
    number.ok_or_else(|| TripError::invalid("error.invalidPagination"))
}

#[cfg(test)]
mod number_tests {
    use super::*;

    #[test]
    fn reads_pages_like_the_original() {
        let read = |query: &str| read_number(query, "page", 7, 100).map_err(|error| error.message());
        for (query, number) in [
            ("", 7),
            ("page_size=2", 7),
            ("page=1", 1),
            ("page=100", 100),
            ("page=3&page=a", 3),
            ("page=%33", 3),
        ] {
            assert_eq!(read(query), Ok(number), "{query}");
        }
        for query in [
            "page",
            "page=",
            "page=0",
            "page=03",
            "page=+3",
            "page=3.0",
            "page=-1",
            "page=101",
            "page=99999999999",
            "page=a&page=3",
        ] {
            assert_eq!(read(query), Err("error.invalidPagination"), "{query}");
        }
    }
}
