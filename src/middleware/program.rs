use std::sync::Arc;

use axum::{
    extract::{MatchedPath, Request, State},
    middleware::Next,
    response::Response,
};

use crate::{
    api_grant::{self, Need},
    api_token::{ApiTokens, is_api_token},
    error::{AppError, Result},
    extract::{Actor, Requester, WithoutRole, bearer_token},
    rate_limit::{RateLimits, Usage},
    time::Timestamp,
};

/// Lets programs call the API with the token of a user, where [`api_grant`] says so.
///
/// Whatever comes without such a token goes on as it is. One that comes with it counts as the program, even when there are cookies as well.
pub async fn admit_programs(
    State(tokens): State<ApiTokens>,
    State(limits): State<Arc<RateLimits>>,
    path: Option<MatchedPath>,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let token = bearer_token(request.headers()).filter(|token| is_api_token(token));
    // Without a route there is nothing to protect, and the answer is that there is none.
    let (Some(token), Some(path)) = (token, path) else {
        return Ok(next.run(request).await);
    };
    let need = api_grant::need(request.method(), path.as_str()).ok_or(AppError::ApiTokenNotAccepted)?;
    let program = tokens.authenticate(token).await?.ok_or(AppError::ApiTokenInvalid)?;
    Actor::identify(request.extensions(), &program.user);

    // Requests that are refused below count as well.
    let usage = program
        .per_minute
        .map(|per_minute| limits.programs.count_up_to(&program.user.id, per_minute));
    if let Some(usage) = usage.filter(Usage::is_exceeded) {
        return Ok(usage.refusal(Timestamp::now()));
    }

    let mut requester = Requester::from(program);
    if request.extensions().get::<WithoutRole>().is_some() {
        requester.user.role = None;
    }
    if let Need::Permission(permission) = need {
        requester.require(permission)?;
    }
    request.extensions_mut().insert(requester);
    let response = next.run(request).await;
    Ok(match usage {
        Some(usage) => usage.describe(response),
        None => response,
    })
}

#[cfg(test)]
mod tests {
    use axum::http::{
        HeaderMap, Method, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER},
    };
    use serde_json::{Value, json};

    use crate::{
        access::{Action, Permission, Reach, Resource},
        api_grant::{Endpoint, GRANTS, OPEN},
        testing::{Actor, Answer, TestServer},
    };

    const TOKENS: &str = "/api/auth/token";
    const EVENTS: &str = "/api/calendar/events?year=2026&month=1";

    fn headers(token: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::from_iter([(CONTENT_TYPE, "application/json".parse().unwrap())]);
        if let Some(token) = token {
            headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        }
        headers
    }

    async fn send(server: &TestServer, method: Method, actor: Actor, path: &str, body: &Value) -> Answer {
        server
            .request_with(method, actor, path, headers(None), body.to_string().into_bytes())
            .await
    }

    async fn call(server: &TestServer, token: &str, method: Method, path: &str) -> Answer {
        call_with(server, token, method, path, Vec::new()).await
    }

    async fn call_with(server: &TestServer, token: &str, method: Method, path: &str, body: Vec<u8>) -> Answer {
        server.request_with(method, Actor::Nobody, path, headers(Some(token)), body).await
    }

    async fn issue(server: &TestServer, actor: Actor, permissions: &[&str]) -> (String, u64) {
        let answer = send(server, Method::POST, actor, TOKENS, &json!({ "permissions": permissions })).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        let issued = &answer.body["data"];
        (issued["token"].as_str().unwrap().to_owned(), issued["id"].as_u64().unwrap())
    }

    fn outcome(answer: &Answer) -> (u16, &str) {
        (answer.status.as_u16(), answer.body["error"]["code"].as_str().unwrap_or_default())
    }

    async fn sql(server: &TestServer, statement: &'static str) {
        sqlx::raw_sql(statement).execute(&server.database).await.unwrap();
    }

    fn address(path: &str) -> String {
        let segments = path.split('/').map(|segment| if segment.starts_with('{') { "1" } else { segment });
        segments.collect::<Vec<_>>().join("/")
    }

    #[tokio::test]
    async fn every_address_asks_for_its_permission() {
        let server = TestServer::start("programs_addresses").await;
        let (token, _) = issue(&server, Actor::Admin, &["all:dashboard:read"]).await;
        for grant in GRANTS {
            // The game answers in its own words, and the dashboard is what this token opens.
            let Permission { reach, resource, .. } = grant.permission;
            if reach == Reach::All && matches!(resource, Resource::Rbms | Resource::Dashboard) {
                continue;
            }
            for Endpoint { method, path } in grant.endpoints {
                let answer = call(&server, &token, method.clone(), &address(path)).await;
                assert_eq!(outcome(&answer), (403, "API_TOKEN_PERMISSION_MISSING"), "{method} {path}");
            }
        }
        for Endpoint { method, path } in OPEN {
            // The only one of them that looks for a user.
            let path = path.replace("user/{id}/profile", "user/compare-user-normal/profile");
            let answer = call(&server, &token, method.clone(), &address(&path)).await;
            let (status, code) = outcome(&answer);
            assert!(!matches!(status, 401 | 403 | 405), "{method} {path}: {status} {code}");
            assert_ne!(code, "NOT_FOUND", "{method} {path}");
        }
        assert_eq!(outcome(&call(&server, &token, Method::GET, "/api/admin/dashboard").await).0, 200);
        assert_eq!(
            outcome(&call(&server, &token, Method::GET, "/api/nothing").await),
            (404, "NOT_FOUND")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn no_permission_opens_what_would_give_more() {
        let server = TestServer::start("programs_closed").await;
        let everything: Vec<_> = GRANTS.iter().map(|grant| grant.permission.to_string()).collect();
        let everything: Vec<_> = everything.iter().map(String::as_str).collect();
        let (token, _) = issue(&server, Actor::Admin, &everything).await;
        for (method, path) in [
            (Method::GET, TOKENS),
            (Method::POST, TOKENS),
            (Method::DELETE, TOKENS),
            (Method::DELETE, "/api/auth/token/1"),
            (Method::GET, "/api/auth/token/permissions"),
            (Method::GET, "/api/admin/api-tokens"),
            (Method::DELETE, "/api/admin/api-tokens/1"),
            (Method::GET, "/api/admin/api-limits"),
            (Method::PUT, "/api/admin/api-limits/default"),
            (Method::PUT, "/api/admin/api-limits/users/compare-user-normal"),
            (Method::DELETE, "/api/admin/api-limits/users/compare-user-normal"),
            (Method::GET, "/api/admin/users"),
            (Method::PATCH, "/api/admin/users/compare-user-normal"),
            (Method::GET, "/api/admin/sessions"),
            (Method::DELETE, "/api/blog/admin/users/compare-user-normal"),
            (Method::GET, "/api/mail/admin/accounts"),
            (Method::POST, "/api/mail/accounts"),
            (Method::PATCH, "/api/mail/accounts/1/connection"),
            (Method::GET, "/api/calendar/subscription"),
            (Method::GET, "/api/calendar/admin/events"),
            (Method::GET, "/api/drive/admin/assets"),
            (Method::GET, "/api/ai/admin/sessions"),
            (Method::POST, "/api/ai/providers"),
            (Method::POST, "/api/weather/keys"),
            (Method::GET, "/api/weather/admin/keys"),
            (Method::POST, "/api/spotify/keys"),
            (Method::GET, "/api/spotify/widget-tokens"),
            (Method::GET, "/api/metrics/tokens"),
            (Method::GET, "/api/logs/device-keys"),
            (Method::GET, "/api/resume/admin"),
            (Method::GET, "/api/me/overview"),
            (Method::POST, "/api/jobs/drive/evict-r2"),
        ] {
            let answer = call(&server, &token, method.clone(), path).await;
            assert_eq!(outcome(&answer), (403, "API_TOKEN_NOT_ACCEPTED"), "{method} {path}");
        }
        // These know nothing but the cookies of the hub.
        for path in ["/api/auth/list-sessions", "/api/auth/admin/list-users"] {
            assert_eq!(
                call(&server, &token, Method::GET, path).await.status,
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn acts_for_its_user_and_nobody_else() {
        let server = TestServer::start("programs_own").await;
        let (token, _) = issue(&server, Actor::User, &["own:calendar:read"]).await;
        let (seen, own) = tokio::join!(call(&server, &token, Method::GET, EVENTS), server.get(Actor::User, EVENTS));
        assert_eq!(seen.status, StatusCode::OK);
        assert_eq!(seen.body, own.body);
        assert_eq!(seen.headers[CACHE_CONTROL], "private, no-store");
        assert_eq!(seen.headers["x-ratelimit-limit"], "60");
        let answer = call(&server, &token, Method::DELETE, "/api/calendar/groups/1").await;
        assert_eq!(outcome(&answer), (403, "API_TOKEN_PERMISSION_MISSING"));
        assert!(answer.body["error"]["message"].as_str().unwrap().contains("own:calendar:delete"));

        // The token counts, not the session that comes with it.
        let path = "/api/drive/assets";
        let answer = server
            .request_with(Method::GET, Actor::Admin, path, headers(Some(&token)), Vec::new())
            .await;
        assert_eq!(outcome(&answer), (403, "API_TOKEN_PERMISSION_MISSING"));
        assert_eq!(server.get(Actor::Admin, path).await.status, StatusCode::OK);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_change_counts_for_the_next_request() {
        let server = TestServer::start("programs_changes").await;
        let (token, id) = issue(&server, Actor::Editor, &["own:calendar:read", "all:post:read"]).await;
        let posts = async || call(&server, &token, Method::GET, "/api/blog/admin/posts").await;
        assert_eq!(posts().await.status, StatusCode::OK);

        sql(&server, "UPDATE user SET role = 'user' WHERE id = 'test-user-editor'").await;
        assert_eq!(outcome(&posts().await), (403, "FORBIDDEN"));
        assert_eq!(call(&server, &token, Method::GET, EVENTS).await.status, StatusCode::OK);
        sql(&server, "UPDATE user SET role = 'operator,editor' WHERE id = 'test-user-editor'").await;
        assert_eq!(posts().await.status, StatusCode::OK);
        // More roles do not give the token more.
        let logs = call(&server, &token, Method::GET, "/api/logs").await;
        assert_eq!(outcome(&logs), (403, "API_TOKEN_PERMISSION_MISSING"));

        for (change, undo) in [
            (
                "UPDATE user SET banned = TRUE WHERE id = 'test-user-editor'",
                "UPDATE user SET banned = FALSE WHERE id = 'test-user-editor'",
            ),
            (
                "UPDATE api_token SET expires_at = NOW(3) - INTERVAL 1 SECOND WHERE user_id = 'test-user-editor'",
                "UPDATE api_token SET expires_at = NOW(3) + INTERVAL 1 DAY WHERE user_id = 'test-user-editor'",
            ),
        ] {
            sql(&server, change).await;
            assert_eq!(outcome(&posts().await), (401, "API_TOKEN_INVALID"), "{change}");
            sql(&server, undo).await;
            assert_eq!(posts().await.status, StatusCode::OK, "{undo}");
        }
        // Nobody else can revoke it but an administrator.
        let path = format!("{TOKENS}/{id}");
        assert_eq!(server.delete(Actor::User, &path).await.status, StatusCode::NOT_FOUND);
        assert_eq!(
            server.delete(Actor::Editor, &format!("/api/admin/api-tokens/{id}")).await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(posts().await.status, StatusCode::OK);
        assert_eq!(server.delete(Actor::Editor, &path).await.status, StatusCode::OK);
        assert_eq!(outcome(&posts().await), (401, "API_TOKEN_INVALID"));
        assert_eq!(
            outcome(&call(&server, "hub_unknown", Method::GET, EVENTS).await),
            (401, "API_TOKEN_INVALID")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn a_role_adds_only_what_the_token_permits() {
        let server = TestServer::start("programs_roles").await;
        let total = async |token: &str| {
            let answer = call(&server, token, Method::GET, "/api/blog/posts?limit=1").await;
            answer.body["pagination"]["total"].as_i64().unwrap()
        };
        let as_visitor = server.get(Actor::Nobody, "/api/blog/posts?limit=1").await.body["pagination"]["total"].clone();
        let as_admin = server.get(Actor::Admin, "/api/blog/posts?limit=1").await.body["pagination"]["total"].clone();
        assert_ne!(as_visitor, as_admin);
        let (narrow, _) = issue(&server, Actor::Admin, &["own:calendar:read", "all:dashboard:read"]).await;
        let (wide, _) = issue(&server, Actor::Admin, &["all:post:read"]).await;
        assert_eq!(total(&narrow).await, as_visitor);
        assert_eq!(total(&wide).await, as_admin);

        // The dashboard leaves out what the token may not look at.
        let dashboard = call(&server, &narrow, Method::GET, "/api/admin/dashboard").await;
        assert_eq!(dashboard.body["data"], json!({ "counts": {}, "todo": [] }));

        // Leaving out links takes a permission of its own.
        let (site, _) = issue(&server, Actor::Admin, &["all:site:read", "all:site:write"]).await;
        let links = call(&server, &site, Method::GET, "/api/blog/admin/site-links").await;
        assert_eq!(links.status, StatusCode::OK);
        server.stop().await;
    }

    #[tokio::test]
    async fn administrators_decide_how_much_programs_may_ask() {
        let server = TestServer::start("programs_limits").await;
        let change = async |actor, method: Method, path: &str, per_minute: i64| {
            let path = format!("/api/admin/api-limits/{path}");
            send(&server, method, actor, &path, &json!({ "perMinute": per_minute })).await
        };
        for actor in [Actor::User, Actor::Editor, Actor::Operator] {
            for (method, path) in [
                (Method::PUT, "default"),
                (Method::PUT, "users/compare-user-normal"),
                (Method::DELETE, "users/compare-user-normal"),
            ] {
                assert_eq!(
                    outcome(&change(actor, method, path, 1000).await),
                    (403, "FORBIDDEN"),
                    "{actor:?} {path}"
                );
            }
            assert_eq!(server.get(actor, "/api/admin/api-limits").await.status, StatusCode::FORBIDDEN);
        }
        assert_eq!(
            change(Actor::Nobody, Method::PUT, "default", 1000).await.status,
            StatusCode::UNAUTHORIZED
        );
        for invalid in [-1, 0, 10_001] {
            assert_eq!(
                outcome(&change(Actor::Admin, Method::PUT, "default", invalid).await),
                (400, "VALIDATION_ERROR")
            );
        }
        assert_eq!(
            outcome(&change(Actor::Admin, Method::PUT, "users/nobody", 5).await),
            (404, "NOT_FOUND")
        );

        let answer = change(Actor::Admin, Method::PUT, "default", 2).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        let overview = answer.body["data"].clone();
        assert_eq!(overview, json!({ "defaultPerMinute": 2, "maxPerMinute": 10_000, "users": [] }));
        let (first, _) = issue(&server, Actor::User, &["own:calendar:read"]).await;
        let (second, _) = issue(&server, Actor::User, &["own:drive:read"]).await;
        let (admin, _) = issue(&server, Actor::Admin, &["own:calendar:read"]).await;
        // All programs of a user count together, also when they are refused.
        assert_eq!(
            call(&server, &first, Method::GET, EVENTS).await.headers["x-ratelimit-remaining"],
            "1"
        );
        assert_eq!(call(&server, &second, Method::GET, EVENTS).await.status, StatusCode::FORBIDDEN);
        for token in [&first, &second] {
            let answer = call(&server, token, Method::GET, EVENTS).await;
            assert_eq!(outcome(&answer), (429, "RATE_LIMIT_EXCEEDED"));
            assert!(answer.headers.contains_key(RETRY_AFTER));
        }
        // The pages of the same user are not programs.
        assert_eq!(server.get(Actor::User, EVENTS).await.status, StatusCode::OK);
        for _ in 0..5 {
            let answer = call(&server, &admin, Method::GET, EVENTS).await;
            assert_eq!(answer.status, StatusCode::OK);
            assert!(!answer.headers.contains_key("x-ratelimit-limit"));
        }

        let overview = change(Actor::Admin, Method::PUT, "users/compare-user-normal", 7).await.body["data"].clone();
        assert_eq!(overview["users"][0]["perMinute"], 7);
        assert_eq!(overview["users"][0]["isUnlimited"], false);
        assert_eq!(call(&server, &first, Method::GET, EVENTS).await.headers["x-ratelimit-limit"], "7");
        let choices = server.get(Actor::User, "/api/auth/token/permissions").await.body["data"].clone();
        assert_eq!(choices["perMinute"], 7);
        let listed = server.get(Actor::Admin, "/api/admin/api-tokens?userId=compare-user-normal").await;
        assert_eq!(listed.body["data"][0]["perMinute"], 7);
        change(Actor::Admin, Method::DELETE, "users/compare-user-normal", 0).await;
        assert_eq!(outcome(&call(&server, &first, Method::GET, EVENTS).await).0, 429);

        // An administrator is free of a limit only for as long as they are one.
        change(Actor::Admin, Method::PUT, "users/compare-user-admin", 1).await;
        assert_eq!(call(&server, &admin, Method::GET, EVENTS).await.status, StatusCode::OK);
        sql(&server, "UPDATE user SET role = 'editor' WHERE id = 'compare-user-admin'").await;
        assert_eq!(call(&server, &admin, Method::GET, EVENTS).await.status, StatusCode::OK);
        assert_eq!(outcome(&call(&server, &admin, Method::GET, EVENTS).await).0, 429);
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_a_token_once() {
        let server = TestServer::start("programs_secrecy").await;
        let body = json!({ "name": "일정 동기화", "expiresInDays": 30, "permissions": ["own:calendar:read"] });
        let answer = send(&server, Method::POST, Actor::User, TOKENS, &body).await;
        assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
        let token = answer.body["data"]["token"].as_str().unwrap();
        let secret = token.strip_prefix("hub_").unwrap();
        assert_eq!(secret.len(), 64);
        call(&server, token, Method::GET, EVENTS).await;
        server.settle().await;

        let list = server.get(Actor::User, TOKENS).await;
        let listed = list.body["data"].as_array().unwrap().last().unwrap();
        assert_eq!(listed["last4"], secret[60..]);
        assert_eq!(listed["permissions"], json!(["own:calendar:read"]));
        assert!(listed["lastUsedAt"].is_string());
        let everywhere = server.get(Actor::Admin, "/api/admin/api-tokens").await;
        let stored = sqlx::query!(
            r#"SELECT CONCAT_WS(' ', token, name, last4, permissions) AS "row!: String" FROM api_token
               UNION ALL SELECT CONCAT_WS(' ', path, user_agent, error_code) FROM api_request_log
               UNION ALL SELECT CONCAT_WS(' ', error_description, details) FROM log_events"#
        );
        let stored = stored.fetch_all(&server.database).await.unwrap();
        let shown = [list.body.to_string(), everywhere.body.to_string(), format!("{stored:?}")];
        assert!(shown.iter().all(|text| !text.contains(secret)));
        let recorded = sqlx::query_scalar!("SELECT user_id FROM api_request_log WHERE path = '/api/calendar/events'");
        assert_eq!(
            recorded.fetch_one(&server.database).await.unwrap().as_deref(),
            Some("compare-user-normal")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn nobody_issues_more_than_their_roles_permit() {
        let server = TestServer::start("programs_issuing").await;
        for (actor, name) in [
            (Actor::User, "all:post:read"),
            (Actor::Editor, "all:log:read"),
            (Actor::Operator, "all:trender:write"),
            (Actor::Admin, "all:user:set-role"),
        ] {
            let answer = send(&server, Method::POST, actor, TOKENS, &json!({ "permissions": [name] })).await;
            assert_eq!(outcome(&answer), (400, "VALIDATION_ERROR"), "{actor:?} {name}");
            assert_eq!(answer.body["error"]["fields"][0]["path"], "permissions[0]");
        }
        let answer = send(&server, Method::POST, Actor::User, TOKENS, &json!({ "permissions": [] })).await;
        assert_eq!(outcome(&answer), (400, "VALIDATION_ERROR"));

        let offered = async |actor| {
            let answer = server.get(actor, "/api/auth/token/permissions").await;
            let names = answer.body["data"]["permissions"].as_array().unwrap().iter();
            names.map(|choice| choice["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert!(offered(Actor::User).await.iter().all(|name| name.starts_with("own:")));
        let admin = offered(Actor::Admin).await;
        assert_eq!(admin.len(), GRANTS.len());
        assert!(admin.contains(&Permission::all(Resource::Trender, Action::Write).to_string()));
        assert_eq!(
            server.get(Actor::Nobody, "/api/auth/token/permissions").await.status,
            StatusCode::UNAUTHORIZED
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_articles_with_a_token_instead_of_a_signature() {
        let server = TestServer::start_with("programs_ingest", None).await;
        let batch = json!({
            "providerId": "sample-news",
            "items": [{ "url": "https://program.example.test/1", "titleOriginal": "제목", "lang": "ko" }],
        });
        let ingest = async |token: &str| {
            let body = batch.to_string().into_bytes();
            call_with(&server, token, Method::POST, "/api/trender/ingest", body).await
        };
        let (reader, _) = issue(&server, Actor::Admin, &["all:trender:read"]).await;
        assert_eq!(outcome(&ingest(&reader).await), (403, "API_TOKEN_PERMISSION_MISSING"));
        let (writer, _) = issue(&server, Actor::Admin, &["all:trender:write"]).await;
        let answer = ingest(&writer).await;
        assert_eq!(answer.body["data"], json!({ "inserted": 1, "skipped": 0, "rejected": [] }));
        sql(&server, "UPDATE user SET role = 'operator' WHERE id = 'compare-user-admin'").await;
        assert_eq!(outcome(&ingest(&writer).await), (403, "FORBIDDEN"));
        server.stop().await;
    }

    #[tokio::test]
    async fn older_tokens_only_administer_the_game() {
        let server = TestServer::start("programs_older").await;
        server.switch("rbms", "on").await;
        let game = "/api/rbms/admin/traces/usage";
        // The seed stores this one as the server before did, without permissions.
        let older = "api-token-admin";
        assert_eq!(call(&server, older, Method::GET, game).await.status, StatusCode::OK);
        assert_eq!(outcome(&call(&server, older, Method::GET, EVENTS).await), (401, "UNAUTHORIZED"));
        // Callers that know nothing of permissions still get what they got.
        let answer = send(&server, Method::POST, Actor::Admin, TOKENS, &json!({})).await;
        assert_eq!(answer.body["data"]["permissions"], json!(["all:rbms:write"]));
        let same = answer.body["data"]["token"].as_str().unwrap();
        assert_eq!(call(&server, same, Method::GET, game).await.status, StatusCode::OK);
        assert_eq!(outcome(&call(&server, same, Method::GET, EVENTS).await).0, 403);
        let (narrow, _) = issue(&server, Actor::Admin, &["all:post:write"]).await;
        assert_eq!(outcome(&call(&server, &narrow, Method::GET, game).await), (403, "FORBIDDEN"));
        server.stop().await;
    }
}
