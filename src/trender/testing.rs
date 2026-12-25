//! A server with a database of its own, for tests that send requests or look at what is stored.

use std::{
    env,
    net::{Ipv4Addr, SocketAddr},
};

use axum::http::{HeaderMap, Method, StatusCode, header::COOKIE};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Connection, MySqlConnection, MySqlPool, raw_sql};
use tokio::net::TcpListener;
use url::Url;

use crate::{AppState, Config, router};

const SCHEMA: &str = include_str!("../../database/schema.sql");
const SEED: &str = include_str!("../../database/seed.sql");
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
    pub body: Value,
}

pub struct TestServer {
    pub database: MySqlPool,
    pub address: SocketAddr,
    state: AppState,
    database_name: String,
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
        let mut url: Url = env::var("DATABASE_URL").unwrap().parse().unwrap();
        assert!(
            url.host_str().is_some_and(|host| LOCAL_HOSTS.contains(&host)),
            "tests need a local database"
        );
        let database_name = format!("trender_test_{name}");
        let mut connection = MySqlConnection::connect(url.as_str()).await.unwrap();
        let create = format!("DROP DATABASE IF EXISTS {database_name}; CREATE DATABASE {database_name}; USE {database_name};");
        raw_sql(AssertSqlSafe(create)).execute(&mut connection).await.unwrap();
        for script in ["SET FOREIGN_KEY_CHECKS = 0", SCHEMA, "SET FOREIGN_KEY_CHECKS = 1", SEED, STAFF] {
            raw_sql(script).execute(&mut connection).await.unwrap();
        }
        connection.close().await.unwrap();

        url.set_path(&database_name);
        let mut config = config(url.into());
        config.trender_webhook_secret = webhook_secret.map(str::to_owned);
        let state = AppState::new(config).await.unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, router(state.clone())).into_future());
        Self {
            database: state.database.clone(),
            address,
            state,
            database_name,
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
        let mut request = self.client.request(method, self.url(path));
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
        Self::send(self.client.post(self.url(path)).headers(headers).body(body)).await
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    async fn send(request: reqwest::RequestBuilder) -> Answer {
        let response = request.send().await.unwrap();
        Answer {
            status: response.status(),
            headers: response.headers().clone(),
            body: response.json().await.unwrap(),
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

    /// Waits for what the server still does after it has answered, such as writing to the log.
    pub async fn settle(&self) {
        self.state.background.finish().await;
    }

    /// Removes the database. A failed test leaves it behind to be looked at, until the test runs again.
    pub async fn stop(self) {
        self.settle().await;
        let drop = format!("DROP DATABASE {}", self.database_name);
        raw_sql(AssertSqlSafe(drop)).execute(&self.database).await.unwrap();
    }
}

fn config(database_url: String) -> Config {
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
    }
}
