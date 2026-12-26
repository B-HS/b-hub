//! What administrators decide about builds and charts.

use axum::{
    extract::{Request, State},
    http::StatusCode,
};

use crate::{
    rbms::{
        Rbms, Result,
        build::{Blocked, BlockedCharts, Build, SourceSummary},
        extract::{AdminSession, AdminToken, RbmsJson, read_json},
        limits::Limit,
    },
    response::Success,
};

pub async fn builds(State(rbms): State<Rbms>, _: AdminSession) -> Result<Success<Vec<Build>>> {
    Ok(Success(rbms.builds().await?))
}

pub async fn store_build(
    State(rbms): State<Rbms>,
    _: AdminSession,
    RbmsJson(build): RbmsJson<Build>,
) -> Result<(StatusCode, Success<Build>)> {
    rbms.store_build(&build).await?;
    Ok((StatusCode::CREATED, Success(build)))
}

pub async fn blocked_sources(State(rbms): State<Rbms>, _: AdminToken) -> Result<Success<Vec<SourceSummary>>> {
    Ok(Success(rbms.blocked_sources().await?))
}

pub async fn block_charts(State(rbms): State<Rbms>, AdminToken(admin): AdminToken, request: Request) -> Result<Success<Blocked>> {
    rbms.limits.count(Limit::ChartBlocklistWrite, &admin.id)?;
    let input: BlockedCharts = read_json(request).await?;
    let account = rbms.account_of_admin(&admin).await?;
    let added_by = account.as_ref().map(|account| account.id.as_str());
    Ok(Success(rbms.block_charts(&input, added_by).await?))
}
