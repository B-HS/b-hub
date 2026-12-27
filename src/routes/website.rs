//! What people get from this server in a browser: icons, and the way to the pages that another application draws.

use axum::{
    Router,
    extract::{Path, State},
    http::{
        HeaderValue,
        header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE},
    },
    response::{IntoResponse, Redirect, Response},
    routing::{MethodRouter, get},
};

use super::caldav_discovery;
use crate::{
    AppState, assets,
    console::Console,
    error::{AppError, Result},
};

const POLICY: &str = "/policy";
const FOR_A_DAY: HeaderValue = HeaderValue::from_static("public, max-age=86400");

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", caldav_discovery().merge(way(POLICY)))
        .route("/policy", way(POLICY))
        .route("/admin", way("/admin"))
        .route("/admin/{*page}", way("/admin"))
        .route("/manage", way("/manage"))
        .route("/manage/{*page}", way("/manage"))
        .route("/favicon.ico", get(async || file("favicon.ico")))
        .route("/icon/{name}", get(async |Path(name): Path<String>| file(&format!("icon/{name}"))))
}

/// Sends whoever still has an address of this server to a page of the console.
fn way(page: &'static str) -> MethodRouter<AppState> {
    get(async move |State(console): State<Console>| lead(&console, page))
}

fn lead(console: &Console, page: &str) -> Result<Redirect> {
    let address = console.page(page).ok_or(AppError::NotFound)?;
    Ok(Redirect::permanent(&address))
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/vnd.microsoft.icon",
        _ => "application/octet-stream",
    }
}

fn file(path: &str) -> Response {
    let Some(file) = assets::find(path) else {
        return AppError::NotFound.into_response();
    };
    let headers = [
        (CONTENT_TYPE, HeaderValue::from_static(content_type(path))),
        (CACHE_CONTROL, FOR_A_DAY),
        (ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*")),
    ];
    (headers, file).into_response()
}

#[cfg(test)]
mod tests {
    use std::{future::IntoFuture, net::Ipv4Addr};

    use axum::http::header::LOCATION;
    use reqwest::{Client, Response, redirect::Policy};
    use tokio::net::TcpListener;

    use super::*;
    use crate::testing::config;

    /// Asks a server that has no database, since nothing here needs one.
    async fn ask(console: Option<&str>, path: &str) -> Response {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://{}{path}", listener.local_addr().unwrap());
        let mut config = config("mysql://root@127.0.0.1:1/none".to_owned());
        config.console_url = console.map(|url| url.parse().unwrap());
        let router = crate::router(AppState::new(config).unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        let client = Client::builder().redirect(Policy::none()).build().unwrap();
        client.get(address).send().await.unwrap()
    }

    #[tokio::test]
    async fn leads_to_the_pages_of_the_console() {
        let console = Some("https://gumyo.net");
        for (path, page) in [
            ("/", "https://gumyo.net/policy"),
            ("/policy", "https://gumyo.net/policy"),
            ("/admin", "https://gumyo.net/admin"),
            ("/admin/users?q=1", "https://gumyo.net/admin"),
            ("/manage/login", "https://gumyo.net/manage"),
        ] {
            let answer = ask(console, path).await;
            assert_eq!(answer.status(), 308, "{path}");
            assert_eq!(answer.headers()[LOCATION], page, "{path}");
            assert_eq!(ask(None, path).await.status(), 404, "{path}");
        }
        assert_eq!(ask(console, "/administration").await.status(), 404);
    }

    #[tokio::test]
    async fn serves_icons_to_every_site() {
        for (path, kind) in [("/favicon.ico", "image/vnd.microsoft.icon"), ("/icon/docker.svg", "image/svg+xml")] {
            let answer = ask(None, path).await;
            assert_eq!(answer.status(), 200, "{path}");
            assert_eq!(answer.headers()[CONTENT_TYPE], kind, "{path}");
            assert_eq!(answer.headers()[ACCESS_CONTROL_ALLOW_ORIGIN], "*", "{path}");
        }
        assert_eq!(ask(None, "/icon/nothing.svg").await.status(), 404);
    }
}
