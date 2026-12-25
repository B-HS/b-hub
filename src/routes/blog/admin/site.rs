use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    access::{action, resource},
    blog::{Blog, SiteLinkReplacement, SiteLinks, SiteProfileReplacement, SiteSettings},
    error::Result,
    extract::{Permitted, ValidJson, ValidParts},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/site-links", get(site_links).put(replace_site_links))
        .route("/site-settings", get(site_settings).put(replace_site_settings))
}

async fn site_links(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<SiteLinks>> {
    blog.site_links_for_admin().await.map(Success)
}

async fn replace_site_links(
    _: Permitted<resource::Site, action::Write>,
    State(blog): State<Blog>,
    ValidJson(replacement): ValidJson<SiteLinkReplacement>,
) -> Result<Success<SiteLinks>> {
    blog.replace_site_links(replacement).await.map(Success)
}

async fn site_settings(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<SiteSettings>> {
    blog.site_settings_for_admin().await.map(Success)
}

async fn replace_site_settings(
    _: Permitted<resource::Site, action::Write>,
    State(blog): State<Blog>,
    ValidParts(profile, links): ValidParts<SiteProfileReplacement, SiteLinkReplacement>,
) -> Result<Success<SiteSettings>> {
    blog.replace_site_settings(profile, links).await.map(Success)
}
