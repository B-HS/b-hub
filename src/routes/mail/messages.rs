use axum::{
    extract::{Path, State},
    http::{
        HeaderValue,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::{IntoResponse, Response},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use super::{DELETED, Deleted, Reported, UPDATED, Updated};
use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    filename,
    mail::{
        FlagChange, Folder, Forwarding, Mail, Message, MessageFilter, MessageSelection, MessageSummary, Move, NewMail, ReadScope, Reply,
        Sender, Sent,
    },
    response::{Page, Success},
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct FolderQuery {
    #[garde(range(min = 1))]
    account_id: i32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ThreadQuery {
    #[garde(range(min = 1))]
    account_id: i32,
    #[garde(length(min = 1))]
    thread_id: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct SenderQuery {
    #[garde(inner(range(min = 1)))]
    account_id: Option<i32>,
    #[garde(inner(range(min = 1, max = 10_000)))]
    limit: Option<u32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct OpenQuery {
    #[garde(skip)]
    mark_read: Option<bool>,
}

#[derive(Serialize)]
pub struct Marked {
    updated: usize,
}

pub async fn folders(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<FolderQuery>,
) -> Result<Success<Vec<Folder>>> {
    mail.folders(query.account_id, &user.id).await.map(Success)
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<MessageFilter>,
) -> Result<Page<MessageSummary>> {
    find(&mail, &user.id, &filter.for_list()).await
}

pub async fn search(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(filter): ValidQuery<MessageFilter>,
) -> Result<Page<MessageSummary>> {
    find(&mail, &user.id, &filter.for_search()).await
}

async fn find(mail: &Mail, user_id: &str, filter: &MessageFilter) -> Result<Page<MessageSummary>> {
    let (items, total) = mail.messages(user_id, filter).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

pub async fn thread(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<ThreadQuery>,
) -> Result<Success<Vec<MessageSummary>>> {
    mail.thread(&user.id, query.account_id, &query.thread_id).await.map(Success)
}

pub async fn senders(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<SenderQuery>,
) -> Result<Success<Vec<Sender>>> {
    Ok(Success(mail.senders(&user.id, query.account_id, query.limit).await?))
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidQuery(query): ValidQuery<OpenQuery>,
) -> Result<Success<Message>> {
    mail.open_message(&user.id, id, query.mark_read.unwrap_or(true)).await.map(Success)
}

async fn flag(user_id: &str, mail: &Mail, selection: MessageSelection, change: FlagChange) -> Result<Success<Reported<Updated>>> {
    let outcome = mail.flag_messages(user_id, selection, change).await?;
    Ok(Success(Reported { answer: UPDATED, outcome }))
}

pub async fn mark_read(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::READ).await
}

pub async fn mark_unread(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::UNREAD).await
}

pub async fn star(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::STARRED).await
}

pub async fn unstar(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Updated>>> {
    flag(&user.id, &mail, selection, FlagChange::UNSTARRED).await
}

pub async fn mark_all_read(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(scope): ValidJson<ReadScope>,
) -> Result<Success<Marked>> {
    let updated = mail.mark_all_read(&user.id, &scope).await?;
    Ok(Success(Marked { updated }))
}

pub async fn move_to_folder(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(request): ValidJson<Move>,
) -> Result<Success<Reported<Updated>>> {
    let outcome = mail.move_messages(user.id, request).await?;
    Ok(Success(Reported { answer: UPDATED, outcome }))
}

pub async fn remove(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(selection): ValidJson<MessageSelection>,
) -> Result<Success<Reported<Deleted>>> {
    let outcome = mail.delete_messages(user.id, selection).await?;
    Ok(Success(Reported { answer: DELETED, outcome }))
}

pub async fn send(CurrentUser(user): CurrentUser, State(mail): State<Mail>, ValidJson(new): ValidJson<NewMail>) -> Result<Success<Sent>> {
    mail.send(&user.id, new).await.map(Success)
}

pub async fn reply(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(reply): ValidJson<Reply>,
) -> Result<Success<Sent>> {
    mail.reply(&user.id, id, reply).await.map(Success)
}

pub async fn forward(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(forwarding): ValidJson<Forwarding>,
) -> Result<Success<Sent>> {
    mail.forward(&user.id, id, forwarding).await.map(Success)
}

pub async fn download(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    path: Result<Path<(i32, i32)>, axum::extract::rejection::PathRejection>,
) -> Result<Response> {
    let Path((message_id, attachment_id)) = path.map_err(|rejection| AppError::invalid(rejection.body_text()))?;
    let file = mail.download(&user.id, message_id, attachment_id).await?;
    let content_type = HeaderValue::from_str(&file.mime_type).unwrap_or(HeaderValue::from_static("application/octet-stream"));
    let headers = [
        (CONTENT_TYPE, content_type),
        (CONTENT_DISPOSITION, filename::international_attachment(&file.filename)),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    Ok((headers, file.content).into_response())
}
