//! Difficulty tables, also in the form that other games read.

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH},
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;

use crate::{
    AppState,
    extract::ForwardedFor,
    javascript::json,
    rbms::{
        Code, Rbms, RbmsError, Result, TableInput, TableRecords, TableSummary, address,
        extract::{AdminSession, RbmsJson, RbmsPath, SiteAccount},
        limits::{Limit, body},
    },
    response::Success,
};

const JSON: HeaderValue = HeaderValue::from_static("application/json");
const STANDARD_JSON: HeaderValue = HeaderValue::from_static("application/json; charset=utf-8");
const PAGE_CACHE: HeaderValue = HeaderValue::from_static("public, max-age=300, s-maxage=3600, stale-while-revalidate=86400");
const STANDARD_CACHE: HeaderValue = HeaderValue::from_static("public, max-age=3600, s-maxage=3600, stale-while-revalidate=86400");
const EVERY_ORIGIN: HeaderValue = HeaderValue::from_static("*");
const MAX_ID_LENGTH: usize = 64;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/fe/tables", get(list))
        .route("/fe/tables/{tableId}", get(show))
        .route("/fe/tables/{tableId}/records", get(show_records))
        .route("/tables/{tableId}/header.json", get(show_standard_header))
        .route("/tables/{tableId}/data.json", get(show_standard_data))
        .route("/tables", get(list_registered))
        .route("/tables", post(register).layer(DefaultBodyLimit::max(body::TABLE)))
        .route("/tables/{tableId}", get(show_registered))
}

/// Refuses what cannot be the id of a table that the server shows.
fn table_id(id: &str) -> Result<&str> {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let is_id =
        id.len() <= MAX_ID_LENGTH && id.bytes().next().is_some_and(is_plain) && id.bytes().all(|byte| byte == b'-' || is_plain(byte));
    if is_id { Ok(id) } else { Err(Code::IrTableNotFound.into()) }
}

async fn list(State(rbms): State<Rbms>, client: ForwardedFor) -> Result<impl IntoResponse> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let tables: Vec<TableSummary> = rbms.tables().await?.iter().map(|table| table.summary()).collect();
    Ok(([(CACHE_CONTROL, PAGE_CACHE)], Success(tables)))
}

async fn show(State(rbms): State<Rbms>, client: ForwardedFor, RbmsPath(id): RbmsPath<String>) -> Result<Response> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let table = rbms.table(table_id(&id)?).await?.ok_or(Code::IrTableNotFound)?;
    Ok(([(CACHE_CONTROL, PAGE_CACHE)], Success(table.detail())).into_response())
}

async fn show_records(
    State(rbms): State<Rbms>,
    SiteAccount(account): SiteAccount,
    RbmsPath(id): RbmsPath<String>,
) -> Result<Success<TableRecords>> {
    rbms.limits.count(Limit::TableRecords, &account.id)?;
    let table = rbms.table(table_id(&id)?).await?.ok_or(Code::IrTableNotFound)?;
    Ok(Success(rbms.table_records(&table, &account.id).await?))
}

fn standard_headers() -> [(axum::http::HeaderName, HeaderValue); 3] {
    [
        (CONTENT_TYPE, STANDARD_JSON),
        (CACHE_CONTROL, STANDARD_CACHE),
        (ACCESS_CONTROL_ALLOW_ORIGIN, EVERY_ORIGIN),
    ]
}

async fn show_standard_header(State(state): State<AppState>, RbmsPath(id): RbmsPath<String>) -> Result<Response> {
    let table = state.apps.rbms.table(table_id(&id)?).await?.ok_or(Code::IrTableNotFound)?;
    let header = table.standard_header(&address(&state)?.page(None).origin().ascii_serialization());
    Ok((standard_headers(), header).into_response())
}

async fn show_standard_data(State(rbms): State<Rbms>, RbmsPath(id): RbmsPath<String>, headers: HeaderMap) -> Result<Response> {
    let table = rbms.table(table_id(&id)?).await?.ok_or(Code::IrTableNotFound)?;
    let etag = HeaderValue::from_str(&table.etag()).map_err(|error| RbmsError::internal(error.to_string()))?;
    let is_known = headers.get(IF_NONE_MATCH) == Some(&etag);
    let headers = (standard_headers(), [(ETAG, etag)]);
    Ok(if is_known {
        (StatusCode::NOT_MODIFIED, headers).into_response()
    } else {
        (headers, table.standard_data()).into_response()
    })
}

/// Answers with numbers in the form that the game reads, also in what the database gave back.
fn raw(value: &impl Serialize) -> Result<Response> {
    let value = serde_json::to_value(value).map_err(|error| RbmsError::internal(error.to_string()))?;
    Ok(([(CONTENT_TYPE, JSON)], json::to_string(&value)).into_response())
}

async fn list_registered(State(rbms): State<Rbms>) -> Result<Response> {
    raw(&rbms.registered_tables().await?)
}

async fn show_registered(State(rbms): State<Rbms>, RbmsPath(id): RbmsPath<String>) -> Result<Response> {
    raw(&rbms.registered_table(&id).await?.ok_or(Code::IrTableNotFound)?)
}

async fn register(State(rbms): State<Rbms>, _: AdminSession, RbmsJson(table): RbmsJson<TableInput>) -> Result<Response> {
    raw(&rbms.register_table(&table).await?.ok_or(Code::IrTableNotFound)?)
}
