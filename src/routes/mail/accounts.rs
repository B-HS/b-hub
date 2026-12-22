use axum::{
    extract::{Query, State},
    http::{StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{DELETED, Deleted, UPDATED, Updated};
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    mail::{AccountChanges, AccountOrder, Mail, MailAccount, NewAccount, TestResult},
    response::Success,
};

#[derive(Serialize)]
pub struct Created {
    id: i32,
}

#[derive(Deserialize)]
pub struct ConnectQuery {
    redirect: Option<String>,
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn redirect_to(address: &str) -> Response {
    (StatusCode::FOUND, [(LOCATION, address)]).into_response()
}

pub async fn list(CurrentUser(user): CurrentUser, State(mail): State<Mail>) -> Result<Success<Vec<MailAccount>>> {
    Ok(Success(mail.accounts(&user.id).await?))
}

pub async fn show(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<MailAccount>> {
    mail.account(id, &user.id).await.map(Success)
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

pub async fn connect(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Query(query): Query<ConnectQuery>) -> Result<Response> {
    let url = mail.authorization_url(user.id, query.redirect)?;
    Ok(redirect_to(url.as_str()))
}

pub async fn finish_connecting(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Query(query): Query<CallbackQuery>) -> Response {
    let code = query.code.as_deref().filter(|code| !code.is_empty() && query.error.is_none());
    let state = query.state.as_deref().filter(|state| !state.is_empty());
    redirect_to(&mail.finish_connecting(&user.id, code, state).await)
}
