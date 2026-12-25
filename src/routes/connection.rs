//! What connecting an account of another service has in common, whichever service it is.

use axum::{
    http::{StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::Deserialize;

use crate::uri;

/// Starts to connect an account.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ConnectQuery {
    /// Where the user returns to afterwards.
    pub redirect: Option<String>,
}

/// What the service sends the user back with.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

impl CallbackQuery {
    /// Missing when the user refused, whatever else was sent.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref().filter(|code| !code.is_empty() && self.error.is_none())
    }

    pub fn state(&self) -> Option<&str> {
        self.state.as_deref().filter(|state| !state.is_empty())
    }
}

pub fn redirect_to(address: &str) -> Response {
    (StatusCode::FOUND, [(LOCATION, uri::location(address))]).into_response()
}
