use axum::{Router, extract::State, routing::get};
use garde::Validate;
use serde::{Deserialize, Serialize, Serializer};
use sqlx::{FromRow, MySqlPool, QueryBuilder};

use crate::{
    AppState,
    access::{Role, action, resource},
    error::{AppError, Result},
    extract::{Id, Permitted, Reason, ValidJson, ValidQuery},
    listing::{Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    response::{Page, Success},
    time::Timestamp,
};

/// Bans that have run out stay in the database until the user signs in again.
const ACTIVE_BAN: &str = "(user.banned IS TRUE AND (user.ban_expires IS NULL OR user.ban_expires >= NOW(3)))";

/// Files take up space once they are stored. Uploads that were not finished within a day do not count any more.
/// Whoever looks at the site as somebody else does not count as a visit of that user.
const COLUMNS: &str = "user.id, user.email, user.name, user.image, COALESCE(user.role, 'user') AS roles, \
    (user.banned IS TRUE AND (user.ban_expires IS NULL OR user.ban_expires >= NOW(3))) AS banned, user.ban_reason, user.ban_expires, user.timezone, user.storage_quota_bytes, \
    (SELECT CAST(COALESCE(SUM(size_bytes), 0) AS SIGNED) FROM cloud_assets WHERE cloud_assets.user_id = user.id \
        AND (upload_status = 'ready' OR (upload_status IN ('preparing', 'uploading') AND updated_at >= NOW(3) - INTERVAL 1 DAY)) \
    ) AS storage_used_bytes, \
    (SELECT MAX(updated_at) FROM session WHERE session.user_id = user.id AND impersonated_by IS NULL) AS last_session_at, \
    user.created_at";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/users", get(users))
        .route("/users/{id}", get(user).patch(change_user))
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct UserSummary {
    id: String,
    email: String,
    name: String,
    image: Option<String>,
    #[serde(serialize_with = "as_list")]
    roles: String,
    banned: bool,
    ban_reason: Option<String>,
    ban_expires: Option<Timestamp>,
    timezone: String,
    storage_quota_bytes: i64,
    storage_used_bytes: i64,
    last_session_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// Roles are stored in one text, separated by commas.
fn as_list<S: Serializer>(roles: &str, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(roles.split(',').map(str::trim).filter(|role| !role.is_empty()))
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Sort {
    #[default]
    CreatedAt,
    Email,
    Name,
    StorageUsed,
}

impl Sort {
    fn column(self) -> &'static str {
        match self {
            Self::CreatedAt => "user.created_at",
            Self::Email => "user.email",
            Self::Name => "user.name",
            Self::StorageUsed => "storage_used_bytes",
        }
    }
}

fn is_role(role: &str, (): &()) -> garde::Result {
    role.parse::<Role>().map(drop).map_err(|_| Reason::InvalidValue.into())
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct UserQuery {
    q: Option<String>,
    #[garde(inner(custom(is_role)))]
    role: Option<String>,
    banned: Option<bool>,
    #[serde(default)]
    sort: Sort,
    #[serde(default)]
    order: Order,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

async fn users(
    _: Permitted<resource::User, action::List>,
    State(database): State<MySqlPool>,
    ValidQuery(query): ValidQuery<UserQuery>,
) -> Result<Page<UserSummary>> {
    let listing = Listing {
        columns: COLUMNS,
        from: "user",
        order: &query.order.by(query.sort.column(), "user.id"),
    };
    let users = listing
        .page(&database, Paging::new(query.page, query.limit), |users| {
            users.contains(&["user.email", "user.name"], query.q.as_deref());
            users.in_set("COALESCE(user.role, 'user')", query.role.as_deref());
            users.when(query.banned == Some(true), ACTIVE_BAN);
            users.when(query.banned == Some(false), &format!("NOT {ACTIVE_BAN}"));
        })
        .await?;
    Ok(users)
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct UserDetail {
    #[serde(flatten)]
    #[sqlx(flatten)]
    summary: UserSummary,
    email_verified: bool,
    updated_at: Timestamp,
}

/// An account of another service that the user signs in with. Its tokens stay here.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    id: String,
    provider_id: String,
    account_id: String,
    created_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    storage_used_bytes: i64,
    mail_accounts: i64,
    events: i64,
    assets: i64,
    comments: i64,
}

#[derive(Serialize)]
struct UserOverview {
    user: UserDetail,
    accounts: Vec<Account>,
    usage: Usage,
}

async fn find_user(database: &MySqlPool, id: &str) -> Result<UserDetail> {
    let mut query = QueryBuilder::new("SELECT ");
    query
        .push(COLUMNS)
        .push(", user.email_verified, user.updated_at FROM user WHERE user.id = ")
        .push_bind(id);
    query.build_query_as().fetch_optional(database).await?.ok_or(AppError::NotFound)
}

async fn user(
    _: Permitted<resource::User, action::Get>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<UserOverview>> {
    let user = find_user(&database, &id).await?;
    let accounts = sqlx::query_as!(
        Account,
        "SELECT id, provider_id, account_id, created_at FROM account WHERE user_id = ? ORDER BY created_at, id",
        id
    )
    .fetch_all(&database);
    let counts = sqlx::query!(
        r#"
        SELECT (SELECT COUNT(*) FROM mail_accounts WHERE user_id = user.id) AS "mail_accounts!",
               (SELECT COUNT(*) FROM calendar_event WHERE user_id = user.id) AS "events!",
               (SELECT COUNT(*) FROM cloud_assets WHERE user_id = user.id) AS "assets!",
               (SELECT COUNT(*) FROM comments WHERE userId = user.id) AS "comments!"
        FROM user
        WHERE id = ?
        "#,
        id
    )
    .fetch_one(&database);
    let (accounts, counts) = tokio::try_join!(accounts, counts)?;
    let usage = Usage {
        storage_used_bytes: user.summary.storage_used_bytes,
        mail_accounts: counts.mail_accounts,
        events: counts.events,
        assets: counts.assets,
        comments: counts.comments,
    };
    Ok(Success(UserOverview { user, accounts, usage }))
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
struct UserChanges {
    #[garde(range(min = 0))]
    storage_quota_bytes: i64,
}

async fn change_user(
    _: Permitted<resource::User, action::Update>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
    ValidJson(changes): ValidJson<UserChanges>,
) -> Result<Success<UserDetail>> {
    sqlx::query!(
        "UPDATE user SET storage_quota_bytes = ?, updated_at = ? WHERE id = ?",
        changes.storage_quota_bytes,
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(Success(find_user(&database, &id).await?))
}
