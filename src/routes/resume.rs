use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use serde::Serialize;

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{CurrentUser, Id, Permitted, ValidJson, ValidQuery},
    response::{Page, Success},
    resume::{NewResume, PublicWebResume, Resume, ResumeChanges, ResumeFilter, Resumes, WebResume},
};

const DONE: Done = Done { success: true };

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(show).patch(update).delete(remove))
        .route("/web", patch(update_web))
        .route("/public/web", get(show_public_web))
}

#[derive(Serialize)]
struct Created {
    id: u64,
}

#[derive(Serialize)]
struct Done {
    success: bool,
}

async fn list(
    CurrentUser(user): CurrentUser,
    State(resumes): State<Resumes>,
    ValidQuery(filter): ValidQuery<ResumeFilter>,
) -> Result<Page<Resume>> {
    let (items, total) = resumes.list(&user.id, &filter).await?;
    Ok(Page {
        items,
        page: filter.page,
        limit: filter.limit,
        total,
    })
}

async fn show(CurrentUser(user): CurrentUser, State(resumes): State<Resumes>, Id(id): Id) -> Result<Success<Resume>> {
    resumes.find(id, &user.id).await.map(Success)
}

async fn create(
    CurrentUser(user): CurrentUser,
    State(resumes): State<Resumes>,
    ValidJson(resume): ValidJson<NewResume>,
) -> Result<Success<Created>> {
    let id = resumes.create(&user.id, resume).await?;
    Ok(Success(Created { id }))
}

async fn update(
    CurrentUser(user): CurrentUser,
    State(resumes): State<Resumes>,
    Id(id): Id,
    ValidJson(changes): ValidJson<ResumeChanges>,
) -> Result<Success<Done>> {
    resumes.update(id, &user.id, changes).await?;
    Ok(Success(DONE))
}

async fn remove(CurrentUser(user): CurrentUser, State(resumes): State<Resumes>, Id(id): Id) -> Result<Success<Done>> {
    resumes.delete(id, &user.id).await?;
    Ok(Success(DONE))
}

async fn show_public_web(State(resumes): State<Resumes>) -> Result<Success<PublicWebResume>> {
    resumes.public_web().await.map(Success)
}

async fn update_web(
    _: Permitted<resource::Resume, action::Write>,
    State(resumes): State<Resumes>,
    ValidJson(resume): ValidJson<WebResume>,
) -> Result<Success<Done>> {
    resumes.update_web(resume).await?;
    Ok(Success(DONE))
}
