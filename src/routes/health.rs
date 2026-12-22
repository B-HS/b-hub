use axum::Json;
use serde::Serialize;

use crate::time::Timestamp;

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    timestamp: Timestamp,
}

pub async fn check() -> Json<Health> {
    Json(Health {
        status: "ok",
        timestamp: Timestamp::now(),
    })
}
