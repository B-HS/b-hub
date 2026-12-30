use axum::{
    Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{Id, ListQuery, Permitted, ValidJson, ValidQuery},
    listing::{DEFAULT_RECORDS, MAX_RECORDS},
    mail::{
        AccountFilter, AccountOverview, AccountWithFolders, LogStatus, Mail, RecordFilter, SessionStatus, SyncSession, SyncStart,
        UploadFilter, UploadOrder, UploadSummary, UserSyncLog, UserUpload,
    },
    response::{DeletedId, Page, Success},
};

type MayRead = Permitted<resource::Mail, action::Read>;
type MayWrite = Permitted<resource::Mail, action::Write>;
type MayDelete = Permitted<resource::Mail, action::Delete>;

/// Synchronizing an account is limited together with what users do themselves, so its route is added there.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/accounts", get(accounts))
        .route("/accounts/{id}", get(account).patch(switch_account))
        .route("/sync-logs", get(sync_logs))
        .route("/sync-sessions", get(sync_sessions))
        .route("/uploads", get(uploads))
        .route("/uploads/summary", get(summarize_uploads))
        .route("/uploads/{id}", delete(remove_upload))
}

#[derive(Deserialize, Serialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct Activity {
    is_active: bool,
}

#[derive(Serialize)]
struct Switched {
    id: i32,
    #[serde(flatten)]
    activity: Activity,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Synchronization {
    account_id: i32,
    state: SyncStart,
}

async fn accounts(
    _: MayRead,
    State(mail): State<Mail>,
    ListQuery(filter, paging): ListQuery<AccountFilter>,
) -> Result<Page<AccountOverview>> {
    Ok(mail.all_accounts(filter, paging).await?)
}

async fn account(_: MayRead, State(mail): State<Mail>, Id(id): Id) -> Result<Success<AccountWithFolders>> {
    mail.account_of_anyone(id).await.map(Success)
}

async fn switch_account(
    _: MayWrite,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(activity): ValidJson<Activity>,
) -> Result<Success<Switched>> {
    mail.switch_account(id, activity.is_active).await?;
    Ok(Success(Switched { id, activity }))
}

/// Answers before the synchronization has ended, because that can take minutes.
pub async fn synchronize(_: MayWrite, State(mail): State<Mail>, Id(account_id): Id) -> Result<(StatusCode, Success<Synchronization>)> {
    let state = mail.start_synchronizing(account_id).await?;
    Ok((StatusCode::ACCEPTED, Success(Synchronization { account_id, state })))
}

async fn sync_logs(
    _: MayRead,
    State(mail): State<Mail>,
    ListQuery(filter, paging): ListQuery<RecordFilter<LogStatus>, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<UserSyncLog>> {
    Ok(mail.all_sync_logs(filter, paging).await?)
}

async fn sync_sessions(
    _: MayRead,
    State(mail): State<Mail>,
    ListQuery(filter, paging): ListQuery<RecordFilter<SessionStatus>, MAX_RECORDS, DEFAULT_RECORDS>,
) -> Result<Page<SyncSession>> {
    Ok(mail.all_sync_sessions(filter, paging).await?)
}

async fn uploads(
    _: MayRead,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<UploadFilter>,
    ListQuery(order, paging): ListQuery<UploadOrder>,
) -> Result<Page<UserUpload>> {
    Ok(mail.all_uploads(filter, order, paging).await?)
}

async fn summarize_uploads(
    _: MayRead,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<UploadFilter>,
) -> Result<Success<UploadSummary>> {
    Ok(Success(mail.summarize_uploads(filter).await?))
}

async fn remove_upload(_: MayDelete, State(mail): State<Mail>, Id(id): Id) -> Result<Success<DeletedId>> {
    mail.delete_upload_of_anyone(id).await?;
    Ok(Success(DeletedId { id }))
}
