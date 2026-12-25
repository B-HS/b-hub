use axum::{extract::State, response::Response};
use serde::Serialize;

use super::{DELETED, Deleted, UPDATED, Updated};
use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    mail::{AccountChanges, AccountDetail, AccountOrder, ConnectionChanges, Mail, MailAccount, NewAccount, ProviderOption, TestResult},
    response::Success,
    routes::connection::{CallbackQuery, ConnectQuery, redirect_to},
    signed_state::requested_redirect,
};

#[derive(Serialize)]
pub struct Created {
    id: i32,
}

pub async fn list(CurrentUser(user): CurrentUser, State(mail): State<Mail>) -> Result<Success<Vec<MailAccount>>> {
    Ok(Success(mail.accounts(&user.id).await?))
}

pub async fn show(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<AccountDetail>> {
    mail.account(id, &user.id).await.map(Success)
}

pub async fn providers(_: CurrentUser, State(mail): State<Mail>) -> Success<Vec<ProviderOption>> {
    Success(mail.providers())
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(new): ValidJson<NewAccount>,
) -> Result<Success<Created>> {
    let id = mail.create_account(&user.id, new).await?;
    Ok(Success(Created { id }))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(changes): ValidJson<AccountChanges>,
) -> Result<Success<Updated>> {
    mail.change_account(id, &user.id, changes).await?;
    Ok(Success(UPDATED))
}

pub async fn change_connection(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(changes): ValidJson<ConnectionChanges>,
) -> Result<Success<Updated>> {
    mail.change_connection(id, &user.id, changes).await?;
    Ok(Success(UPDATED))
}

pub async fn reorder(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(order): ValidJson<AccountOrder>,
) -> Result<Success<Updated>> {
    mail.reorder_accounts(&user.id, order).await?;
    Ok(Success(UPDATED))
}

pub async fn remove(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<Deleted>> {
    mail.delete_account(id, &user.id).await?;
    Ok(Success(DELETED))
}

pub async fn test(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<TestResult>> {
    mail.test_account(id, &user.id).await.map(Success)
}

/// Tries out an account that is about to be added.
pub async fn test_new(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(new): ValidJson<NewAccount>,
) -> Result<Success<TestResult>> {
    mail.test_new_account(&user.id, new).await.map(Success)
}

/// Browsers open this address themselves, so those who have to sign in first are sent somewhere where they can.
pub async fn connect(user: Option<CurrentUser>, State(mail): State<Mail>, ValidQuery(query): ValidQuery<ConnectQuery>) -> Result<Response> {
    let Some(CurrentUser(user)) = user else {
        let address = mail.sign_in_to_connect(query.redirect).ok_or(AppError::Unauthorized)?;
        return Ok(redirect_to(&address));
    };
    let url = mail.authorization_url(user.id, query.redirect)?;
    Ok(redirect_to(url.as_str()))
}

pub async fn finish_connecting(
    user: Option<CurrentUser>,
    State(mail): State<Mail>,
    ValidQuery(query): ValidQuery<CallbackQuery>,
) -> Result<Response> {
    let address = match user {
        Some(CurrentUser(user)) => mail.finish_connecting(&user.id, query.code(), query.state()).await,
        None => mail
            .sign_in_to_connect(requested_redirect(query.state()))
            .ok_or(AppError::Unauthorized)?,
    };
    Ok(redirect_to(&address))
}
