use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    blog::{Blog, EditableSettings, SiteLinkReplacement, SiteLinks, SiteProfileReplacement, SiteSettings},
    error::Result,
    extract::{CurrentUser, Permitted, ValidJson, ValidParts},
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
    user: CurrentUser,
    State(blog): State<Blog>,
    ValidJson(replacement): ValidJson<SiteLinkReplacement>,
) -> Result<Success<SiteLinks>> {
    let may_delete = user.can(Resource::Site, Action::Delete);
    blog.replace_site_links(replacement, may_delete).await.map(Success)
}

async fn site_settings(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<EditableSettings>> {
    blog.site_settings_for_admin().await.map(Success)
}

async fn replace_site_settings(
    _: Permitted<resource::Site, action::Write>,
    user: CurrentUser,
    State(blog): State<Blog>,
    ValidParts(profile, links): ValidParts<SiteProfileReplacement, SiteLinkReplacement>,
) -> Result<Success<SiteSettings>> {
    let may_delete = user.can(Resource::Site, Action::Delete);
    blog.replace_site_settings(profile, links, may_delete).await.map(Success)
}
