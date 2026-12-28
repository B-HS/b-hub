use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool, types::Json};

use crate::{
    AppState,
    access::{action, resource},
    api_limit::effective,
    api_token::StoredPermissions,
    error::{AppError, Result},
    extract::{Id, Permitted, ValidQuery},
    listing::{Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    response::{Page, Success},
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api-tokens", get(tokens))
        .route("/api-tokens/{id}", delete(revoke_token))
}

/// A token as administrators see it. Not even its hash is shown.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenSummary {
    id: i32,
    user_id: String,
    user_email: String,
    name: Option<String>,
    last4: Option<String>,
    permissions: StoredPermissions,
    /// How many requests all programs of the user may send in a minute, or null when there is no limit.
    per_minute: Option<u32>,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(FromRow)]
struct TokenRow {
    id: i32,
    user_id: String,
    user_email: String,
    user_role: Option<String>,
    name: Option<String>,
    last4: Option<String>,
    permissions: Option<Json<Vec<String>>>,
    own_limit: Option<u32>,
    default_limit: Option<u32>,
    expires_at: Option<Timestamp>,
    last_used_at: Option<Timestamp>,
    created_at: Timestamp,
}

impl From<TokenRow> for TokenSummary {
    fn from(row: TokenRow) -> Self {
        Self {
            id: row.id,
            user_id: row.user_id,
            user_email: row.user_email,
            name: row.name,
            last4: row.last4,
            permissions: row.permissions.into(),
            per_minute: effective(row.user_role.as_deref(), row.own_limit, row.default_limit),
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
            created_at: row.created_at,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TokenState {
    Active,
    Expired,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct TokenQuery {
    q: Option<String>,
    user_id: Option<String>,
    state: Option<TokenState>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

async fn tokens(
    _: Permitted<resource::ApiToken, action::Read>,
    State(database): State<MySqlPool>,
    ValidQuery(query): ValidQuery<TokenQuery>,
) -> Result<Page<TokenSummary>> {
    let listing = Listing {
        columns: "api_token.id, api_token.user_id, user.email AS user_email, user.role AS user_role, api_token.name, api_token.last4, \
                  api_token.permissions, api_limit.requests_per_minute AS own_limit, \
                  (SELECT requests_per_minute FROM api_limit_default) AS default_limit, api_token.expires_at, \
                  api_token.last_used_at, api_token.created_at",
        from: "api_token JOIN user ON user.id = api_token.user_id LEFT JOIN api_limit ON api_limit.user_id = user.id",
        order: &Order::Desc.by("api_token.created_at", "api_token.id"),
    };
    let tokens = listing
        .page::<TokenRow>(&database, Paging::new(query.page, query.limit), |tokens| {
            tokens.contains(&["user.email", "api_token.name"], query.q.as_deref());
            tokens.equals("api_token.user_id", query.user_id.clone());
            tokens.when(
                query.state == Some(TokenState::Active),
                "(api_token.expires_at IS NULL OR api_token.expires_at >= NOW(3))",
            );
            tokens.when(query.state == Some(TokenState::Expired), "api_token.expires_at < NOW(3)");
        })
        .await?;
    Ok(Page {
        items: tokens.items.into_iter().map(Into::into).collect(),
        page: tokens.page,
        limit: tokens.limit,
        total: tokens.total,
    })
}

#[derive(Serialize)]
struct RevokedToken {
    id: i32,
}

async fn revoke_token(
    _: Permitted<resource::ApiToken, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
) -> Result<Success<RevokedToken>> {
    let deleted = sqlx::query!("DELETE FROM api_token WHERE id = ?", id).execute(&database).await?;
    if deleted.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Success(RevokedToken { id }))
}
