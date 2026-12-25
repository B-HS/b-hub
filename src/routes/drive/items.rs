use axum::{Router, extract::State, routing::post};

use crate::{
    AppState,
    drive::{Drive, Outcome, Selection, Target, VisibilityChange},
    error::Result,
    extract::{CurrentUser, ValidJson, ValidParts},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/delete", post(delete))
        .route("/move", post(relocate))
        .route("/visibility", post(change_visibility))
}

async fn delete(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidJson(selection): ValidJson<Selection>,
) -> Success<Outcome> {
    Success(drive.delete_items(user.id, selection).await)
}

async fn relocate(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidParts(selection, target): ValidParts<Selection, Target>,
) -> Result<Success<Outcome>> {
    drive.move_items(&user.id, selection, target).await.map(Success)
}

async fn change_visibility(
    CurrentUser(user): CurrentUser,
    State(drive): State<Drive>,
    ValidJson(change): ValidJson<VisibilityChange>,
) -> Success<Outcome> {
    Success(drive.change_visibility_of_items(user.id, change).await)
}
