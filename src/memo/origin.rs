//! Where a page was written, and what the weather was like. That is nobody's business but the user's.

use std::sync::Arc;

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlConnection;

use super::source::Place;
use crate::{
    access::{Action, Resource, allows},
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

const MAX_BYTES: usize = 2048;
const MAX_NAME_BYTES: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
#[garde(custom(is_small))]
pub struct Origin {
    #[garde(inner(custom(is_on_earth)))]
    place: Option<Place>,
    #[garde(dive)]
    weather: Option<Weather>,
}

/// The names are those of `WeatherKit`. The hub only keeps them for the clients.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Weather {
    #[garde(length(bytes, min = 1, max = MAX_NAME_BYTES))]
    condition: String,
    #[garde(length(bytes, min = 1, max = MAX_NAME_BYTES))]
    symbol: String,
    /// In degrees Celsius.
    #[garde(range(min = -100.0, max = 100.0))]
    temperature: f64,
    #[garde(skip)]
    is_daylight: bool,
    #[garde(skip)]
    at: Timestamp,
}

fn is_small(origin: &Origin, (): &()) -> garde::Result {
    let size = serde_json::to_vec(origin).map_or(usize::MAX, |json| json.len());
    if size > MAX_BYTES { Err(Reason::TooLong.into()) } else { Ok(()) }
}

fn is_on_earth(place: &Place, (): &()) -> garde::Result {
    if place.is_valid() {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Origin {
    pub fn is_empty(&self) -> bool {
        self.place.is_none() && self.weather.is_none()
    }
}

/// Lets the maps of Apple show on the site of the memos. Browsers ask Apple themselves, and the hub only hands it out.
#[derive(Clone)]
pub struct MapToken(Option<Arc<str>>);

impl MapToken {
    pub fn new(token: Option<String>) -> Self {
        Self(token.map(Into::into))
    }

    pub fn get(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

/// Refuses everybody but administrators. The hub knows nothing of where others are.
pub(super) async fn refuse_unless_admin(connection: &mut MySqlConnection, user_id: &str) -> Result<()> {
    let roles = sqlx::query_scalar!("SELECT role FROM user WHERE id = ?", user_id)
        .fetch_optional(connection)
        .await?
        .flatten();
    if allows(roles.as_deref(), Resource::Memo, Action::Write) {
        Ok(())
    } else {
        Err(AppError::MemoNotAllowed)
    }
}
