use axum::{
    Json,
    http::HeaderValue,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// For answers that only whoever asked may see.
pub const PRIVATE: HeaderValue = HeaderValue::from_static("private, no-store");
/// For addresses that always show the same.
pub const FOREVER: HeaderValue = HeaderValue::from_static("public, max-age=31536000, immutable");

/// The `{ "success": true, "data": ... }` envelope.
pub struct Success<T>(pub T);

/// One page of a list, in the `{ "success": true, "data": [...], "pagination": ... }` envelope.
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub limit: u32,
    pub total: i64,
}

#[derive(Serialize)]
struct SuccessBody<T> {
    success: bool,
    data: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pagination: Option<Pagination>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    page: u32,
    limit: u32,
    total: i64,
    total_pages: i64,
}

impl<T: Serialize> IntoResponse for Success<T> {
    fn into_response(self) -> Response {
        Json(SuccessBody {
            success: true,
            data: self.0,
            pagination: None,
        })
        .into_response()
    }
}

impl<T: Serialize> IntoResponse for Page<T> {
    fn into_response(self) -> Response {
        let limit = i64::from(self.limit);
        Json(SuccessBody {
            success: true,
            data: self.items,
            pagination: Some(Pagination {
                page: self.page,
                limit: self.limit,
                total: self.total,
                total_pages: (self.total + limit - 1) / limit,
            }),
        })
        .into_response()
    }
}
