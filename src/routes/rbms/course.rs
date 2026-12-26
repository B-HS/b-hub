//! Courses and dans.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::StatusCode,
    routing::{get, post, put},
};
use garde::Validate;
use serde::Deserialize;
use serde_json::Value;

use crate::{
    AppState,
    extract::ForwardedFor,
    rbms::{
        Code, Rbms, RbmsError, Result,
        course::{
            CourseMeta, RankedRun, RankingQuery, Sender, Submitted,
            catalog::{Catalog, CatalogEntry},
            input::CourseSubmission,
            play::by_name,
        },
        dan::{DanChoice, DanSystem, OwnDans},
        extract::{GameToken, RbmsPath, RbmsQuery, SiteAccount, read_json},
        limits::{Limit, body},
    },
    response::Success,
    time::Timestamp,
};

const MAX_LABEL_LENGTH: usize = 64;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/courses", post(submit).layer(DefaultBodyLimit::max(body::COURSE)))
        .route("/courses/{courseHash}", get(show))
        .route("/courses/{courseHash}/ranking", get(ranking))
        .route("/fe/courses", get(catalog))
        .route("/fe/courses/{courseHash}/catalog", get(catalog_entry))
        .route("/fe/me/dans", get(own_dans))
        .route(
            "/fe/me/dans/display",
            put(choose_dan).layer(DefaultBodyLimit::max(body::DAN_DISPLAY)),
        )
}

#[derive(Clone, Copy, Debug, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum ChoiceMode {
    Auto,
    Hidden,
    Label,
}

/// Which dan of a system others see. The label only counts if one is chosen, so the other modes do not even look at it.
#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
struct DisplayInput {
    #[serde(deserialize_with = "by_name")]
    system: DanSystem,
    #[serde(deserialize_with = "by_name")]
    mode: ChoiceMode,
    #[serde(default)]
    label: Value,
    #[serde(default = "no")]
    assisted: Value,
}

const fn no() -> Value {
    Value::Bool(false)
}

impl DisplayInput {
    fn choice(self) -> Result<DanChoice> {
        match self.mode {
            ChoiceMode::Auto => Ok(DanChoice::Auto),
            ChoiceMode::Hidden => Ok(DanChoice::Hidden),
            ChoiceMode::Label => {
                let Value::String(label) = self.label else {
                    return Err(RbmsError::invalid("label", "required"));
                };
                if !(1..=MAX_LABEL_LENGTH).contains(&label.chars().count()) {
                    return Err(RbmsError::invalid("label", if label.is_empty() { "too_short" } else { "too_long" }));
                }
                let Value::Bool(is_assisted) = self.assisted else {
                    return Err(RbmsError::invalid("assisted", "invalid_type"));
                };
                Ok(DanChoice::Label { label, is_assisted })
            }
        }
    }
}

/// What was refused is written down as well, so the body is read in here.
async fn submit(
    State(rbms): State<Rbms>,
    GameToken(account): GameToken,
    client: ForwardedFor,
    request: Request,
) -> Result<(StatusCode, Json<Submitted>)> {
    rbms.limits.count(Limit::CourseSubmit, &account.id)?;
    let sender = Sender::new(&account, &client, request.headers());
    let read = read_json(request).await.and_then(|submission: CourseSubmission| {
        submission.check(&account, Timestamp::now().millis(), rbms.config.is_build_hash_required)?;
        Ok(submission)
    });
    let submission = match read {
        Ok(submission) => submission,
        Err(error) => {
            rbms.audit_refused_course(&sender).await;
            return Err(error);
        }
    };
    let (is_new, answer) = rbms.submit_course(&account, &submission, &sender).await?;
    Ok((if is_new { StatusCode::CREATED } else { StatusCode::OK }, Json(answer)))
}

async fn show(State(rbms): State<Rbms>, RbmsPath(course_hash): RbmsPath<String>) -> Result<Json<CourseMeta>> {
    let course = rbms.course(&course_hash).await?;
    course.map(Json).ok_or_else(|| Code::IrCourseNotFound.into())
}

async fn ranking(
    State(rbms): State<Rbms>,
    RbmsPath(course_hash): RbmsPath<String>,
    RbmsQuery(query): RbmsQuery<RankingQuery>,
) -> Result<Json<Vec<RankedRun>>> {
    Ok(Json(rbms.course_ranking(&course_hash, &query).await?))
}

async fn catalog(State(rbms): State<Rbms>, client: ForwardedFor) -> Result<Success<Catalog>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    Ok(Success(rbms.course_catalog().await?))
}

async fn catalog_entry(
    State(rbms): State<Rbms>,
    client: ForwardedFor,
    RbmsPath(course_hash): RbmsPath<String>,
) -> Result<Success<CatalogEntry>> {
    rbms.limits.count_visitor(Limit::PublicRead, &client)?;
    let entry = rbms.catalog_entry(&course_hash).await?;
    entry.map(Success).ok_or_else(|| Code::IrCourseNotFound.into())
}

async fn own_dans(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount) -> Result<Success<OwnDans>> {
    rbms.limits.count(Limit::DanRead, &account.id)?;
    Ok(Success(rbms.own_dans(&account.id).await?))
}

async fn choose_dan(State(rbms): State<Rbms>, SiteAccount(account): SiteAccount, request: Request) -> Result<Success<OwnDans>> {
    rbms.limits.count(Limit::DanWrite, &account.id)?;
    let input: DisplayInput = read_json(request).await?;
    let system = input.system;
    rbms.choose_dan(&account.id, system, &input.choice()?).await?;
    Ok(Success(rbms.own_dans(&account.id).await?))
}

#[cfg(test)]
mod tests;
