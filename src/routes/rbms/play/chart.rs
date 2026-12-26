//! What was played on charts.

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE, header::USER_AGENT},
    response::IntoResponse,
};

use crate::{
    domain::Domain,
    extract::ForwardedFor,
    heavy::{self, Lane},
    rbms::{
        Code, Rbms, RbmsError, Result,
        extract::{GameToken, RbmsPath, RbmsQuery, parse},
        limits::Limit,
        replay::{NewReplay, ReplayQuery, ReplaySummary, UploadedReplay},
        room::Kind,
        score::{
            Sender, Submitted,
            input::{BestQuery, RankingQuery, ScoreSubmission},
            record::ScoreRecord,
        },
    },
};

const fn status_of(is_new: bool) -> StatusCode {
    if is_new { StatusCode::CREATED } else { StatusCode::OK }
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    let agent = headers.get(USER_AGENT)?;
    Some(String::from_utf8_lossy(agent.as_bytes()).into_owned())
}

/// Stores a run. The game never sends a run again after a refusal, so only what is wrong with the run itself may refuse it. Refusals are
/// written down.
pub async fn submit_score(
    State(rbms): State<Rbms>,
    GameToken(account): GameToken,
    client: ForwardedFor,
    request: Request,
) -> Result<(StatusCode, Json<Submitted>)> {
    rbms.limits.count(Limit::ScoreSubmit, &account.id)?;
    let agent = user_agent(request.headers());
    let sender = Sender {
        address: client.address(),
        user_agent: agent.as_deref(),
    };
    let checked = async {
        let (body, place) = rbms.room.receive(Kind::Run, request).await?;
        let input: ScoreSubmission = parse(&body)?;
        rbms.check_score(&account, &input).await?;
        Ok::<_, RbmsError>((input, place))
    };
    let (input, place) = match checked.await {
        Ok(checked) => checked,
        Err(error) => {
            // Neither a failure of the server nor a body that nobody has read says anything about the run.
            if !matches!(
                error.code(),
                Code::InternalError | Code::ServiceUnavailable | Code::IrPayloadTooLarge
            ) {
                rbms.record_refusal(&account, sender).await;
            }
            return Err(error);
        }
    };
    let submitted = rbms.finish("score", place, move |rbms| async move {
        let sender = Sender {
            address: client.address(),
            user_agent: agent.as_deref(),
        };
        rbms.submit_score(&account, input, sender).await
    });
    let submitted = submitted.await?;
    Ok((status_of(submitted.is_new), Json(submitted)))
}

pub async fn ranking(
    State(rbms): State<Rbms>,
    RbmsQuery(query): RbmsQuery<RankingQuery>,
    RbmsPath(hash): RbmsPath<String>,
) -> Result<Json<Vec<ScoreRecord>>> {
    let Some(chart) = rbms.chart_at(&hash).await? else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(rbms.chart_ranking(&chart.sha256, &query).await?))
}

/// Answers with `null` for a chart or a player that nobody knows, too.
pub async fn best(
    State(rbms): State<Rbms>,
    RbmsQuery(query): RbmsQuery<BestQuery>,
    RbmsPath(hash): RbmsPath<String>,
) -> Result<Json<Option<ScoreRecord>>> {
    let Some(chart) = rbms.chart_at(&hash).await? else {
        return Ok(Json(None));
    };
    Ok(Json(rbms.chart_best(&chart.sha256, &query).await?))
}

pub async fn replays(
    State(rbms): State<Rbms>,
    RbmsQuery(query): RbmsQuery<ReplayQuery>,
    RbmsPath(hash): RbmsPath<String>,
) -> Result<Json<Vec<ReplaySummary>>> {
    let Some(chart) = rbms.chart_at(&hash).await? else {
        return Ok(Json(Vec::new()));
    };
    let account = match &query.player {
        Some(login_id) => match rbms.find_player(login_id).await? {
            Some(account) => Some(account.id),
            None => return Ok(Json(Vec::new())),
        },
        None => None,
    };
    Ok(Json(rbms.replays(&chart.sha256, account.as_deref(), query.limit).await?))
}

pub async fn upload_replay(
    State(rbms): State<Rbms>,
    GameToken(account): GameToken,
    RbmsPath(hash): RbmsPath<String>,
    request: Request,
) -> Result<(StatusCode, Json<UploadedReplay>)> {
    rbms.limits.count(Limit::ReplayUpload, &account.id)?;
    let (body, place) = rbms.room.receive(Kind::Replay, request).await?;
    // The work goes on without whoever waits for it, and so does the place.
    let read = move || (parse::<NewReplay>(&body).and_then(NewReplay::prepare), place);
    let (replay, place) = heavy::run(Domain::Rbms, Lane::Shared, read).await?;
    let replay = replay?;
    let uploaded = rbms.finish("replay", place, move |rbms| async move {
        rbms.store_replay(&account, &hash, replay).await
    });
    let uploaded = uploaded.await?;
    Ok((status_of(uploaded.is_new), Json(uploaded)))
}

pub async fn replay(State(rbms): State<Rbms>, RbmsPath(id): RbmsPath<String>) -> Result<impl IntoResponse> {
    Ok(([(CONTENT_TYPE, "application/json")], rbms.replay_json(&id).await?))
}
