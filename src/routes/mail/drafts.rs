use axum::extract::State;

use super::{DELETED, Deleted};
use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    mail::{Draft, DraftChanges, Mail, NewDraft},
    response::Success,
};

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    ValidJson(new): ValidJson<NewDraft>,
) -> Result<Success<Draft>> {
    mail.create_draft(&user.id, new).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(mail): State<Mail>,
    Id(id): Id,
    ValidJson(changes): ValidJson<DraftChanges>,
) -> Result<Success<Draft>> {
    mail.change_draft(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(mail): State<Mail>, Id(id): Id) -> Result<Success<Deleted>> {
    mail.delete_draft(&user.id, id).await?;
    Ok(Success(DELETED))
}
