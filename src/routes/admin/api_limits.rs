use axum::{
    Router,
    extract::State,
    routing::{get, put},
};
use garde::Validate;
use serde::Deserialize;

use crate::{
    AppState,
    access::{action, resource},
    api_limit::{ApiLimitOverview, ApiLimits, MAX_PER_MINUTE},
    error::Result,
    extract::{Id, Permitted, ValidJson},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api-limits", get(overview))
        .route("/api-limits/default", put(change_default))
        .route("/api-limits/users/{id}", put(change).delete(reset))
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
struct NewLimit {
    #[garde(range(min = 1, max = MAX_PER_MINUTE))]
    per_minute: u32,
}

async fn overview(_: Permitted<resource::ApiToken, action::Read>, State(limits): State<ApiLimits>) -> Result<Success<ApiLimitOverview>> {
    Ok(Success(limits.overview().await?))
}

async fn change_default(
    _: Permitted<resource::ApiToken, action::Write>,
    State(limits): State<ApiLimits>,
    ValidJson(limit): ValidJson<NewLimit>,
) -> Result<Success<ApiLimitOverview>> {
    limits.change_default(limit.per_minute).await?;
    Ok(Success(limits.overview().await?))
}

async fn change(
    _: Permitted<resource::ApiToken, action::Write>,
    State(limits): State<ApiLimits>,
    Id(user_id): Id<String>,
    ValidJson(limit): ValidJson<NewLimit>,
) -> Result<Success<ApiLimitOverview>> {
    limits.change(&user_id, Some(limit.per_minute)).await?;
    Ok(Success(limits.overview().await?))
}

async fn reset(
    _: Permitted<resource::ApiToken, action::Write>,
    State(limits): State<ApiLimits>,
    Id(user_id): Id<String>,
) -> Result<Success<ApiLimitOverview>> {
    limits.change(&user_id, None).await?;
    Ok(Success(limits.overview().await?))
}
