use axum::{Router, extract::State, routing::get};
use serde::Serialize;

use crate::{
    AppState,
    blog::{Blog, SiteLinks, SiteSettings, SiteTool},
    error::Result,
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tools", get(tools))
        .route("/site-links", get(links))
        .route("/site-settings", get(settings))
}

#[derive(Serialize)]
pub struct Tools {
    tools: Vec<SiteTool>,
}

pub async fn tools(State(blog): State<Blog>) -> Result<Success<Tools>> {
    let tools = blog.site_tools().await?;
    Ok(Success(Tools { tools }))
}

pub async fn links(State(blog): State<Blog>) -> Result<Success<SiteLinks>> {
    blog.site_links().await.map(Success)
}

pub async fn settings(State(blog): State<Blog>) -> Result<Success<SiteSettings>> {
    blog.site_settings().await.map(Success)
}
