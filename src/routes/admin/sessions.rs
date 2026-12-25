use axum::{
    Router,
    extract::State,
    routing::{delete, get},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{CurrentSession, Id, Permitted, ValidQuery},
    listing::{Listing, MAX_LIMIT, Order, Paging, default_limit, first_page},
    response::{Page, Success},
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", delete(end_session))
}

/// A session without its token, which would let everybody who sees the list act as the user.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionSummary {
    id: String,
    user_id: String,
    user_email: String,
    ip_address: Option<String>,
    user_agent: Option<String>,
    impersonated_by: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    expires_at: Timestamp,
    /// Whether the request itself was made with it.
    #[sqlx(skip)]
    is_current: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SessionState {
    #[default]
    Active,
    Expired,
    All,
}

#[derive(Clone, Copy, Default, Deserialize)]
enum Sort {
    #[default]
    #[serde(rename = "createdAt")]
    Creation,
    #[serde(rename = "updatedAt")]
    Update,
    #[serde(rename = "expiresAt")]
    Expiry,
}

impl Sort {
    fn column(self) -> &'static str {
        match self {
            Self::Creation => "session.created_at",
            Self::Update => "session.updated_at",
            Self::Expiry => "session.expires_at",
        }
    }
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct SessionQuery {
    q: Option<String>,
    user_id: Option<String>,
    #[serde(default)]
    state: SessionState,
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

async fn sessions(
    _: Permitted<resource::Session, action::List>,
    CurrentSession(current): CurrentSession,
    State(database): State<MySqlPool>,
    ValidQuery(query): ValidQuery<SessionQuery>,
) -> Result<Page<SessionSummary>> {
    let listing = Listing {
        columns: "session.id, session.user_id, user.email AS user_email, session.ip_address, session.user_agent, \
                  session.impersonated_by, session.created_at, session.updated_at, session.expires_at",
        from: "session JOIN user ON user.id = session.user_id",
        order: &query.order.by(query.sort.column(), "session.id"),
    };
    let mut sessions: Page<SessionSummary> = listing
        .page(&database, Paging::new(query.page, query.limit), |sessions| {
            sessions.contains(&["user.email"], query.q.as_deref());
            sessions.equals("session.user_id", query.user_id.clone());
            sessions.when(query.state == SessionState::Active, "session.expires_at >= NOW(3)");
            sessions.when(query.state == SessionState::Expired, "session.expires_at < NOW(3)");
        })
        .await?;
    for session in &mut sessions.items {
        session.is_current = session.id == current.session.id;
    }
    Ok(sessions)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EndedSession {
    id: String,
    user_id: String,
}

async fn end_session(
    _: Permitted<resource::Session, action::Revoke>,
    State(database): State<MySqlPool>,
    Id(id): Id<String>,
) -> Result<Success<EndedSession>> {
    let user_id = sqlx::query_scalar!("SELECT user_id FROM session WHERE id = ?", id)
        .fetch_optional(&database)
        .await?
        .ok_or(AppError::NotFound)?;
    let ended = sqlx::query!("DELETE FROM session WHERE id = ?", id).execute(&database).await?;
    if ended.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Success(EndedSession { id, user_id }))
}
