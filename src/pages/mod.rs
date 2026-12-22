mod admin;
mod csrf;
mod files;
mod filters;
mod format;
mod home;
mod input;
mod listing;
mod login;
mod manage;
mod page;
mod policy;
mod widgets;

use axum::{Router, routing::get};

use crate::{AppState, routes::caldav_discovery};
use page::Site;

pub use csrf::Csrf;

/// Everything that people look at in a browser.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", caldav_discovery().get(home::show))
        .route("/policy", get(policy::show))
        .route("/favicon.ico", get(files::favicon))
        .route("/icon/{name}", get(files::icon))
        .route("/docs", get(files::api_description))
        .route("/admin/styles.css", get(files::stylesheet))
        .route("/manage/styles.css", get(files::stylesheet))
        .nest("/admin", admin::router().merge(login::router(Site::Admin)))
        .nest("/manage", manage::router().merge(login::router(Site::Manage)))
}
