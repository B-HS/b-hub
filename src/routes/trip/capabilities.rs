use axum::extract::State;
use serde::Serialize;

use crate::{
    response::Success,
    trip::{PRIVACY_VERSION, TERMS_VERSION, Trip},
};

/// What the pages have to know about the settings of the server.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    uploads: bool,
    ai: bool,
    /// Where uploaded pictures are, if there can be any.
    storage_base_url: Option<String>,
    terms_version: &'static str,
    privacy_version: &'static str,
}

pub async fn show(State(trip): State<Trip>) -> Success<Capabilities> {
    let storage_base_url = trip.picture_base_url();
    Success(Capabilities {
        uploads: storage_base_url.is_some(),
        ai: trip.has_assistant(),
        storage_base_url,
        terms_version: TERMS_VERSION,
        privacy_version: PRIVACY_VERSION,
    })
}
