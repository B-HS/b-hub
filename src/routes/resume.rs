use axum::{
    Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::{CurrentUser, Id, ListQuery, Permitted, ValidJson, ValidParts, ValidQuery},
    response::{DeletedId, Page, Success},
    resume::{
        BasedOn, NewResume, PublicWebResume, Resume, ResumeChanges, ResumeFilter, Resumes, Revision, UserResume, UserResumeFilter,
        UserResumeWithContent, WebResume,
    },
    time::Timestamp,
};

const DONE: Done = Done { success: true };

/// How many resumes a page has at most, since each comes with its content.
const MAX_RESUMES: u32 = 50;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(show).patch(update).delete(remove))
        .route("/web", patch(update_web))
        .route("/public/web", get(show_public_web))
        .route("/admin", get(list_of_everyone))
        .route("/admin/{id}", get(show_of_anyone).patch(set_visibility).delete(remove_of_anyone))
}

#[derive(Serialize)]
struct Created {
    id: u64,
}

#[derive(Serialize)]
struct Done {
    success: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OwnResume {
    #[serde(flatten)]
    resume: Resume,
    revision: Revision,
    is_shown_on_site: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Updated {
    success: bool,
    updated_at: Timestamp,
    revision: Revision,
}

#[derive(Serialize)]
struct UpdatedWeb {
    success: bool,
    #[serde(flatten)]
    resume: PublicWebResume,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
#[serde(rename_all = "camelCase")]
struct Visibility {
    is_public: bool,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct Deletion {
    #[serde(default)]
    force: bool,
}

async fn list(
    CurrentUser(user): CurrentUser,
    State(resumes): State<Resumes>,
    ListQuery(filter, paging): ListQuery<ResumeFilter, MAX_RESUMES>,
) -> Result<Response> {
    if filter.wants_summaries() {
        return Ok(resumes.list_summaries(&user.id, &filter, paging).await?.into_response());
    }
    let (items, total) = resumes.list(&user.id, &filter, paging).await?;
    let page = paging.page_of(items, total);
    Ok(page.into_response())
}

async fn show(CurrentUser(user): CurrentUser, State(resumes): State<Resumes>, Id(id): Id) -> Result<Success<OwnResume>> {
    let resume = resumes.find(id, &user.id).await?;
    Ok(Success(OwnResume {
        revision: resume.revision(),
        is_shown_on_site: resumes.is_shown_on_site(id).await?,
        resume,
    }))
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
    ValidParts(changes, based_on): ValidParts<ResumeChanges, BasedOn>,
) -> Result<Success<Updated>> {
    let revision = resumes.update(id, &user.id, changes, &based_on).await?;
    Ok(Success(Updated {
        success: true,
        updated_at: revision.updated_at,
        revision,
    }))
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
    ValidParts(resume, based_on): ValidParts<WebResume, BasedOn>,
) -> Result<Success<UpdatedWeb>> {
    let resume = resumes.update_web(resume, &based_on).await?;
    Ok(Success(UpdatedWeb { success: true, resume }))
}

async fn list_of_everyone(
    _: Permitted<resource::Resume, action::Read>,
    State(resumes): State<Resumes>,
    ListQuery(filter, paging): ListQuery<UserResumeFilter>,
) -> Result<Page<UserResume>> {
    Ok(resumes.list_of_everyone(&filter, paging).await?)
}

async fn show_of_anyone(
    _: Permitted<resource::Resume, action::Read>,
    State(resumes): State<Resumes>,
    Id(id): Id,
) -> Result<Success<UserResumeWithContent>> {
    resumes.find_of_anyone(id).await.map(Success)
}

async fn set_visibility(
    _: Permitted<resource::Resume, action::Write>,
    State(resumes): State<Resumes>,
    Id(id): Id,
    ValidJson(Visibility { is_public }): ValidJson<Visibility>,
) -> Result<Success<UserResume>> {
    resumes.set_visibility(id, is_public).await.map(Success)
}

async fn remove_of_anyone(
    _: Permitted<resource::Resume, action::Delete>,
    State(resumes): State<Resumes>,
    Id(id): Id,
    ValidQuery(Deletion { force }): ValidQuery<Deletion>,
) -> Result<Success<DeletedId>> {
    resumes.delete_of_anyone(id, force).await?;
    Ok(Success(DeletedId { id }))
}
