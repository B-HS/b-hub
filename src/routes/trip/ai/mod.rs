//! What users ask models about their trips. The answers come later: the page looks at the conversation until they are there.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::extract::{RawQuery, State};
use serde::Serialize;
use url::form_urlencoded;

use super::{
    request::{Body, Ids},
    visitor::{TripUser, Visitor},
};
use crate::{
    response::Success,
    trip::{
        Applied, Conversation, Decided, Decision, INVALID, KeyStatus, Model, NewJob, NewKey, Provider, QueuedJob, Result, RetriedJob, Trip,
    },
};

type Answer<T> = Result<Success<T>>;

#[derive(Serialize)]
pub struct RemovedKey {
    provider: Provider,
}

fn read_provider(name: &str) -> Result<Provider> {
    name.parse().map_err(|_| INVALID.into())
}

pub async fn keys(State(trip): State<Trip>, visitor: Visitor) -> Answer<Vec<KeyStatus>> {
    trip.ai_keys(&visitor.id).await.map(Success)
}

pub async fn save_key(State(trip): State<Trip>, user: TripUser, Ids(provider): Ids<String>, body: Body) -> Answer<KeyStatus> {
    let (provider, key): (_, NewKey) = (read_provider(&provider)?, body.read()?);
    trip.save_ai_key(&user.id, provider, &key).await.map(Success)
}

pub async fn remove_key(State(trip): State<Trip>, user: TripUser, Ids(provider): Ids<String>) -> Answer<RemovedKey> {
    let provider = read_provider(&provider)?;
    trip.remove_ai_key(&user.id, provider).await?;
    Ok(Success(RemovedKey { provider }))
}

/// Lists the models of one provider. `refresh=1` asks the provider again.
pub async fn models(State(trip): State<Trip>, visitor: Visitor, RawQuery(query): RawQuery) -> Answer<Arc<[Model]>> {
    let query = query.unwrap_or_default();
    let value = |name: &str| {
        form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    let provider = read_provider(&value("provider").unwrap_or_default())?;
    let is_refresh = value("refresh").is_some_and(|value| value == "1");
    trip.ai_models(&visitor.id, provider, is_refresh).await.map(Success)
}

pub async fn conversation(State(trip): State<Trip>, visitor: Visitor, Ids(id): Ids<String>) -> Answer<Conversation> {
    trip.ai_conversation(&visitor.id, &id).await.map(Success)
}

pub async fn create_job(State(trip): State<Trip>, user: TripUser, body: Body) -> Answer<QueuedJob> {
    let new: NewJob = body.read()?;
    let job = trip.create_ai_job(&user.id, &new).await?;
    trip.start_ai_job(job.job_id.clone());
    Ok(Success(job))
}

pub async fn retry_job(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Answer<RetriedJob> {
    let job = trip.retry_ai_job(&user.id, &id).await?;
    trip.start_ai_job(job.job_id.clone());
    Ok(Success(job))
}

pub async fn decide_proposal(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>, body: Body) -> Answer<Decided> {
    let decision: Decision = body.read()?;
    trip.decide_proposal(&user.id, &id, decision).await.map(Success)
}

pub async fn apply_proposal(State(trip): State<Trip>, user: TripUser, Ids(id): Ids<String>) -> Answer<Applied> {
    trip.apply_proposal(&user.id, &id).await.map(Success)
}
