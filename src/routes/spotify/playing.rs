use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{
        HeaderValue,
        header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{
    error::Result,
    extract::{ForwardedFor, Id, ValidQuery},
    rate_limit::{RateLimits, client_key},
    response::Success,
    spotify::{Spotify, Theme, ThemeQuery},
};

const LIMITED_PATH: &str = "spotify:playing";
const NEVER_STORE: HeaderValue = HeaderValue::from_static("no-cache, max-age=0, no-store, must-revalidate");
const REVALIDATE: HeaderValue = HeaderValue::from_static("no-cache, max-age=0");
const ANYONE: HeaderValue = HeaderValue::from_static("*");

pub async fn limit(
    Id(token): Id<String>,
    client: ForwardedFor,
    State(limits): State<Arc<RateLimits>>,
    request: Request,
    next: Next,
) -> Response {
    let usage = limits
        .public
        .count(&format!("{token}:{}:{LIMITED_PATH}", client_key(client.address())));
    usage.enforce(request, next).await
}

pub async fn image(
    Id(token): Id<String>,
    State(spotify): State<Spotify>,
    ValidQuery(theme): ValidQuery<ThemeQuery>,
) -> Result<impl IntoResponse> {
    let access = spotify.access_with_widget_token(&token).await?;
    let image = spotify.draw_widget(access, &Theme::from(theme)).await?;
    let kind = HeaderValue::from_static("image/svg+xml");
    Ok(([(CONTENT_TYPE, kind), (CACHE_CONTROL, NEVER_STORE)], image))
}

pub async fn page(
    Id(token): Id<String>,
    State(spotify): State<Spotify>,
    ValidQuery(theme): ValidQuery<ThemeQuery>,
) -> Result<impl IntoResponse> {
    spotify.check_widget_token(&token).await?;
    let page = spotify.widget_page(&token, &Theme::from(theme));
    let kind = HeaderValue::from_static("text/html; charset=utf-8");
    Ok(([(CONTENT_TYPE, kind), (CACHE_CONTROL, REVALIDATE)], page))
}

/// Widgets are embedded in other sites, which is why any of them may read this.
pub async fn data(Id(token): Id<String>, State(spotify): State<Spotify>) -> Result<impl IntoResponse> {
    let access = spotify.access_with_widget_token(&token).await?;
    let now_playing = spotify.now_playing(access).await?;
    Ok((
        [(CACHE_CONTROL, REVALIDATE), (ACCESS_CONTROL_ALLOW_ORIGIN, ANYONE)],
        Success(now_playing),
    ))
}
