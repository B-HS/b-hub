use axum::{Router, extract::State, routing::get};

use crate::{
    AppState,
    access::{Action, Resource, action, resource},
    blog::{Blog, EditableSettings, SiteLinkReplacement, SiteProfileReplacement, SiteSettings},
    error::Result,
    extract::{Permitted, Requester, ValidParts},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/site-settings", get(site_settings).put(replace_site_settings))
}

async fn site_settings(_: Permitted<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Success<EditableSettings>> {
    blog.site_settings_for_admin().await.map(Success)
}

async fn replace_site_settings(
    _: Permitted<resource::Site, action::Write>,
    user: Requester,
    State(blog): State<Blog>,
    ValidParts(profile, links): ValidParts<SiteProfileReplacement, SiteLinkReplacement>,
) -> Result<Success<SiteSettings>> {
    let may_delete = user.can(Resource::Site, Action::Delete);
    blog.replace_site_settings(profile, links, may_delete).await.map(Success)
}
