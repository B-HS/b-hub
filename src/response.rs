use axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// The `{ "success": true, "data": ... }` envelope.
pub struct Success<T>(pub T);

#[derive(Serialize)]
struct SuccessBody<T> {
    success: bool,
    data: T,
}

impl<T: Serialize> IntoResponse for Success<T> {
    fn into_response(self) -> Response {
        Json(SuccessBody {
            success: true,
            data: self.0,
        })
        .into_response()
    }
}
