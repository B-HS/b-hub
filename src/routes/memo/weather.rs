use axum::{
    Extension,
    extract::State,
    http::header::CACHE_CONTROL,
    response::{IntoResponse, Response},
};

use crate::{
    access::{Action, Resource},
    error::AppError,
    extract::{Requester, ValidJson},
    memo::{Weather, WeatherQuery},
    middleware::Unrecorded,
    response::{PRIVATE, Success},
};

/// Tells what the weather was like. Only administrators get to use places.
pub async fn show(requester: Requester, State(weather): State<Weather>, ValidJson(query): ValidJson<WeatherQuery>) -> Response {
    if !requester.can(Resource::Memo, Action::Write) {
        return AppError::MemoNotAllowed.into_response();
    }
    match weather.at(&query).await {
        Ok(then) => ([(CACHE_CONTROL, PRIVATE)], Success(then)).into_response(),
        // The hub works without the weather, so nobody has to be told.
        Err(error @ AppError::ServiceUnavailable(_)) => (Extension(Unrecorded), error).into_response(),
        Err(error) => error.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    use axum::{
        Json, Router,
        extract::Query,
        http::{HeaderMap, Method, StatusCode, Uri},
        response::IntoResponse,
        routing::get as on_get,
    };
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use crate::{
        apple::new_apple_key,
        routes::memo::tests::{send, start, start_with},
        testing::{Actor, TestServer},
    };

    const PATH: &str = "/weather";

    async fn ask(server: &TestServer, actor: Actor, body: Value) -> (u16, Value) {
        let answer = send(server, Method::POST, actor, PATH, &body).await;
        let content = if answer.status.is_success() {
            answer.body["data"].clone()
        } else {
            answer.body["error"]["code"].clone()
        };
        (answer.status.as_u16(), content)
    }

    #[tokio::test]
    async fn tells_the_weather_to_administrators() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let kept = asked.clone();
        let respond = move |uri: Uri, headers: HeaderMap, Query(query): Query<HashMap<String, String>>| async move {
            let path = uri.path().to_owned();
            let is_signed = headers["authorization"].to_str().unwrap().starts_with("Bearer ey");
            kept.lock().unwrap().push((path.clone(), query["currentAsOf"].clone(), is_signed));
            if path.ends_with("/1/1") {
                return StatusCode::NOT_FOUND.into_response();
            }
            if path.ends_with("/2/2") {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            if path.ends_with("/3/3") {
                return Json(json!({})).into_response();
            }
            let current = json!({ "conditionCode": "MostlyClear", "temperature": -3.2, "daylight": true, "humidity": 0.4 });
            Json(json!({ "currentWeather": current })).into_response()
        };
        tokio::spawn(axum::serve(listener, Router::new().fallback(on_get(respond))).into_future());
        let server = start_with("memo_weather", |config| {
            config.apple_key = Some(new_apple_key());
            config.apple_weather_service_id = Some("net.example.weather".to_owned());
            config.stand_in = Some(address.parse().unwrap());
        })
        .await;

        let at = "2026-12-24T00:55:00.000Z";
        let there = json!({ "latitude": 37.5714, "longitude": 126.9768, "at": at });
        let weather = json!({ "at": at, "condition": "MostlyClear", "temperature": -3.2, "isDaylight": true });
        assert_eq!(ask(&server, Actor::Admin, there.clone()).await, (200, weather.clone()));
        // Nobody asks Apple twice for about the same.
        let near = json!({ "latitude": 37.5689, "longitude": 126.9801, "at": at });
        assert_eq!(ask(&server, Actor::Admin, near).await, (200, weather));
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), 1, "{asked:?}");
            let (path, time, is_signed) = &asked[0];
            assert!(path.ends_with("/weatherkit.apple.com/api/v1/weather/en/37.57/126.98"), "{path}");
            assert!(time.starts_with("2026-12-24T00:55:00"), "{time}");
            assert!(is_signed);
        }
        let (status, now) = ask(&server, Actor::Admin, json!({ "latitude": 37.57, "longitude": 126.98 })).await;
        assert_eq!((status, &now["condition"]), (200, &json!("MostlyClear")));

        for (degrees, status, code) in [
            (1, 404, "MEMO_WEATHER_MISSING"),
            (2, 503, "SERVICE_UNAVAILABLE"),
            (3, 404, "MEMO_WEATHER_MISSING"),
        ] {
            let body = json!({ "latitude": degrees, "longitude": degrees, "at": at });
            assert_eq!(ask(&server, Actor::Admin, body).await, (status, json!(code)));
        }
        for wrong in [
            json!({ "latitude": 91, "longitude": 0 }),
            json!({ "latitude": 0, "longitude": 181 }),
            json!({ "latitude": 0 }),
            json!({ "latitude": 0, "longitude": 0, "at": "2100-01-01T00:00:00Z" }),
            json!({ "latitude": 0, "longitude": 0, "name": "회사" }),
        ] {
            assert_eq!(ask(&server, Actor::Admin, wrong).await.0, 400);
        }
        assert_eq!(ask(&server, Actor::Nobody, there.clone()).await.0, 401);
        for actor in [Actor::User, Actor::Editor] {
            assert_eq!(ask(&server, actor, there.clone()).await, (403, json!("MEMO_NOT_ALLOWED")));
        }
        assert_eq!(asked.lock().unwrap().len(), 5);
        server.stop().await;
    }

    #[tokio::test]
    async fn works_without_the_weather() {
        let server = start("memo_no_weather").await;
        let answer = ask(&server, Actor::Admin, json!({ "latitude": 37.57, "longitude": 126.98 })).await;
        assert_eq!(answer, (503, json!("SERVICE_UNAVAILABLE")));
        server.stop().await;
    }
}
