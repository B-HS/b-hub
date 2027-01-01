use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    blog::{Blog, SiteSettings},
    error::Result,
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/site-settings", get(settings))
}

pub async fn settings(State(blog): State<Blog>) -> Result<Success<SiteSettings>> {
    blog.site_settings().await.map(Success)
}
