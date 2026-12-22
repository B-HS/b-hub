use axum::{
    extract::Path,
    http::{
        HeaderValue,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    response::{IntoResponse, Response},
};

use crate::{assets, error::AppError};

const STYLESHEET: &str = include_str!("../../assets/pages.css");
const FOR_A_DAY: HeaderValue = HeaderValue::from_static("public, max-age=86400");

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}

fn file(path: &str) -> Response {
    match assets::find(path) {
        Some(file) => ([(CONTENT_TYPE, content_type(path))], file).into_response(),
        None => AppError::NotFound.into_response(),
    }
}

pub async fn favicon() -> Response {
    file("favicon.ico")
}

pub async fn icon(Path(name): Path<String>) -> Response {
    file(&format!("icon/{name}"))
}

/// The appearance of the pages for administrators and users.
pub async fn stylesheet() -> impl IntoResponse {
    let kind = HeaderValue::from_static("text/css; charset=utf-8");
    ([(CONTENT_TYPE, kind), (CACHE_CONTROL, FOR_A_DAY)], STYLESHEET)
}
