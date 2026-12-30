use axum::{
    extract::State,
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::Deserialize;

use crate::{
    error::Result,
    extract::{CurrentUser, ListQuery, ValidJson, ValidQuery},
    listing::{DEFAULT_RECORDS, MAX_RECORDS},
    mail::{HistoricalSync, HistoricalSyncRequest, Mail, OwnLogFilter, SyncLog, SyncRequest, SyncSummary},
    response::{Page, Success},
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct StatusQuery {
    /// Without it, the answer is a list of all accounts.
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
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
) -> Result<Response> {
    Ok(match query.account_id {
        Some(id) => Success(mail.sync_status(id, &user.id).await?).into_response(),
        None => Success(mail.sync_statuses(&user.id, None).await?).into_response(),
    })
}

pub async fn logs(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ListQuery(filter, paging): ListQuery<OwnLogFilter, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<SyncLog>> {
    mail.sync_logs(&user.id, filter, paging).await
}
