mod ai;
mod blog;
mod calendar;
mod dashboard;
mod drive;
mod identity;
mod mail;
mod messages;
mod observability;
mod resumes;
mod spotify;
mod tools;
mod weather;

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(dashboard::router())
        .merge(identity::router())
        .merge(blog::router())
        .merge(tools::router())
        .merge(messages::router())
        .merge(weather::router())
        .merge(mail::router())
        .merge(spotify::router())
        .merge(ai::router())
        .merge(resumes::router())
        .merge(calendar::router())
        .merge(drive::router())
        .merge(observability::router())
}
