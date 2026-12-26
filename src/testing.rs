//! A server with a database of its own, for tests that send requests or look at what is stored.

use std::{
    env, io,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use axum::{
    body::to_bytes,
    http::{HeaderMap, Method, StatusCode, header::COOKIE},
    response::Response,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Connection, MySqlConnection, MySqlPool, raw_sql};
use tokio::net::TcpListener;
use url::Url;

use crate::{AppState, Config, MigrationCommand, config::AppConfigs, migrate, router, switch_app};

const SEED: &str = include_str!("../database/seed.sql");
/// The seed has nobody with these roles.
const STAFF: &str = "
    INSERT INTO user (id, name, email, email_verified, role, banned) VALUES
        ('test-user-editor', 'Editor', 'editor@example.test', 1, 'editor', 0),
        ('test-user-operator', 'Operator', 'operator@example.test', 1, 'operator', 0);
    INSERT INTO session (id, token, user_id, expires_at, created_at, updated_at) VALUES
        ('test-session-editor', 'test-session-token-editor', 'test-user-editor', '2036-01-01', NOW(), NOW()),
        ('test-session-operator', 'test-session-token-operator', 'test-user-operator', '2036-01-01', NOW(), NOW());
";

/// Databases are dropped and created here, which must never happen on a real server.
const LOCAL_HOSTS: [&str; 2] = ["127.0.0.1", "localhost"];
/// Nothing listens here, so requests to other services fail right away.
const UNREACHABLE: &str = "http://127.0.0.1:1";
/// What the collector signs its requests with.
pub const WEBHOOK_SECRET: &str = "test-secret";
/// What scheduled jobs are started with.
pub const CRON_SECRET: &str = "test-cron-secret";

/// Who sends a request.
#[derive(Clone, Copy, Debug)]
pub enum Actor {
    Nobody,
    User,
    Editor,
    Operator,
    Admin,
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// What was sent, whatever it is.
    pub bytes: Vec<u8>,
    /// The same as JSON, or null when it is something else or nothing at all.
    pub body: Value,
}

pub struct TestServer {
    pub database: MySqlPool,
    pub address: SocketAddr,
    pub state: AppState,
    pub database_url: Url,
    client: reqwest::Client,
}

impl Actor {
    fn session_token(self) -> Option<&'static str> {
        match self {
            Self::Nobody => None,
            Self::User => Some("compare-session-token-user-00001"),
            Self::Editor => Some("test-session-token-editor"),
            Self::Operator => Some("test-session-token-operator"),
            Self::Admin => Some("compare-session-token-admin-0001"),
        }
    }
}

impl TestServer {
    /// Starts a server on the seed. Tests run at the same time, so each of them needs another name.
    pub async fn start(name: &str) -> Self {
        Self::start_with(name, Some(WEBHOOK_SECRET)).await
    }

    pub async fn start_with(name: &str, webhook_secret: Option<&str>) -> Self {
        Self::start_configured(name, |config| config.trender_webhook_secret = webhook_secret.map(str::to_owned)).await
    }

    /// Starts a server whose settings differ from the usual ones.
    pub async fn start_configured(name: &str, change: impl FnOnce(&mut Config)) -> Self {
        let database_url = create_empty_database(name).await;
        migrate(database_url.as_str(), MigrationCommand::Apply, io::sink()).await.unwrap();
        let mut connection = MySqlConnection::connect(database_url.as_str()).await.unwrap();
        for script in [SEED, STAFF] {
            raw_sql(script).execute(&mut connection).await.unwrap();
        }
        connection.close().await.unwrap();

        let mut config = config(database_url.to_string());
        change(&mut config);
        let state = Box::pin(AppState::new(config)).await.unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, router(state.clone())).into_future());
        Self {
            database: state.database.clone(),
            address,
            state,
            database_url,
            client: reqwest::Client::new(),
        }
    }

    pub async fn get(&self, actor: Actor, path: &str) -> Answer {
        self.request(Method::GET, actor, path).await
    }

    pub async fn put(&self, actor: Actor, path: &str) -> Answer {
        self.request(Method::PUT, actor, path).await
    }

    pub async fn delete(&self, actor: Actor, path: &str) -> Answer {
        self.request(Method::DELETE, actor, path).await
    }

    pub async fn request(&self, method: Method, actor: Actor, path: &str) -> Answer {
        self.request_with(method, actor, path, HeaderMap::new(), Vec::new()).await
    }

    /// Sends a request with everything that it can have. Those of an application bring its own way to sign in among the headers.
    pub async fn request_with(&self, method: Method, actor: Actor, path: &str, headers: HeaderMap, body: Vec<u8>) -> Answer {
        let mut request = self.client.request(method, self.url(path)).headers(headers).body(body);
        if let Some(token) = actor.session_token() {
            let cookie = self.state.auth.session_cookie(token);
            request = request.header(COOKIE, cookie.to_str().unwrap().split(';').next().unwrap());
        }
        Self::send(request).await
    }

    /// Sends a request on behalf of a visitor, as the proxy and the servers of the sites do.
    pub async fn get_from(&self, client_address: &str, path: &str) -> Answer {
        let request = self.client.get(self.url(path));
        Self::send(request.header("x-forwarded-for", client_address)).await
    }

    pub async fn post(&self, path: &str, headers: HeaderMap, body: Vec<u8>) -> Answer {
        self.request_with(Method::POST, Actor::Nobody, path, headers, body).await
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    async fn send(request: reqwest::RequestBuilder) -> Answer {
        let response = request.send().await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.bytes().await.unwrap().to_vec();
        Answer {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or_default(),
            bytes,
        }
    }

    /// Every mark that is stored, whoever it belongs to.
    pub async fn stored_marks(&self) -> Vec<(String, String, i64)> {
        let marks = sqlx::query!(
            r#"SELECT 'view' AS "kind!", user_id AS "user_id!", article_id AS "target_id!" FROM trender_article_views
               UNION ALL SELECT 'article', user_id, article_id FROM trender_article_bookmarks
               UNION ALL SELECT 'report', user_id, report_id FROM trender_report_bookmarks
               ORDER BY 1, 2, 3"#
        );
        let marks = marks.fetch_all(&self.database).await.unwrap();
        marks.into_iter().map(|mark| (mark.kind, mark.user_id, mark.target_id)).collect()
    }

    /// Switches an application, which are all off in the beginning.
    pub async fn switch(&self, app: &str, mode: &str) {
        switch_app(self.database_url.as_str(), Some((app, mode)), io::sink()).await.unwrap();
    }

    /// Waits for what the server still does after it has answered, such as writing to the log.
    pub async fn settle(&self) {
        self.state.background.finish(Duration::from_secs(60)).await;
    }

    /// Removes the database. A failed test leaves it behind to be looked at, until the test runs again.
    pub async fn stop(self) {
        self.settle().await;
        drop_database(&self.database_url).await;
    }
}

/// The status, the code and the sentence of a failure.
pub async fn read_failure(response: Response) -> (u16, String, String) {
    let status = response.status().as_u16();
    let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(body["success"], false);
    let text = |name: &str| body["error"][name].as_str().unwrap().to_owned();
    (status, text("code"), text("message"))
}

/// The database that queries are checked against, on a server where tests may create others.
pub fn local_database_url() -> Url {
    let url: Url = env::var("DATABASE_URL").unwrap().parse().unwrap();
    assert!(
        url.host_str().is_some_and(|host| LOCAL_HOSTS.contains(&host)),
        "tests need a local database"
    );
    url
}

/// Creates a database without tables. An older one of that name is lost.
pub async fn create_empty_database(name: &str) -> Url {
    let mut url = local_database_url();
    let mut connection = MySqlConnection::connect(url.as_str()).await.unwrap();
    let name = format!("cargo_test_{name}");
    let create = format!("DROP DATABASE IF EXISTS {name}; CREATE DATABASE {name};");
    raw_sql(AssertSqlSafe(create)).execute(&mut connection).await.unwrap();
    connection.close().await.unwrap();
    url.set_path(&name);
    url
}

pub async fn drop_database(url: &Url) {
    let mut connection = MySqlConnection::connect(url.as_str()).await.unwrap();
    let drop = format!("DROP DATABASE {}", url.path().trim_start_matches('/'));
    raw_sql(AssertSqlSafe(drop)).execute(&mut connection).await.unwrap();
}

pub fn config(database_url: String) -> Config {
    Config {
        port: 0,
        base_url: "https://hub.example.test".parse().unwrap(),
        database_url,
        auth_secret: "test-secret".to_owned(),
        cookie_domain: None,
        console_url: None,
        caldav_public_url: None,
        trusted_origins: Vec::new(),
        github: None,
        google: None,
        spotify: None,
        ai_encryption_key: None,
        mail_encryption_key: None,
        cron_secret: Some(CRON_SECRET.to_owned()),
        upload_server_secret: None,
        upload_server_url: UNREACHABLE.to_owned(),
        max_upload_bytes: 0,
        trender_webhook_secret: None,
        google_drive_root_folder_id: String::new(),
        discord_webhook_url: None,
        kma_api_key: None,
        sentry_dsn: None,
        mongodb_uri: None,
        storage: None,
        storage_public_url: UNREACHABLE.to_owned(),
        font_directory: None,
        stand_in: Some(UNREACHABLE.parse().unwrap()),
        domains_off: Vec::new(),
        apps: AppConfigs::default(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{
        HeaderValue,
        header::{CONTENT_TYPE, ORIGIN},
    };
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn sends_and_reads_whatever_there_is() {
        let origin = "https://site.example.test";
        let server = TestServer::start_configured("testing", |config| config.trusted_origins = vec![origin.parse().unwrap()]).await;
        let headers = HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ORIGIN, HeaderValue::from_static(origin)),
        ]);
        let body = json!({ "name": "test", "color": "#123456" }).to_string().into_bytes();
        for (actor, status) in [(Actor::Nobody, 401), (Actor::User, 201)] {
            let answer = server
                .request_with(Method::POST, actor, "/api/calendar/groups", headers.clone(), body.clone())
                .await;
            assert_eq!(answer.status, status, "{actor:?}: {}", answer.body);
        }
        let page = server.get(Actor::Nobody, "/policy").await;
        assert_eq!(page.body, Value::Null);
        assert!(String::from_utf8(page.bytes).unwrap().starts_with("<!DOCTYPE html>"));
        server.stop().await;
    }
}
