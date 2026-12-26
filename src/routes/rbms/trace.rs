//! Traces of runs and the layouts of charts. Neither is ever sent back.

#[cfg(test)]
mod tests;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    routing::{get, post, put},
};

use crate::{
    AppState,
    domain::Domain,
    heavy::{self, Lane},
    rbms::{
        Code, Rbms, RbmsError, Result,
        chart::ChartHashes,
        extract::{AdminToken, GameToken, RbmsPath, SiteAccount, parse, read_json},
        limits::{Limit, body},
        room::Kind,
        trace::{
            PreparedPattern, RepeatedTraces, Sharing, TraceUsage, UploadedTrace,
            input::{NewSharing, TraceUpload},
            pattern::{PatternCoverage, PatternOutcome, RepeatedPatterns, StoredPattern},
        },
    },
    response::Success,
};

const MD5_FIELD: &str = "md5";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/charts/{hash}/traces", post(upload).layer(DefaultBodyLimit::max(body::TRACE)))
        .route(
            "/fe/me/traces/sharing",
            get(sharing).put(change_sharing).layer(DefaultBodyLimit::max(body::AI)),
        )
        .route("/admin/traces/usage", get(usage))
        .route(
            "/admin/traces/recompute",
            post(repeat_traces).layer(DefaultBodyLimit::max(body::AI)),
        )
        .route(
            "/admin/chart-patterns/{md5}",
            put(store_pattern).layer(DefaultBodyLimit::max(body::CHART_PATTERN)),
        )
        .route("/admin/chart-patterns/coverage", get(coverage))
        .route(
            "/admin/chart-patterns/recompute",
            post(repeat_patterns).layer(DefaultBodyLimit::max(body::CHART_PATTERN_RECOMPUTE)),
        )
}

/// Stores how a run went. The game never sends a trace again after a refusal, so only what is wrong with the trace itself may refuse it.
async fn upload(
    State(rbms): State<Rbms>,
    GameToken(account): GameToken,
    RbmsPath(hash): RbmsPath<String>,
    request: Request,
) -> Result<(StatusCode, Json<UploadedTrace>)> {
    rbms.limits.count(Limit::TraceUpload, &account.id)?;
    if ChartHashes::of(&hash) == ChartHashes::default() {
        return Err(Code::IrChartNotFound.into());
    }
    let (body, place) = rbms.room.receive_trace(&account.id, request).await?;
    let read = move || (parse::<TraceUpload>(&body), place);
    let (upload, place) = heavy::run(Domain::Rbms, Lane::Shared, read).await?;
    let upload = upload?;
    rbms.refuse_blocked(upload.hashes()).await?;
    let stored = rbms.finish("trace", place, move |rbms| async move {
        rbms.store_trace(&account, &hash, upload).await
    });
    let stored = stored.await?;
    let status = if stored.is_new { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(stored)))
}

async fn sharing(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<Sharing>> {
    Ok(Success(rbms.sharing(&account).await?))
}

async fn change_sharing(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Success<Sharing>> {
    rbms.limits.count(Limit::TraceShare, &account.id)?;
    let input: NewSharing = read_json(request).await?;
    Ok(Success(rbms.change_sharing(&account, input.rival_segments).await?))
}

async fn usage(State(rbms): State<Rbms>, _: AdminToken) -> Result<Success<TraceUsage>> {
    Ok(Success(rbms.trace_usage().await?))
}

async fn repeat_traces(State(rbms): State<Rbms>, AdminToken(admin): AdminToken, request: Request) -> Result<Success<RepeatedTraces>> {
    rbms.limits.count(Limit::TraceRecompute, &admin.id)?;
    Ok(Success(rbms.repeat_traces(&read_json(request).await?).await?))
}

async fn store_pattern(
    State(rbms): State<Rbms>,
    AdminToken(admin): AdminToken,
    RbmsPath(md5): RbmsPath<String>,
    request: Request,
) -> Result<(StatusCode, Success<StoredPattern>)> {
    rbms.limits.count(Limit::ChartPatternWrite, &admin.id)?;
    if ChartHashes::of(&md5).md5.is_none() {
        return Err(RbmsError::invalid(MD5_FIELD, "invalid_format"));
    }
    let (body, place) = rbms.room.receive(Kind::Pattern, request).await?;
    let read = move || (PreparedPattern::read(&body), place);
    let (pattern, place) = heavy::run(Domain::Rbms, Lane::Shared, read).await?;
    let pattern = pattern?;
    if pattern.upload().md5 != md5 {
        return Err(RbmsError::from(Code::IrChartPatternInvalid)
            .with_field(MD5_FIELD)
            .with_reason("md5_mismatch"));
    }
    rbms.refuse_blocked(pattern.upload().hashes()).await?;
    let account = rbms.account_of_admin(&admin).await?;
    let stored = rbms.finish("chart-pattern", place, move |rbms| async move {
        let uploaded_by = account.as_ref().map(|account| account.id.as_str());
        rbms.store_pattern(pattern, uploaded_by).await
    });
    let stored = stored.await?;
    let status = if stored.outcome == PatternOutcome::Created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Success(stored)))
}

async fn coverage(State(rbms): State<Rbms>, _: AdminToken) -> Result<Success<PatternCoverage>> {
    Ok(Success(rbms.pattern_coverage().await?))
}

async fn repeat_patterns(State(rbms): State<Rbms>, AdminToken(admin): AdminToken, request: Request) -> Result<Success<RepeatedPatterns>> {
    rbms.limits.count(Limit::ChartPatternRecompute, &admin.id)?;
    Ok(Success(rbms.repeat_patterns(&read_json(request).await?).await?))
}
