//! What people get from this server in a browser: icons, and the way to the pages that another application draws.

use axum::{
    Router,
    extract::{OriginalUri, Path, State},
    http::{
        HeaderValue, StatusCode,
        header::{ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_TYPE, LOCATION},
    },
    response::{IntoResponse, Redirect, Response},
    routing::get,
};

use super::caldav_discovery;
use crate::{
    AppState, assets,
    console::Console,
    error::{AppError, Result},
};

const POLICY: &str = "/policy";
const FOR_A_DAY: HeaderValue = HeaderValue::from_static("public, max-age=86400");
/// Pages that have another address in the console. All others have kept theirs.
const MOVED: [(&str, &str); 13] = [
    ("/admin/api/tokens", "/admin/api-tokens"),
    ("/admin/api/logs", "/admin/logs/requests"),
    ("/admin/blog/categories", "/admin/blog/taxonomy"),
    ("/admin/blog/tags", "/admin/blog/taxonomy"),
    ("/admin/blog/tools", "/admin/blog/links"),
    ("/admin/mail/sync-logs", "/admin/mail/sync"),
    ("/admin/mail/sync-sessions", "/admin/mail/sync"),
    ("/manage/spotify/accounts", "/manage/connections/spotify"),
    ("/manage/ai/providers", "/manage/connections/ai"),
    ("/manage/tokens", "/manage/keys?kind=api-token"),
    ("/manage/weather/keys", "/manage/keys?kind=weather"),
    ("/manage/spotify/keys", "/manage/keys?kind=spotify"),
    ("/manage/spotify/widget-tokens", "/manage/keys?kind=widget"),
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", caldav_discovery().get(show_policy))
        .route("/policy", get(show_policy))
        .route("/admin", get(show_page))
        .route("/admin/{*page}", get(show_page))
        .route("/manage", get(show_page))
        .route("/manage/{*page}", get(show_page))
        .route("/favicon.ico", get(async || file("favicon.ico")))
        .route("/icon/{name}", get(async |Path(name): Path<String>| file(&format!("icon/{name}"))))
}

/// The policy is what Google and other providers link to, and its address stays the same from now on.
async fn show_policy(State(console): State<Console>) -> Result<Redirect> {
    let address = console.page(POLICY).ok_or(AppError::NotFound)?;
    Ok(Redirect::permanent(&address))
}

/// Sends whoever still has the address of a page to where the console has it. What the lists were filtered by has other names there.
async fn show_page(State(console): State<Console>, OriginalUri(uri): OriginalUri) -> Result<Response> {
    let address = console.page(&current_path(uri.path())).ok_or(AppError::NotFound)?;
    Ok((StatusCode::FOUND, [(LOCATION, address)]).into_response())
}

fn current_path(path: &str) -> String {
    if let Some((_, current)) = MOVED.iter().find(|(previous, _)| *previous == path) {
        return (*current).to_owned();
    }
    match path.strip_prefix("/admin/blog/tools/").and_then(|rest| rest.strip_suffix("/edit")) {
        Some(id) => format!("/admin/blog/links/{id}"),
        None => path.to_owned(),
    }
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

    use axum::http::Method;
    use reqwest::{Client, Response, redirect::Policy};
    use tokio::net::TcpListener;

    use super::*;
    use crate::testing::config;

    /// Asks a server that has no database, since nothing here needs one.
    async fn ask(console: Option<&str>, path: &str) -> Response {
        send(Method::GET, console, path).await
    }

    async fn send(method: Method, console: Option<&str>, path: &str) -> Response {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://{}{path}", listener.local_addr().unwrap());
        let mut config = config("mysql://root@127.0.0.1:1/none".to_owned());
        config.console_url = console.map(|url| url.parse().unwrap());
        let router = crate::router(AppState::new(config).unwrap());
        tokio::spawn(axum::serve(listener, router).into_future());
        let client = Client::builder().redirect(Policy::none()).build().unwrap();
        client.request(method, address).send().await.unwrap()
    }

    #[tokio::test]
    async fn leads_to_the_pages_of_the_console() {
        let console = Some("https://gumyo.net");
        for (path, status, page) in [
            ("/", 308, "/policy"),
            ("/policy", 308, "/policy"),
            ("/admin", 302, "/admin"),
            ("/admin/users?q=1", 302, "/admin/users"),
            ("/admin/blog/tools", 302, "/admin/blog/links"),
            ("/admin/blog/tools/7/edit", 302, "/admin/blog/links/7"),
            ("/manage/login?next=/manage/tokens", 302, "/manage/login"),
            ("/manage/tokens", 302, "/manage/keys?kind=api-token"),
            ("/manage//evil.test", 302, "/manage//evil.test"),
        ] {
            let answer = ask(console, path).await;
            assert_eq!(answer.status(), status, "{path}");
            assert_eq!(answer.headers()[LOCATION], format!("https://gumyo.net{page}"), "{path}");
            assert_eq!(ask(None, path).await.status(), 404, "{path}");
        }
        assert_eq!(ask(console, "/administration").await.status(), 404);
    }

    #[tokio::test]
    async fn calendars_are_still_found_at_the_root() {
        let method = Method::from_bytes(b"PROPFIND").unwrap();
        for console in [None, Some("https://gumyo.net")] {
            assert_eq!(send(method.clone(), console, "/").await.status(), 401, "{console:?}");
        }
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
