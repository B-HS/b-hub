//! Where and when a page was written, which is nobody's business but the user's.

use std::sync::Arc;

use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::MySqlConnection;

use crate::{
    access::{Action, Resource, allows},
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

const MAX_NAME_CHARS: usize = 200;
const MAX_PLACE_ID_CHARS: usize = 200;
/// How exact the position of a device is kept, which is about a hundred meters.
const PER_DEGREE: f64 = 1000.0;

/// Either the position that a device has told, or the number that Apple has for a place. Nothing else of what Apple tells may be kept,
/// so whatever is not known here is refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct Origin {
    #[garde(custom(only_if(is_one_place(self.latitude, self.longitude, self.place_id.as_deref()))))]
    at: Timestamp,
    #[serde(default, deserialize_with = "coarse", skip_serializing_if = "Option::is_none")]
    latitude: Option<f64>,
    #[serde(default, deserialize_with = "coarse", skip_serializing_if = "Option::is_none")]
    longitude: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place_id: Option<String>,
    /// What the user calls it.
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

fn coarse<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let degrees = Option::<f64>::deserialize(deserializer)?;
    Ok(degrees.map(|degrees| (degrees * PER_DEGREE).round() / PER_DEGREE))
}

/// The rest has to fit together.
fn only_if(is_fine: bool) -> impl FnOnce(&Timestamp, &()) -> garde::Result {
    move |_, ()| if is_fine { Ok(()) } else { Err(Reason::InvalidValue.into()) }
}

/// Whether something is a position on earth or the number of a place, and not both.
pub(super) fn is_one_place(latitude: Option<f64>, longitude: Option<f64>, place_id: Option<&str>) -> bool {
    match (latitude, longitude, place_id) {
        (Some(latitude), Some(longitude), None) => (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude),
        (None, None, Some(id)) => (1..=MAX_PLACE_ID_CHARS).contains(&id.chars().count()) && !id.contains(char::is_whitespace),
        _ => false,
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
