//! Where devices get the app of the memos.

use axum::{
    Router,
    extract::{Path, State},
    http::{
        HeaderValue, StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    middleware::from_fn_with_state,
    response::IntoResponse,
    routing::{get, post},
};

use super::limit_visitors;
use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::{Permitted, ValidJson},
    memo::{AppBuild, AppBuilds, AppLink, AppUpload, NewAppBuild, Platform},
    response::{PRIVATE, Success},
};

/// What an iPhone asks for while it installs something. It does not sign in.
pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/app/manifest/{name}", get(manifest))
        .route_layer(from_fn_with_state(state.clone(), limit_visitors))
        .route("/app/builds", get(list).post(prepare))
        .route("/app/builds/{platform}/{build}/done", post(finish))
        .route("/app/builds/{platform}/link", post(link))
}

fn named(platform: &str) -> Result<Platform> {
    platform.parse().map_err(|_| AppError::MemoAppBuildNotFound)
}

async fn prepare(
    _: Permitted<resource::Memo, action::Release>,
    State(builds): State<AppBuilds>,
    ValidJson(new): ValidJson<NewAppBuild>,
) -> Result<impl IntoResponse> {
    let upload: AppUpload = builds.prepare(new).await?;
    Ok((StatusCode::CREATED, [(CACHE_CONTROL, PRIVATE)], Success(upload)))
}

async fn finish(
    _: Permitted<resource::Memo, action::Release>,
    State(builds): State<AppBuilds>,
    Path((platform, build)): Path<(String, String)>,
) -> Result<Success<AppBuild>> {
    let build = build.parse().map_err(|_| AppError::MemoAppBuildNotFound)?;
    builds.finish(named(&platform)?, build).await.map(Success)
}

async fn list(_: Permitted<resource::Memo, action::Write>, State(builds): State<AppBuilds>) -> Result<Success<Vec<AppBuild>>> {
    builds.newest().await.map(Success)
}

async fn link(
    _: Permitted<resource::Memo, action::Write>,
    State(builds): State<AppBuilds>,
    Path(platform): Path<String>,
) -> Result<impl IntoResponse> {
    let link: AppLink = builds.link(named(&platform)?).await?;
    Ok(([(CACHE_CONTROL, PRIVATE)], Success(link)))
}

async fn manifest(State(builds): State<AppBuilds>, Path(name): Path<String>) -> Result<impl IntoResponse> {
    let manifest = builds.manifest(&name)?;
    Ok((
        [
            (CONTENT_TYPE, HeaderValue::from_static("application/xml")),
            (CACHE_CONTROL, PRIVATE),
        ],
        manifest,
    ))
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        sync::{Arc, Mutex},
    };

    use axum::{
        Router,
        body::Bytes,
        http::{Method, StatusCode, Uri},
        response::{IntoResponse, Response},
    };
    use reqwest::{Client, Url};
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use crate::{
        routes::memo::tests::{send, start_with},
        storage::StorageConfig,
        testing::{Actor, TestServer},
    };

    type Objects = Arc<Mutex<BTreeMap<String, Bytes>>>;

    fn answer(objects: &Objects, method: &Method, uri: &Uri, body: Bytes) -> Response {
        let mut objects = objects.lock().unwrap();
        let key = uri.path().strip_prefix("/files/").unwrap().to_owned();
        match *method {
            Method::PUT => drop(objects.insert(key, body)),
            Method::DELETE => drop(objects.remove(&key)),
            _ => {
                return objects
                    .get(&key)
                    .map_or_else(|| StatusCode::NOT_FOUND.into_response(), |body| body.clone().into_response());
            }
        }
        ().into_response()
    }

    async fn start(name: &str) -> (TestServer, Objects) {
        let objects = Objects::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let kept = objects.clone();
        let storage = Router::<()>::new().fallback(async move |method: Method, uri: Uri, body: Bytes| answer(&kept, &method, &uri, body));
        tokio::spawn(axum::serve(listener, storage).into_future());
        let server = start_with(name, |config| {
            config.stand_in = None;
            config.storage = Some(StorageConfig {
                endpoint,
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
        })
        .await;
        (server, objects)
    }

    async fn ask(server: &TestServer, method: Method, actor: Actor, path: &str, body: Value) -> (u16, Value) {
        let answer = send(server, method, actor, path, &body).await;
        let content = if answer.status.is_success() {
            answer.body["data"].clone()
        } else {
            answer.body["error"]["code"].clone()
        };
        (answer.status.as_u16(), content)
    }

    /// Does what the program that builds the app does.
    async fn release(server: &TestServer, platform: &str, build: u32, content: &'static str) {
        let new = json!({ "platform": platform, "version": format!("1.0.{build}"), "build": build, "size": content.len() });
        let (status, upload) = ask(server, Method::POST, Actor::Admin, "/app/builds", new).await;
        assert_eq!(status, 201, "{upload}");
        let done = format!("/app/builds/{platform}/{build}/done");
        let early = ask(server, Method::POST, Actor::Admin, &done, json!({})).await;
        assert_eq!(early, (409, json!("MEMO_APP_BUILD_INCOMPLETE")));
        let sent = Client::new()
            .put(upload["uploadUrl"].as_str().unwrap())
            .body(content)
            .send()
            .await
            .unwrap();
        assert_eq!(sent.status().as_u16(), 200);
        for _ in 0..2 {
            let (status, app) = ask(server, Method::POST, Actor::Admin, &done, json!({})).await;
            assert_eq!((status, &app["build"]), (200, &json!(build)));
        }
    }

    #[tokio::test]
    async fn hands_out_the_app() {
        let (server, objects) = start("memo_app_builds").await;
        let list = async || ask(&server, Method::GET, Actor::Admin, "/app/builds", Value::Null).await.1;
        assert_eq!(list().await, json!([]));
        let mac = "/app/builds/macos/link";
        let missing = (404, json!("MEMO_APP_BUILD_NOT_FOUND"));
        assert_eq!(ask(&server, Method::POST, Actor::Admin, mac, json!({})).await, missing);

        release(&server, "macos", 3, "a mac").await;
        release(&server, "ios", 3, "an iphone").await;
        let builds = list().await;
        assert_eq!(builds.as_array().unwrap().len(), 2);
        assert_eq!(
            (&builds[0]["platform"], &builds[0]["version"], &builds[0]["size"]),
            (&json!("ios"), &json!("1.0.3"), &json!(9))
        );

        let (status, link) = ask(&server, Method::POST, Actor::Admin, mac, json!({})).await;
        assert_eq!(status, 200);
        let url: Url = link["url"].as_str().unwrap().parse().unwrap();
        assert!(url.query().unwrap().contains("Memo-1.0.3.zip"), "{url}");
        assert_eq!(Client::new().get(url).send().await.unwrap().text().await.unwrap(), "a mac");

        // An iPhone does not sign in.
        let (_, link) = ask(&server, Method::POST, Actor::Admin, "/app/builds/ios/link", json!({})).await;
        let link: Url = link["url"].as_str().unwrap().parse().unwrap();
        assert_eq!(link.scheme(), "itms-services");
        let manifest = link.query_pairs().find(|(name, _)| name == "url").unwrap().1.into_owned();
        let manifest: Url = manifest.parse().unwrap();
        assert!(manifest.path().starts_with("/api/memo/app/manifest/"), "{manifest}");
        let answer = server.get(Actor::Nobody, manifest.path()).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.headers["content-type"]),
            (200, &"application/xml".parse().unwrap())
        );
        let text = String::from_utf8(answer.bytes).unwrap();
        assert!(
            text.contains("<string>net.gumyo.memo</string>") && text.contains("<string>1.0.3</string>"),
            "{text}"
        );
        let address = text.split("<key>url</key><string>").nth(1).unwrap().split('<').next().unwrap();
        let address = address.replace("&amp;", "&");
        assert_eq!(Client::new().get(address).send().await.unwrap().text().await.unwrap(), "an iphone");
        assert_eq!(server.get(Actor::Nobody, "/api/memo/app/manifest/guess").await.status.as_u16(), 404);

        // Only the version before stays.
        for (build, content) in [(4, "four"), (6, "six")] {
            release(&server, "macos", build, content).await;
        }
        let contents: Vec<_> = objects.lock().unwrap().values().cloned().collect();
        assert_eq!(contents.len(), 3);
        assert!(!contents.contains(&Bytes::from_static(b"a mac")));
        assert_eq!(list().await[1]["build"], 6);
        let old = json!({ "platform": "macos", "version": "1.0.6", "build": 6, "size": 1 });
        let refused = ask(&server, Method::POST, Actor::Admin, "/app/builds", old).await;
        assert_eq!(refused, (409, json!("MEMO_APP_BUILD_EXISTS")));
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_everybody_else() {
        let (server, _) = start("memo_app_refusals").await;
        let new = json!({ "platform": "ios", "version": "1.0", "build": 1, "size": 1 });
        for (method, path) in [
            (Method::POST, "/app/builds"),
            (Method::GET, "/app/builds"),
            (Method::POST, "/app/builds/ios/1/done"),
            (Method::POST, "/app/builds/ios/link"),
        ] {
            for (actor, status) in [(Actor::Nobody, 401), (Actor::User, 403), (Actor::Editor, 403)] {
                assert_eq!(
                    ask(&server, method.clone(), actor, path, new.clone()).await.0,
                    status,
                    "{method} {path}"
                );
            }
        }
        for (name, wrong) in [
            ("platform", json!("android")),
            ("version", json!("1.0<")),
            ("version", json!("")),
            ("build", json!(0)),
            ("size", json!(200 * 1024 * 1024 + 1)),
        ] {
            let mut body = new.clone();
            body[name] = wrong;
            assert_eq!(ask(&server, Method::POST, Actor::Admin, "/app/builds", body).await.0, 400, "{name}");
        }
        for path in ["/app/builds/ios/1/done", "/app/builds/android/1/done", "/app/builds/ios/x/done"] {
            let answer = ask(&server, Method::POST, Actor::Admin, path, json!({})).await;
            assert_eq!(answer, (404, json!("MEMO_APP_BUILD_NOT_FOUND")), "{path}");
        }
        server.stop().await;
    }
}
