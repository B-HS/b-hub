use axum::{Router, extract::State, routing::get};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    error::{AppError, Result},
    extract::{CurrentUser, Permitted, ValidQuery},
    listing::{Listing, Order, Paging, Until, first_page},
    response::Page,
    time::Timestamp,
};

const MAX_LIMIT: u32 = 200;
const DEFAULT_LIMIT: u32 = 30;

const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

pub fn router() -> Router<AppState> {
    Router::new().route("/requests", get(requests))
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestSummary {
    id: i32,
    method: String,
    path: String,
    status_code: i32,
    /// Only those who may look at users are told who they are, where they are, and what they use.
    user_id: Option<String>,
    user_email: Option<String>,
    ip: Option<String>,
    user_agent: Option<String>,
    duration_ms: Option<i32>,
    error_code: Option<String>,
    created_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct RequestQuery {
    path: Option<String>,
    #[garde(range(min = 100, max = 599))]
    status: Option<i32>,
    #[serde(default)]
    failed_only: bool,
    user_id: Option<String>,
    from: Option<Timestamp>,
    to: Option<Until>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

async fn requests(
    _: Permitted<resource::Log, action::Read>,
    user: CurrentUser,
    State(database): State<MySqlPool>,
    ValidQuery(query): ValidQuery<RequestQuery>,
) -> Result<Page<RequestSummary>> {
    let may_see_users = user.can(Resource::User, Action::Get);
    if query.user_id.is_some() && !may_see_users {
        return Err(AppError::Forbidden);
    }
    let listing = Listing {
        columns: if may_see_users {
            "log.id, log.method, log.path, log.status_code, log.user_id, user.email AS user_email, log.ip, log.user_agent, \
             log.duration_ms, log.error_code, log.created_at"
        } else {
            "log.id, log.method, log.path, log.status_code, NULL AS user_id, NULL AS user_email, NULL AS ip, NULL AS user_agent, \
             log.duration_ms, log.error_code, log.created_at"
        },
        from: "api_request_log AS log LEFT JOIN user ON user.id = log.user_id",
        order: &Order::Desc.by("log.created_at", "log.id"),
    };
    let requests = listing
        .page(&database, Paging::new(query.page, query.limit), |requests| {
            requests.contains(&["log.path"], query.path.as_deref());
            requests.equals("log.status_code", query.status);
            requests.when(query.failed_only, "log.status_code >= 400");
            requests.equals("log.user_id", query.user_id.clone());
            requests.between("log.created_at", query.from, query.to.map(Into::into));
        })
        .await?;
    Ok(requests)
}
