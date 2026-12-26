use serde::Serialize;
use sqlx::{MySqlConnection, query};

use super::{Result, Trip, TripError, input};
use crate::error::AppError;

/// What somebody is to a trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Editor,
    Viewer,
}

/// What somebody wants to do with a trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    View,
    Edit,
    Own,
}

impl Role {
    pub fn allows(self, level: Level) -> bool {
        match level {
            Level::View => true,
            Level::Edit => self != Self::Viewer,
            Level::Own => self == Self::Owner,
        }
    }
}

impl Trip {
    /// Turns away whoever may not do something with a trip. Those who do not belong to it are not even told that it exists.
    pub async fn authorize(&self, trip_id: &str, user_id: &str, level: Level) -> Result<()> {
        let mut connection = self.database().acquire().await?;
        let role = find_role(&mut connection, trip_id, user_id).await?;
        if role.ok_or_else(TripError::trip_not_found)?.allows(level) {
            Ok(())
        } else {
            Err(AppError::Forbidden.into())
        }
    }

    /// Like [`Self::authorize`] for requests that change something, which also have to name the trip correctly.
    pub async fn authorize_change(&self, trip_id: &str, user_id: &str, level: Level) -> Result<()> {
        input::uuid(trip_id)?;
        self.authorize(trip_id, user_id, level).await
    }
}

/// Whoever owns a trip is its owner whatever the list of members says.
pub async fn find_role(connection: &mut MySqlConnection, trip_id: &str, user_id: &str) -> sqlx::Result<Option<Role>> {
    let row = query!(
        r#"SELECT trip.owner_id, member.role AS "role?: Role" FROM trip_trip AS trip
           LEFT JOIN trip_member AS member ON member.trip_id = trip.id AND member.user_id = ? WHERE trip.id = ?"#,
        user_id,
        trip_id
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.and_then(|row| if row.owner_id == user_id { Some(Role::Owner) } else { row.role }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_what_the_role_is_for() {
        for (role, expected) in [
            (Role::Owner, [true, true, true]),
            (Role::Editor, [true, true, false]),
            (Role::Viewer, [true, false, false]),
        ] {
            assert_eq!(
                [Level::View, Level::Edit, Level::Own].map(|level| role.allows(level)),
                expected,
                "{role:?}"
            );
        }
    }
}
