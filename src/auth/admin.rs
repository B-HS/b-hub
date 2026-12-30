use axum::{
    Json, Router,
    body::Bytes,
    extract::{RawQuery, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::TimeDelta;
use serde::{Deserialize, Deserializer, Serialize, de::IgnoredAny};
use serde_json::{Map, Value};
use sqlx::{MySql, MySqlConnection, QueryBuilder};
use url::form_urlencoded;

use super::{
    Auth, AuthError, Session, SessionWithUser, User,
    error::Refusal,
    random,
    router::{parse, parse_query, set_cookies},
    session::NewSession,
};
use crate::{
    access::{self, Action, Resource, Role},
    error::retry_locked,
    time::Timestamp,
    user_cleanup::{self, AfterDeletion},
};

const DEFAULT_BAN_REASON: &str = "No reason";
const IMPERSONATION_LIFETIME: TimeDelta = TimeDelta::hours(1);
const DEFAULT_LIST_LIMIT: u32 = 100;

/// A permission, and what those hear who do not have it.
struct Guard {
    resource: Resource,
    action: Action,
    code: &'static str,
    message: &'static str,
}

macro_rules! guards {
    ($($name:ident = $resource:ident, $action:ident, $code:literal, $message:literal;)+) => {
        $(const $name: Guard = Guard {
            resource: Resource::$resource,
            action: Action::$action,
            code: $code,
            message: $message,
        };)+
    };
}

guards! {
    GET_USER = User, Get, "YOU_ARE_NOT_ALLOWED_TO_GET_USER", "You are not allowed to get user";
    LIST_USERS = User, List, "YOU_ARE_NOT_ALLOWED_TO_LIST_USERS", "You are not allowed to list users";
    CREATE_USER = User, Create, "YOU_ARE_NOT_ALLOWED_TO_CREATE_USERS", "You are not allowed to create users";
    UPDATE_USER = User, Update, "YOU_ARE_NOT_ALLOWED_TO_UPDATE_USERS", "You are not allowed to update users";
    SET_ROLE = User, SetRole, "YOU_ARE_NOT_ALLOWED_TO_CHANGE_USERS_ROLE", "You are not allowed to change users role";
    SET_EMAIL = User, SetEmail, "YOU_ARE_NOT_ALLOWED_TO_SET_USERS_EMAIL", "You are not allowed to update users email";
    SET_PASSWORD = User, Update, "YOU_ARE_NOT_ALLOWED_TO_SET_USERS_PASSWORD", "You are not allowed to set users password";
    BAN = User, Ban, "YOU_ARE_NOT_ALLOWED_TO_BAN_USERS", "You are not allowed to ban users";
    DELETE_USER = User, Delete, "YOU_ARE_NOT_ALLOWED_TO_DELETE_USERS", "You are not allowed to delete users";
    IMPERSONATE = User, Impersonate, "YOU_ARE_NOT_ALLOWED_TO_IMPERSONATE_USERS", "You are not allowed to impersonate users";
    LIST_SESSIONS = Session, List, "YOU_ARE_NOT_ALLOWED_TO_LIST_USERS_SESSIONS", "You are not allowed to list users sessions";
    REVOKE_SESSIONS = Session, Revoke, "YOU_ARE_NOT_ALLOWED_TO_REVOKE_USERS_SESSIONS", "You are not allowed to revoke users sessions";
}

const USER_NOT_FOUND: Refusal = Refusal::new(StatusCode::NOT_FOUND, "USER_NOT_FOUND", "User not found");
const INVALID_EMAIL: Refusal = Refusal::new(StatusCode::BAD_REQUEST, "INVALID_EMAIL", "Invalid email");
const EMAIL_TAKEN: Refusal = Refusal::new(
    StatusCode::BAD_REQUEST,
    "USER_ALREADY_EXISTS_USE_ANOTHER_EMAIL",
    "User already exists. Use another email.",
);
const LAST_ADMIN: Refusal = Refusal::new(StatusCode::CONFLICT, "LAST_ADMIN", "The last administrator has to remain");
const PASSWORDS_DISABLED: Refusal = Refusal::new(
    StatusCode::BAD_REQUEST,
    "EMAIL_PASSWORD_DISABLED",
    "Email and password is not enabled",
);

pub fn router() -> Router<Auth> {
    Router::new()
        .route("/admin/get-user", get(show_user))
        .route("/admin/list-users", get(list_users))
        .route("/admin/create-user", post(create_user))
        .route("/admin/update-user", post(update_user))
        .route("/admin/set-role", post(set_role))
        .route("/admin/set-user-password", post(set_password))
        .route("/admin/ban-user", post(ban))
        .route("/admin/unban-user", post(unban))
        .route("/admin/remove-user", post(remove_user))
        .route("/admin/list-user-sessions", post(list_sessions))
        .route("/admin/revoke-user-session", post(revoke_session))
        .route("/admin/revoke-user-sessions", post(revoke_sessions))
        .route("/admin/impersonate-user", post(impersonate))
        .route("/admin/stop-impersonating", post(stop_impersonating))
        .route("/admin/has-permission", post(has_permission))
}

/// Accepts what is likely to be an address. Whether it exists only shows when something is sent there.
fn is_email(text: &str) -> bool {
    let Some((name, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let labels: Vec<_> = domain.split('.').collect();
    let is_word = |char: char| char.is_ascii_alphanumeric() || "_'+-.".contains(char);
    let is_label = |label: &&str| {
        label.starts_with(|char: char| char.is_ascii_alphanumeric())
            && label.chars().all(|char| char.is_ascii_alphanumeric() || char == '-')
    };
    let is_top_level = |label: &&str| label.len() >= 2 && label.chars().all(|char| char.is_ascii_alphabetic());
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !text.contains("..")
        && name.chars().all(is_word)
        && labels.len() >= 2
        && labels.iter().all(is_label)
        && labels.last().is_some_and(is_top_level)
}

/// Reads an identifier, which clients may also send as a number.
fn identifier<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(id) => Ok(id),
        Value::Number(id) => Ok(id.to_string()),
        _ => Err(serde::de::Error::custom("the identifier must be a string")),
    }
}

/// Tells a value that is `null` from one that is missing.
#[expect(clippy::option_option, reason = "`null` clears a field, and a missing field is kept")]
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Roles {
    One(String),
    Many(Vec<String>),
    Invalid(IgnoredAny),
}

impl Roles {
    /// Writes the roles as they are stored. All of them have to exist.
    fn joined(self) -> Result<String, Refusal> {
        let refuse = |code, message| Err(Refusal::new(StatusCode::BAD_REQUEST, code, message));
        let roles = match self {
            Self::One(role) => role,
            Self::Many(roles) => roles.join(","),
            Self::Invalid(_) => return refuse("INVALID_ROLE_TYPE", "Invalid role type"),
        };
        if roles.split(',').any(|role| role.parse::<Role>().is_err()) {
            return refuse(
                "YOU_ARE_NOT_ALLOWED_TO_SET_NON_EXISTENT_VALUE",
                "You are not allowed to set a non-existent role value",
            );
        }
        Ok(roles)
    }
}

/// What administrators may change about a user. Unknown fields are ignored.
#[expect(clippy::option_option, reason = "`null` clears a field, and a missing field is kept")]
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserFields {
    name: Option<String>,
    email: Option<String>,
    email_verified: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    image: Option<Option<String>>,
    role: Option<Roles>,
    banned: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    ban_reason: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    ban_expires: Option<Option<Timestamp>>,
}

/// Somebody with the role of an administrator, and whether they are kept from using it.
struct Administrator {
    /// Whether they are the user that is about to change. The database decides, since it also finds identifiers in capital letters.
    is_affected: bool,
    role: Option<String>,
    banned: Option<bool>,
    ban_expires: Option<Timestamp>,
}

impl Administrator {
    /// Whether they can sign in and make others administrators.
    fn is_capable(&self) -> bool {
        let is_banned = self.banned == Some(true) && self.ban_expires.is_none_or(|ends_at| ends_at >= Timestamp::now());
        !is_banned && access::allows(self.role.as_deref(), Resource::User, Action::SetRole)
    }
}

/// Refuses to take away the last administrator, where `change` says what becomes of a user, or that nothing does.
///
/// Until the transaction ends, all others who want to change administrators have to wait. Otherwise two of them could remove
/// each other at the same time.
async fn keep_an_administrator(
    connection: &mut MySqlConnection,
    user_id: &str,
    change: impl FnOnce(Administrator) -> Option<Administrator>,
) -> Result<(), AuthError> {
    let mut administrators = sqlx::query_as!(
        Administrator,
        r#"
        SELECT id = ? AS "is_affected!: bool", role, banned AS "banned: bool", ban_expires
        FROM user
        WHERE role LIKE '%admin%'
        ORDER BY id
        FOR UPDATE
        "#,
        user_id
    )
    .fetch_all(connection)
    .await?;
    let Some(index) = administrators.iter().position(|user| user.is_affected && user.is_capable()) else {
        return Ok(());
    };
    let user = administrators.swap_remove(index);
    administrators.extend(change(user));
    if administrators.iter().any(Administrator::is_capable) {
        Ok(())
    } else {
        Err(LAST_ADMIN.into())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    #[serde(deserialize_with = "identifier")]
    user_id: String,
}

#[derive(Serialize)]
struct Changed {
    user: User,
}

#[derive(Serialize)]
struct Succeeded {
    success: bool,
}

const SUCCEEDED: Json<Succeeded> = Json(Succeeded { success: true });

fn check_permission(user: &User, guard: &Guard) -> Result<(), AuthError> {
    if access::allows(user.role.as_deref(), guard.resource, guard.action) {
        Ok(())
    } else {
        Err(Refusal::new(StatusCode::FORBIDDEN, guard.code, guard.message).into())
    }
}

/// Some fields need a permission of their own.
fn check_fields(user: &User, fields: &UserFields) -> Result<(), AuthError> {
    if fields.role.is_some() {
        check_permission(user, &SET_ROLE)?;
    }
    if fields.banned.is_some() || fields.ban_reason.is_some() || fields.ban_expires.is_some() {
        check_permission(user, &BAN)?;
    }
    Ok(())
}

impl Auth {
    /// Resolves the session of someone with a permission. Everyone else is told what they are not allowed to do.
    async fn require_permission(&self, headers: &HeaderMap, guard: &Guard) -> Result<SessionWithUser, AuthError> {
        let current = self.require_session(headers).await?;
        check_permission(&current.user, guard)?;
        Ok(current)
    }

    async fn find_user(&self, id: &str) -> Result<User, AuthError> {
        let user = sqlx::query_as!(
            User,
            r#"
            SELECT id, name, email, email_verified AS "email_verified: bool", image, created_at, updated_at, role,
                   banned AS "banned: bool", ban_reason, ban_expires
            FROM user
            WHERE id = ?
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        user.ok_or_else(|| USER_NOT_FOUND.into())
    }

    /// Makes sure that an address can be read and belongs to nobody else.
    async fn check_email(&self, email: &str, owner_id: Option<&str>) -> Result<(), AuthError> {
        if !is_email(email) {
            return Err(INVALID_EMAIL.into());
        }
        let is_taken = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM user WHERE email = ? AND NOT id <=> ?) AS "is_taken: bool""#,
            email,
            owner_id
        )
        .fetch_one(&self.pool)
        .await?;
        if is_taken { Err(EMAIL_TAKEN.into()) } else { Ok(()) }
    }

    async fn change_user(&self, id: &str, fields: UserFields) -> Result<User, AuthError> {
        let role = fields.role.map(Roles::joined).transpose()?;
        let mut transaction = self.pool.begin().await?;
        if role.is_some() || fields.banned.is_some() || fields.ban_expires.is_some() {
            let change = |user: Administrator| {
                Some(Administrator {
                    role: role.clone().or(user.role),
                    banned: fields.banned.or(user.banned),
                    ban_expires: fields.ban_expires.unwrap_or(user.ban_expires),
                    ..user
                })
            };
            keep_an_administrator(&mut transaction, id, change).await?;
        }
        let mut query = QueryBuilder::new("UPDATE user SET updated_at = ");
        query.push_bind(Timestamp::now());
        if let Some(name) = fields.name {
            query.push(", name = ").push_bind(name);
        }
        if let Some(email) = fields.email {
            query.push(", email = ").push_bind(email);
        }
        if let Some(is_verified) = fields.email_verified {
            query.push(", email_verified = ").push_bind(is_verified);
        }
        if let Some(image) = fields.image {
            query.push(", image = ").push_bind(image);
        }
        if let Some(role) = role {
            query.push(", role = ").push_bind(role);
        }
        if let Some(is_banned) = fields.banned {
            query.push(", banned = ").push_bind(is_banned);
        }
        if let Some(reason) = fields.ban_reason {
            query.push(", ban_reason = ").push_bind(reason);
        }
        if let Some(ends_at) = fields.ban_expires {
            query.push(", ban_expires = ").push_bind(ends_at);
        }
        query.push(" WHERE id = ").push_bind(id.to_owned());
        query.build().execute(&mut *transaction).await?;
        transaction.commit().await?;
        self.find_user(id).await
    }
}

#[derive(Deserialize)]
struct UserQuery {
    id: String,
}

async fn show_user(State(auth): State<Auth>, headers: HeaderMap, uri: Uri) -> Result<Json<User>, AuthError> {
    auth.require_permission(&headers, &GET_USER).await?;
    let UserQuery { id } = parse_query(&uri)?;
    Ok(Json(auth.find_user(&id).await?))
}

#[derive(Deserialize)]
struct RoleBody {
    #[serde(flatten)]
    target: Target,
    role: Roles,
}

async fn set_role(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Changed>, AuthError> {
    auth.require_permission(&headers, &SET_ROLE).await?;
    let RoleBody { target, role } = parse(&body)?;
    let fields = UserFields {
        role: Some(role),
        ..UserFields::default()
    };
    let user = auth.change_user(&target.user_id, fields).await?;
    Ok(Json(Changed { user }))
}

#[derive(Deserialize)]
struct NewUser {
    email: String,
    name: String,
    password: Option<String>,
    role: Option<Roles>,
    data: Option<UserFields>,
}

async fn create_user(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Changed>, AuthError> {
    let current = auth.require_permission(&headers, &CREATE_USER).await?;
    let new: NewUser = parse(&body)?;
    let mut data = new.data.unwrap_or_default();
    data.role = new.role.or(data.role);
    check_fields(&current.user, &data)?;
    let role = data.role.unwrap_or_else(|| Roles::One(Role::User.name().to_owned()));
    let role = role.joined()?;
    let email = new.email.to_lowercase();
    if new.password.is_some_and(|password| !password.is_empty()) {
        return Err(PASSWORDS_DISABLED.into());
    }
    auth.check_email(&email, None).await?;
    let (id, now) = (random::id(), Timestamp::now());
    sqlx::query!(
        "INSERT INTO user (id, name, email, email_verified, image, role, banned, ban_reason, ban_expires, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        new.name,
        email,
        data.email_verified.unwrap_or_default(),
        data.image.flatten(),
        role,
        data.banned.unwrap_or_default(),
        data.ban_reason.flatten(),
        data.ban_expires.flatten(),
        now,
        now
    )
    .execute(&auth.pool)
    .await?;
    let user = auth.find_user(&id).await?;
    Ok(Json(Changed { user }))
}

#[derive(Deserialize)]
struct UpdateBody {
    #[serde(flatten)]
    target: Target,
    data: Map<String, Value>,
}

async fn update_user(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<User>, AuthError> {
    let current = auth.require_permission(&headers, &UPDATE_USER).await?;
    let UpdateBody {
        target: Target { user_id },
        data,
    } = parse(&body)?;
    let refuse = |code, message| Err(Refusal::new(StatusCode::BAD_REQUEST, code, message).into());
    if data.is_empty() {
        return refuse("NO_DATA_TO_UPDATE", "No data to update");
    }
    if data.contains_key("password") {
        return refuse(
            "PASSWORD_CANNOT_BE_UPDATED_VIA_UPDATE_USER",
            "Password cannot be updated through update-user. Use the set-user-password endpoint instead",
        );
    }
    if data.contains_key("id") {
        return refuse("USER_ID_CANNOT_BE_UPDATED", "User id cannot be updated");
    }
    let mut fields: UserFields = serde_json::from_value(Value::Object(data)).map_err(|error| AuthError::InvalidInput(error.to_string()))?;
    check_fields(&current.user, &fields)?;
    if fields.email.is_some() || fields.email_verified.is_some() {
        check_permission(&current.user, &SET_EMAIL)?;
    }
    let is_banned = fields.banned == Some(true);
    if is_banned && user_id == current.user.id {
        return refuse("YOU_CANNOT_BAN_YOURSELF", "You cannot ban yourself");
    }
    if let Some(email) = &mut fields.email {
        *email = email.to_lowercase();
        auth.check_email(email, Some(&user_id)).await?;
    }
    let user = auth.change_user(&user_id, fields).await?;
    if is_banned {
        auth.revoke_sessions(&user_id, None).await?;
    }
    Ok(Json(user))
}

/// How a column is compared with the text in an address.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Flag,
    Time,
}

const COLUMNS: [(&str, &str, Kind); 11] = [
    ("id", "id", Kind::Text),
    ("name", "name", Kind::Text),
    ("email", "email", Kind::Text),
    ("emailVerified", "email_verified", Kind::Flag),
    ("image", "image", Kind::Text),
    ("createdAt", "created_at", Kind::Time),
    ("updatedAt", "updated_at", Kind::Time),
    ("role", "role", Kind::Text),
    ("banned", "banned", Kind::Flag),
    ("banReason", "ban_reason", Kind::Text),
    ("banExpires", "ban_expires", Kind::Time),
];

fn column(field: &str) -> Option<(&'static str, Kind)> {
    let (_, column, kind) = COLUMNS.iter().find(|(name, ..)| *name == field)?;
    Some((column, *kind))
}

/// One condition for the list of users.
struct Condition {
    column: &'static str,
    kind: Kind,
    operator: &'static str,
    values: Vec<String>,
}

/// The list to show, read from an address.
#[derive(Default)]
struct UserList {
    conditions: Vec<Condition>,
    order: Option<(&'static str, bool)>,
    limit: Option<u32>,
    offset: Option<u32>,
}

impl UserList {
    /// Reads the parameters of better-auth. Returns nothing when a field does not exist.
    fn parse(query: &str) -> Result<Option<Self>, AuthError> {
        let pairs: Vec<_> = form_urlencoded::parse(query.as_bytes()).into_owned().collect();
        let all = |name: &str| -> Vec<String> {
            pairs
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .collect()
        };
        let first = |name: &str| pairs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        let invalid = |name: &str| AuthError::InvalidInput(format!("{name} is invalid"));

        let search_field = first("searchField").unwrap_or("email");
        if !["email", "name"].contains(&search_field) {
            return Err(invalid("searchField"));
        }
        let search_operator = first("searchOperator").unwrap_or("contains");
        if !["contains", "starts_with", "ends_with"].contains(&search_operator) {
            return Err(invalid("searchOperator"));
        }
        let searched: Vec<_> = first("searchValue")
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect();
        let filters = [
            (search_field, search_operator, searched),
            (
                first("filterField").unwrap_or("email"),
                first("filterOperator").unwrap_or("eq"),
                all("filterValue"),
            ),
        ];
        let mut conditions = Vec::new();
        for (field, operator, values) in filters {
            let operator = sql_operator(operator).ok_or_else(|| invalid("filterOperator"))?;
            if values.is_empty() {
                continue;
            }
            let Some((column, kind)) = column(field) else {
                return Ok(None);
            };
            conditions.push(Condition {
                column,
                kind,
                operator,
                values,
            });
        }
        let order = match first("sortBy").filter(|field| !field.is_empty()) {
            Some(field) => match column(field) {
                Some((column, _)) => Some((column, first("sortDirection") == Some("desc"))),
                None => return Ok(None),
            },
            None => None,
        };
        let number = |name| first(name).and_then(|text| text.parse().ok()).filter(|number| *number > 0);
        Ok(Some(Self {
            conditions,
            order,
            limit: number("limit"),
            offset: number("offset"),
        }))
    }

    fn push_conditions(&self, query: &mut QueryBuilder<MySql>) {
        query.push(" FROM user WHERE TRUE");
        for condition in &self.conditions {
            query.push(" AND ").push(condition.column);
            condition.push_comparison(query);
        }
    }
}

/// Translates an operator. Those for texts are followed by a pattern.
fn sql_operator(name: &str) -> Option<&'static str> {
    Some(match name {
        "eq" => " = ",
        "ne" => " <> ",
        "lt" => " < ",
        "lte" => " <= ",
        "gt" => " > ",
        "gte" => " >= ",
        "in" => " IN (",
        "not_in" => " NOT IN (",
        "contains" => " LIKE CONCAT('%', ",
        "starts_with" => " LIKE CONCAT('', ",
        "ends_with" => " LIKE CONCAT('%', '', ",
        _ => return None,
    })
}

impl Condition {
    fn push_comparison(&self, query: &mut QueryBuilder<MySql>) {
        query.push(self.operator);
        let is_list = self.operator.ends_with("IN (");
        for (index, value) in self.values.iter().enumerate().take(if is_list { usize::MAX } else { 1 }) {
            if index > 0 {
                query.push(", ");
            }
            match self.kind {
                Kind::Text => query.push_bind(value.clone()),
                Kind::Flag => query.push_bind(value == "true"),
                Kind::Time => query.push_bind(value.parse::<Timestamp>().ok()),
            };
        }
        if self.operator.ends_with("('%', ") || self.operator.ends_with("('', ") {
            query.push(", '%')");
        } else if self.operator.contains('(') {
            query.push(")");
        }
    }
}

#[derive(Serialize)]
struct Users {
    users: Vec<User>,
    total: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<u32>,
}

async fn list_users(State(auth): State<Auth>, headers: HeaderMap, RawQuery(query): RawQuery) -> Result<Json<Users>, AuthError> {
    auth.require_permission(&headers, &LIST_USERS).await?;
    let Some(list) = UserList::parse(query.as_deref().unwrap_or_default())? else {
        return Ok(Json(Users {
            users: Vec::new(),
            total: 0,
            limit: None,
            offset: None,
        }));
    };
    let mut page =
        QueryBuilder::new("SELECT id, name, email, email_verified, image, created_at, updated_at, role, banned, ban_reason, ban_expires");
    list.push_conditions(&mut page);
    if let Some((column, is_descending)) = list.order {
        page.push(" ORDER BY ").push(column).push(if is_descending { " DESC" } else { "" });
    }
    page.push(" LIMIT ")
        .push_bind(list.limit.unwrap_or(DEFAULT_LIST_LIMIT))
        .push(" OFFSET ")
        .push_bind(list.offset.unwrap_or_default());
    let mut count = QueryBuilder::new("SELECT COUNT(*)");
    list.push_conditions(&mut count);
    let (users, total) = tokio::try_join!(
        page.build_query_as().fetch_all(&auth.pool),
        count.build_query_scalar().fetch_one(&auth.pool)
    )?;
    Ok(Json(Users {
        users,
        total,
        limit: list.limit,
        offset: list.offset,
    }))
}

/// Passwords cannot be used to sign in, so none are stored.
async fn set_password(State(auth): State<Auth>, headers: HeaderMap) -> Result<(), AuthError> {
    auth.require_permission(&headers, &SET_PASSWORD).await?;
    Err(PASSWORDS_DISABLED.into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ban {
    #[serde(deserialize_with = "identifier")]
    user_id: String,
    ban_reason: Option<String>,
    /// In seconds. Bans without it never end.
    ban_expires_in: Option<i64>,
}

async fn ban(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Changed>, AuthError> {
    let current = auth.require_permission(&headers, &BAN).await?;
    let ban: Ban = parse(&body)?;
    if ban.user_id == current.user.id {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "YOU_CANNOT_BAN_YOURSELF", "You cannot ban yourself").into());
    }
    let reason = ban.ban_reason.filter(|reason| !reason.is_empty());
    let lifetime = ban.ban_expires_in.filter(|seconds| *seconds != 0);
    let fields = UserFields {
        banned: Some(true),
        ban_reason: Some(Some(reason.unwrap_or_else(|| DEFAULT_BAN_REASON.to_owned()))),
        ban_expires: Some(
            lifetime
                .and_then(TimeDelta::try_seconds)
                .map(|lifetime| Timestamp::now() + lifetime),
        ),
        ..UserFields::default()
    };
    let user = auth.change_user(&ban.user_id, fields).await?;
    auth.revoke_sessions(&user.id, None).await?;
    Ok(Json(Changed { user }))
}

async fn unban(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Changed>, AuthError> {
    auth.require_permission(&headers, &BAN).await?;
    let target: Target = parse(&body)?;
    let fields = UserFields {
        banned: Some(false),
        ban_reason: Some(None),
        ban_expires: Some(None),
        ..UserFields::default()
    };
    let user = auth.change_user(&target.user_id, fields).await?;
    Ok(Json(Changed { user }))
}

async fn remove_user(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Succeeded>, AuthError> {
    let current = auth.require_permission(&headers, &DELETE_USER).await?;
    let Target { user_id } = parse(&body)?;
    // The database does not tell the case of ids apart, so this compares the one that it finds.
    let found = sqlx::query_scalar!("SELECT id FROM user WHERE id = ?", user_id);
    let user_id = found.fetch_optional(&auth.pool).await?.ok_or(USER_NOT_FOUND)?;
    if user_id == current.user.id {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "YOU_CANNOT_REMOVE_YOURSELF", "You cannot remove yourself").into());
    }
    let remove = async || match delete_user(&auth, &user_id).await {
        Err(AuthError::Database(error)) => Err(error),
        outcome => Ok(outcome),
    };
    user_cleanup::finish(retry_locked(remove).await??);
    Ok(SUCCEEDED)
}

/// Returns what is left to do once the user is gone.
async fn delete_user(auth: &Auth, user_id: &str) -> Result<Vec<AfterDeletion>, AuthError> {
    let mut transaction = auth.pool.begin().await?;
    // This locks users. Whoever signs in locks theirs before their session, so sessions have to come second here as well.
    keep_an_administrator(&mut transaction, user_id, |_| None).await?;
    let left = auth.config.user_cleanups.run(&mut transaction, user_id).await?;
    sqlx::query!("DELETE FROM session WHERE user_id = ?", user_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query!("DELETE FROM account WHERE user_id = ?", user_id)
        .execute(&mut *transaction)
        .await?;
    let removed = sqlx::query!("DELETE FROM user WHERE id = ?", user_id)
        .execute(&mut *transaction)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(USER_NOT_FOUND.into());
    }
    transaction.commit().await?;
    Ok(left)
}

#[derive(Serialize)]
struct Sessions {
    sessions: Vec<Session>,
}

async fn list_sessions(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Sessions>, AuthError> {
    auth.require_permission(&headers, &LIST_SESSIONS).await?;
    let target: Target = parse(&body)?;
    let sessions = auth.sessions(&target.user_id).await?;
    Ok(Json(Sessions { sessions }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionBody {
    session_token: String,
}

async fn revoke_session(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Succeeded>, AuthError> {
    auth.require_permission(&headers, &REVOKE_SESSIONS).await?;
    let body: SessionBody = parse(&body)?;
    auth.delete_session(&body.session_token).await?;
    Ok(SUCCEEDED)
}

async fn revoke_sessions(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Succeeded>, AuthError> {
    auth.require_permission(&headers, &REVOKE_SESSIONS).await?;
    let target: Target = parse(&body)?;
    auth.revoke_sessions(&target.user_id, None).await?;
    Ok(SUCCEEDED)
}

/// Lets an administrator see the site as somebody else for an hour. A cookie remembers their own session.
async fn impersonate(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Response, AuthError> {
    let current = auth.require_permission(&headers, &IMPERSONATE).await?;
    let target: Target = parse(&body)?;
    let user = auth.find_user(&target.user_id).await?;
    if check_permission(&user, &IMPERSONATE).is_ok() {
        return Err(Refusal::new(
            StatusCode::FORBIDDEN,
            "YOU_CANNOT_IMPERSONATE_ADMINS",
            "You cannot impersonate admins",
        )
        .into());
    }
    if auth.is_banned(&user.id).await? {
        return Err(Refusal::new(StatusCode::FORBIDDEN, "BANNED_USER", super::oauth::BANNED_MESSAGE).into());
    }
    let session = auth
        .insert_session(NewSession {
            user_id: &user.id,
            lifetime: IMPERSONATION_LIFETIME,
            impersonated_by: Some(&current.user.id),
            headers: &headers,
        })
        .await?;
    let cookies = auth.impersonation_cookies(&headers, &current.session.token, &session.token);
    Ok((set_cookies(cookies), Json(SessionWithUser { session, user })).into_response())
}

async fn stop_impersonating(State(auth): State<Auth>, headers: HeaderMap) -> Result<Response, AuthError> {
    let current = auth.require_session(&headers).await?;
    let Some(admin_id) = &current.session.impersonated_by else {
        return Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "YOU_ARE_NOT_IMPERSONATING_ANYONE",
            "You are not impersonating anyone",
        )
        .into());
    };
    let (own, cookies) = auth.own_session(&headers, admin_id).await?.ok_or_else(|| {
        Refusal::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "FAILED_TO_FIND_ADMIN_SESSION",
            "Failed to find admin session",
        )
    })?;
    auth.delete_session(&current.session.token).await?;
    Ok((set_cookies(cookies), Json(own)).into_response())
}

#[derive(Deserialize)]
struct PermissionBody {
    permissions: Option<Map<String, Value>>,
}

#[derive(Serialize)]
struct Permission {
    error: Option<String>,
    success: bool,
}

async fn has_permission(State(auth): State<Auth>, headers: HeaderMap, body: Bytes) -> Result<Json<Permission>, AuthError> {
    let body: PermissionBody = parse(&body)?;
    let permissions = body
        .permissions
        .ok_or_else(|| AuthError::InvalidInput("invalid permission check. no permission(s) were passed.".to_owned()))?;
    let current = auth.require_session(&headers).await?;
    Ok(Json(Permission {
        error: None,
        success: access::allows_all(current.user.role.as_deref(), &permissions),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_addresses() {
        for email in ["a@example.test", "first.last+tag@mail.example.com"] {
            assert!(is_email(email), "{email}");
        }
        for email in [
            "a",
            "a@b",
            "@example.test",
            ".a@example.test",
            "a..b@example.test",
            "a b@example.test",
            "a@-x.test",
        ] {
            assert!(!is_email(email), "{email}");
        }
    }

    #[test]
    fn counts_administrators_who_can_do_something() {
        let is_capable = |role: Option<&str>, banned, ban_expires| {
            let user = Administrator {
                is_affected: false,
                role: role.map(str::to_owned),
                banned,
                ban_expires,
            };
            user.is_capable()
        };
        let (past, future) = (Timestamp::now() - TimeDelta::hours(1), Timestamp::now() + TimeDelta::hours(1));
        for role in ["admin", "editor,admin", "user, admin"] {
            assert!(is_capable(Some(role), None, None), "{role}");
        }
        for role in [None, Some(""), Some("editor"), Some("administrator"), Some("Admin")] {
            assert!(!is_capable(role, Some(false), None), "{role:?}");
        }
        assert!(is_capable(Some("admin"), Some(false), Some(future)));
        assert!(is_capable(Some("admin"), Some(true), Some(past)));
        assert!(!is_capable(Some("admin"), Some(true), Some(future)));
        assert!(!is_capable(Some("admin"), Some(true), None));
    }

    #[test]
    fn builds_comparisons() {
        let sql = |query: &str| {
            let list = UserList::parse(query).unwrap().unwrap();
            let mut query = QueryBuilder::new("");
            list.push_conditions(&mut query);
            query.into_sql()
        };
        assert_eq!(sql("searchValue=a"), " FROM user WHERE TRUE AND email LIKE CONCAT('%', ?, '%')");
        assert_eq!(
            sql("searchValue=a&searchOperator=starts_with&searchField=name"),
            " FROM user WHERE TRUE AND name LIKE CONCAT('', ?, '%')"
        );
        assert_eq!(
            sql("searchValue=a&searchOperator=ends_with"),
            " FROM user WHERE TRUE AND email LIKE CONCAT('%', '', ?)"
        );
        assert_eq!(
            sql("filterField=role&filterOperator=in&filterValue=a&filterValue=b"),
            " FROM user WHERE TRUE AND role IN (?, ?)"
        );
        assert!(UserList::parse("sortBy=password").unwrap().is_none());
        assert!(UserList::parse("searchField=role").is_err());
    }
}
