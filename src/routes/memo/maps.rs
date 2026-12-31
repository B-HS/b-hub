use axum::{extract::State, http::header::CACHE_CONTROL, response::IntoResponse};
use serde::Serialize;

use crate::{
    access::{Action, Resource},
    error::{AppError, Result},
    extract::Requester,
    memo::MapToken,
    response::{PRIVATE, Success},
};

#[derive(Serialize)]
struct Pass {
    token: Option<String>,
}

/// Hands out what the maps need. Only administrators get to use places.
pub async fn token(requester: Requester, State(token): State<MapToken>) -> Result<impl IntoResponse> {
    if !requester.can(Resource::Memo, Action::Write) {
        return Err(AppError::MemoNotAllowed);
    }
    let token = token.get().map(str::to_owned);
    Ok(([(CACHE_CONTROL, PRIVATE)], Success(Pass { token })))
}

#[cfg(test)]
mod tests {
    use axum::http::header::CACHE_CONTROL;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::tests::{start, start_with},
        testing::Actor,
    };

    const PATH: &str = "/api/memo/maps/token";

    #[tokio::test]
    async fn gives_maps_to_administrators() {
        let server = start_with("memo_maps", |config| config.apple_maps_token = Some("for the site".to_owned())).await;
        let answer = server.get(Actor::Admin, PATH).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.body["data"]),
            (200, &json!({ "token": "for the site" }))
        );
        assert_eq!(answer.headers[CACHE_CONTROL], "private, no-store");
        assert_eq!(server.get(Actor::Nobody, PATH).await.status.as_u16(), 401);
        for actor in [Actor::User, Actor::Editor] {
            let answer = server.get(actor, PATH).await;
            assert_eq!(
                (answer.status.as_u16(), &answer.body["error"]["code"]),
                (403, &json!("MEMO_NOT_ALLOWED"))
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn works_without_maps() {
        let server = start("memo_no_maps").await;
        let answer = server.get(Actor::Admin, PATH).await;
        assert_eq!((answer.status.as_u16(), &answer.body["data"]["token"]), (200, &Value::Null));
        server.stop().await;
    }
}
