use axum::extract::State;

use crate::{
    ai::{Ai, Connection, ConnectionChanges, Model, NewConnection, ProviderName},
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson},
    response::{DELETED, Deleted, Success},
};

pub async fn list(CurrentUser(user): CurrentUser, State(ai): State<Ai>) -> Result<Success<Vec<Connection>>> {
    Ok(Success(ai.connections(&user.id).await?))
}

pub async fn create(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    ValidJson(new): ValidJson<NewConnection>,
) -> Result<Success<Connection>> {
    ai.connect(&user.id, new).await.map(Success)
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(ai): State<Ai>,
    Id(id): Id,
    ValidJson(changes): ValidJson<ConnectionChanges>,
) -> Result<Success<Connection>> {
    ai.change_connection(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(id): Id) -> Result<Success<Deleted>> {
    ai.delete_connection(&user.id, id).await?;
    Ok(Success(DELETED))
}

fn parse_provider(name: &str) -> Result<ProviderName> {
    name.parse().map_err(|_| AppError::AiProviderNotFound)
}

pub async fn models(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(provider): Id<String>) -> Result<Success<Vec<Model>>> {
    ai.models(&user.id, parse_provider(&provider)?).await.map(Success)
}

pub async fn refresh_models(CurrentUser(user): CurrentUser, State(ai): State<Ai>, Id(provider): Id<String>) -> Result<Success<Vec<Model>>> {
    ai.refresh_models(&user.id, parse_provider(&provider)?).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{
        Json, Router,
        extract::Request,
        http::{
            HeaderMap, HeaderValue, Method,
            header::{AUTHORIZATION, CONTENT_TYPE, ORIGIN},
        },
        response::{IntoResponse, Response},
    };
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use crate::testing::{Actor, Answer, TestServer};

    const ORIGIN_OF_SITE: &str = "https://site.example.test";
    const KEY: &str = "sk-test-000000000000";
    const ANSWER: &str = "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"answer\"}\n\n\
        event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":1,\"output_tokens\":2}}}\n\n";

    /// Paths with the headers that came with them.
    type Asked = Arc<Mutex<Vec<(String, HeaderMap)>>>;

    fn serve(asked: &Asked, request: &Request) -> Response {
        let path = request.uri().path().to_owned();
        asked.lock().unwrap().push((path.clone(), request.headers().clone()));
        match path.as_str() {
            "/api.openai.com/v1/models" => Json(json!({ "data": [
                { "id": "gpt-5.3-codex", "created": 1 },
                { "id": "gpt-image-1", "created": 3 },
                { "id": "gpt-5.6-sol", "created": 2 },
            ] }))
            .into_response(),
            "/api.openai.com/v1/responses" => ANSWER.into_response(),
            _ => axum::http::StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn post(server: &TestServer, path: &str, body: Value) -> Answer {
        let headers = HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ORIGIN, HeaderValue::from_static(ORIGIN_OF_SITE)),
        ]);
        server
            .request_with(Method::POST, Actor::Admin, path, headers, body.to_string().into_bytes())
            .await
    }

    #[tokio::test]
    async fn uses_openai_with_a_key() {
        let asked = Asked::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let kept = asked.clone();
        let router = Router::new().fallback(async move |request: Request| serve(&kept, &request));
        tokio::spawn(axum::serve(listener, router).into_future());
        let server = TestServer::start_configured("ai_openai_key", |config| {
            config.trusted_origins = vec![ORIGIN_OF_SITE.parse().unwrap()];
            config.ai_encryption_key = Some("compare-only-ai-encryption-key-00000".to_owned());
            config.stand_in = Some(address.parse().unwrap());
        })
        .await;

        let connected = post(
            &server,
            "/api/ai/providers",
            json!({ "provider": "openai", "credentials": { "apiKey": KEY } }),
        )
        .await;
        assert!(connected.status.is_success(), "{}", connected.body);
        // Pages from before the two were told apart send the key under the name of the ChatGPT login.
        let as_codex = json!({ "provider": "codex", "credentials": { "apiKey": KEY } });
        let stored = post(&server, "/api/ai/providers", as_codex).await;
        assert_eq!(stored.body["data"]["provider"], "openai", "{}", stored.body);
        assert_eq!(stored.body["data"]["id"], connected.body["data"]["id"]);
        assert!(!connected.body.to_string().contains(KEY));
        let models = server.get(Actor::Admin, "/api/ai/openai/models").await;
        let names: Vec<_> = models.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|model| model["modelId"].clone())
            .collect();
        assert_eq!(names.len(), 2, "{}", models.body);

        let completion = json!({
            "provider": "openai",
            "modelId": "gpt-5.6-sol",
            "maxTokens": 100,
            "messages": [{ "role": "user", "content": "question" }],
        });
        let answer = post(&server, "/api/ai/completions", completion).await;
        assert_eq!(answer.body["data"]["content"], "answer", "{}", answer.body);
        let (path, headers) = asked.lock().unwrap().last().unwrap().clone();
        assert_eq!(path, "/api.openai.com/v1/responses");
        assert_eq!(headers[AUTHORIZATION], format!("Bearer {KEY}"));
        assert!(!headers.contains_key("chatgpt-account-id"));
        server.stop().await;
    }
}
