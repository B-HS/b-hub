use axum::extract::State;
use garde::Validate;
use serde::Deserialize;

use crate::{
    error::Result,
    extract::{CurrentUser, ValidJson, ValidQuery},
    mail::{HistoricalSync, HistoricalSyncRequest, Mail, SyncRequest, SyncStatus, SyncSummary},
    response::Success,
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct StatusQuery {
    #[garde(range(min = 1))]
    account_id: i32,
}

pub async fn synchronize(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(request): ValidJson<SyncRequest>,
) -> Result<Success<SyncSummary>> {
    mail.synchronize(user.id, request).await.map(Success)
}

pub async fn synchronize_history(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(request): ValidJson<HistoricalSyncRequest>,
) -> Result<Success<HistoricalSync>> {
    mail.synchronize_history(user.id, request).await.map(Success)
}

pub async fn status(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<StatusQuery>,
) -> Result<Success<SyncStatus>> {
    mail.sync_status(query.account_id, &user.id).await.map(Success)
}
