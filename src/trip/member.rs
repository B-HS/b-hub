use serde::Serialize;
use serde_json::Value;
use sqlx::{MySql, MySqlConnection, Transaction, query, query_as};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    access::Role,
    error::retry,
    input::{Checked, Fields, INVALID, Input},
    touch,
};
use crate::time::Timestamp;

const MAX_EMAIL_LENGTH: usize = 255;

#[derive(Debug, Serialize)]
pub struct Members {
    members: Vec<Member>,
    invites: Vec<Invite>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    user_id: String,
    name: String,
    email: String,
    username: Option<String>,
    image: Option<String>,
    role: Role,
}

/// An invitation that nobody has accepted yet.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Invite {
    id: String,
    email: String,
    role: Role,
    created_at: Timestamp,
}

#[derive(Debug)]
pub struct Invitation {
    email: String,
    role: Role,
}

/// What came of an invitation.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Invited {
    Member { user_id: String },
    Invite { invite_id: String },
}

/// Reads a role that can be given to somebody. A trip has one owner.
pub fn read_assignable_role(fields: Fields<'_>) -> Checked<Role> {
    match fields.get("role").and_then(Value::as_str) {
        Some("editor") => Ok(Role::Editor),
        Some("viewer") => Ok(Role::Viewer),
        _ => Err(INVALID),
    }
}

impl Input for Invitation {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        Ok(Self {
            email: fields.email("email", MAX_EMAIL_LENGTH)?.to_lowercase(),
            role: read_assignable_role(fields)?,
        })
    }
}

impl Trip {
    /// Lists who belongs to a trip, from the owner to those who only look. The collation puts names in the order of `localeCompare`.
    pub async fn members(&self, trip_id: &str) -> Result<Members> {
        let mut snapshot = self.snapshot().await?;
        let members = query_as!(
            Member,
            r#"SELECT member.user_id, profile.name, user.email, profile.username, profile.image, member.role AS "role: Role"
               FROM trip_member AS member
               JOIN trip_profile AS profile ON profile.user_id = member.user_id
               JOIN user ON user.id = member.user_id
               WHERE member.trip_id = ?
               ORDER BY member.role, profile.name COLLATE utf8mb4_0900_as_cs, member.user_id"#,
            trip_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        let invites = query_as!(
            Invite,
            r#"SELECT id, email, role AS "role: Role", created_at FROM trip_invite
               WHERE trip_id = ? AND accepted_at IS NULL ORDER BY email"#,
            trip_id
        )
        .fetch_all(&mut *snapshot)
        .await?;
        Ok(Members { members, invites })
    }

    /// Adds somebody who uses the application as a member. Everybody else only gets an invitation: those who do not use it, so that nobody
    /// finds out who has an account, and those whose email is not verified, because it may belong to somebody else.
    pub async fn invite(&self, trip_id: &str, invited_by: &str, invitation: &Invitation) -> Result<Invited> {
        let Invitation { email, role } = invitation;
        retry(async || {
            let (mut transaction, owner_id) = self.begin_member_change(trip_id).await?;
            let account = find_account(&mut transaction, email).await?;
            if account.as_ref().is_some_and(|account| account.id == owner_id) {
                return Err(TripError::invalid("error.ownerAlreadyMember"));
            }
            let invited = match account.filter(|account| account.may_join) {
                Some(account) => add_member(&mut transaction, trip_id, account.id, email, *role).await?,
                None => add_invite(&mut transaction, trip_id, email, *role, invited_by).await?,
            };
            touch(&mut transaction, trip_id).await?;
            transaction.commit().await?;
            Ok(invited)
        })
        .await
    }

    pub async fn change_role(&self, trip_id: &str, user_id: &str, role: Role) -> Result<()> {
        retry(async || {
            let (mut transaction, owner_id) = self.begin_member_change(trip_id).await?;
            if owner_id == user_id {
                return Err(TripError::invalid("error.ownerRoleImmutable"));
            }
            query!(
                "UPDATE trip_member SET role = ? WHERE trip_id = ? AND user_id = ?",
                role,
                trip_id,
                user_id
            )
            .execute(&mut *transaction)
            .await?;
            touch(&mut transaction, trip_id).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }

    pub async fn remove_member(&self, trip_id: &str, user_id: &str) -> Result<()> {
        retry(async || {
            let (mut transaction, owner_id) = self.begin_member_change(trip_id).await?;
            if owner_id == user_id {
                return Err(TripError::invalid("error.ownerCannotRemove"));
            }
            query!("DELETE FROM trip_member WHERE trip_id = ? AND user_id = ?", trip_id, user_id)
                .execute(&mut *transaction)
                .await?;
            touch(&mut transaction, trip_id).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }

    pub async fn remove_invite(&self, trip_id: &str, invite_id: &str) -> Result<()> {
        retry(async || {
            let (mut transaction, _) = self.begin_member_change(trip_id).await?;
            query!("DELETE FROM trip_invite WHERE trip_id = ? AND id = ?", trip_id, invite_id)
                .execute(&mut *transaction)
                .await?;
            touch(&mut transaction, trip_id).await?;
            Ok(transaction.commit().await?)
        })
        .await
    }

    /// Locks a trip and tells whose it is.
    async fn begin_member_change(&self, trip_id: &str) -> Result<(Transaction<'static, MySql>, String)> {
        let mut transaction = self.database().begin().await?;
        let trip = query!("SELECT owner_id FROM trip_trip WHERE id = ? FOR UPDATE", trip_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or_else(TripError::trip_not_found)?;
        Ok((transaction, trip.owner_id))
    }
}

struct Account {
    id: String,
    may_join: bool,
}

/// Finds the account with exactly this email. For the database, letters with and without accents are the same, but they belong to
/// different people.
async fn find_account(connection: &mut MySqlConnection, email: &str) -> sqlx::Result<Option<Account>> {
    let row = query!(
        r#"SELECT user.id, user.email, user.email_verified AS "is_verified: bool", profile.user_id IS NOT NULL AS "has_profile!: bool"
           FROM user LEFT JOIN trip_profile AS profile ON profile.user_id = user.id WHERE user.email = ?"#,
        email
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.filter(|row| row.email.to_lowercase() == email).map(|row| Account {
        id: row.id,
        may_join: row.is_verified && row.has_profile,
    }))
}

/// Also removes an older invitation, which would later bring back the role that it named.
async fn add_member(connection: &mut MySqlConnection, trip_id: &str, user_id: String, email: &str, role: Role) -> sqlx::Result<Invited> {
    query!(
        "INSERT INTO trip_member (trip_id, user_id, role, created_at) VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE role = ?",
        trip_id,
        user_id,
        role,
        Timestamp::now(),
        role
    )
    .execute(&mut *connection)
    .await?;
    query!("DELETE FROM trip_invite WHERE trip_id = ? AND email = ?", trip_id, email)
        .execute(connection)
        .await?;
    Ok(Invited::Member { user_id })
}

/// Invites an email, or changes the invitation that it already has.
async fn add_invite(connection: &mut MySqlConnection, trip_id: &str, email: &str, role: Role, invited_by: &str) -> sqlx::Result<Invited> {
    query!(
        "INSERT INTO trip_invite (id, trip_id, email, role, invited_by, created_at) VALUES (?, ?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE role = ?, invited_by = ?, accepted_at = NULL",
        Uuid::new_v4().to_string(),
        trip_id,
        email,
        role,
        invited_by,
        Timestamp::now(),
        role,
        invited_by
    )
    .execute(&mut *connection)
    .await?;
    let invite = query!("SELECT id FROM trip_invite WHERE trip_id = ? AND email = ?", trip_id, email)
        .fetch_one(connection)
        .await?;
    Ok(Invited::Invite { invite_id: invite.id })
}
