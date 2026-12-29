//! What the user has connected pages to. Tokens for memos do not open this, because it shows what is in the calendar.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, post},
};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    memo::{CalendarUse, ConnectedPage, Connection, ConnectionQuery, Memo, NewConnection},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changes = Router::new()
        .route("/pages/{id}/connections", post(add))
        .route("/connections/{id}", delete(remove))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/calendar", get(calendar))
        .route("/pages/{id}/connections", get(list))
        .route("/connections/query", post(query))
        .merge(changes)
}

async fn calendar(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<CalendarUse>> {
    memo.calendar_use(&user.id).await.map(Success)
}

async fn list(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Vec<Connection>>> {
    memo.connections(&user.id, page_id).await.map(Success)
}

async fn add(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewConnection>,
) -> Result<(StatusCode, Success<Connection>)> {
    Ok((StatusCode::CREATED, Success(memo.connect(&user.id, page_id, new).await?)))
}

async fn remove(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.disconnect(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn query(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(query): ValidJson<ConnectionQuery>,
) -> Result<Success<Vec<ConnectedPage>>> {
    memo.connected_pages(&user.id, &query).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, time::Duration};

    use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
    use futures_util::StreamExt;
    use serde_json::{Value, json};
    use tokio::time::timeout;

    use crate::{
        routes::memo::tests::{create, id, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    /// The user whose requests the tests send.
    const USER_ID: &str = "compare-user-normal";
    const OTHER_ID: &str = "compare-user-admin";

    async fn calendar(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let headers = HeaderMap::from_iter([
            (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (header::ORIGIN, HeaderValue::from_static("https://memo.example.test")),
        ]);
        let path = format!("/api/calendar/events{path}");
        let answer = server
            .request_with(method, Actor::User, &path, headers, body.to_string().into_bytes())
            .await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    /// Meets every day from the 4th to the 10th of January 2027.
    async fn meeting(server: &TestServer) -> String {
        let event = json!({
            "title": "회의", "startDate": "2027-01-04", "endDate": "2027-01-04", "startTime": "10:00", "endTime": "11:00",
            "rrule": { "freq": "DAILY", "count": 7 },
        });
        uid(&calendar(server, Method::POST, "/create", event).await)
    }

    fn uid(event: &Value) -> String {
        event["uid"].as_str().unwrap().to_owned()
    }

    async fn connect(server: &TestServer, page: &str, event: &str, date: Option<&str>) -> Value {
        let new = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": date });
        post(server, &format!("/pages/{page}/connections"), new).await
    }

    /// The events of a page with the days on which they begin.
    async fn events(server: &TestServer, page: &str) -> Vec<(String, Option<String>, Option<String>)> {
        let found = read(server, &format!("/pages/{page}/connections")).await;
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let mut events: Vec<_> = found
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (uid(one), text(&one["occurrenceDate"]), text(&one["detail"]["startDate"])))
            .collect();
        events.sort();
        events
    }

    fn on(event: &str, date: &str) -> (String, Option<String>, Option<String>) {
        (event.to_owned(), Some(date.to_owned()), Some(date.to_owned()))
    }

    #[tokio::test]
    async fn connects_pages_with_events() {
        let server = start("memo_connection").await;
        let page = create(&server, json!({ "title": "회의록" })).await;
        let event = meeting(&server).await;
        let new = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": "2027-01-05" });
        let path = format!("/pages/{page}/connections");
        let made = post(&server, &path, new.clone()).await;
        assert_eq!(made["title"], "회의");
        assert_eq!(made["kind"], "event");
        assert_eq!(made["detail"]["startDate"], "2027-01-05");
        assert_eq!(made["detail"]["startTime"], "10:00");
        assert_eq!(made["detail"]["isRecurring"], true);
        assert_eq!(post(&server, &path, new).await["id"], made["id"], "the same request again");
        assert_eq!(
            connect(&server, &page, &event, Some("2027-01-05")).await["id"],
            made["id"],
            "already there"
        );

        let wrong = json!({ "id": id(), "kind": "event", "uid": event, "occurrenceDate": "2027-02-01" });
        let missing = refused(404, "CALENDAR_EVENT_NOT_FOUND");
        assert_eq!(
            refusal(&server, Method::POST, &path, wrong).await,
            missing,
            "nothing happens on that day"
        );
        let nothing = json!({ "id": id(), "kind": "event", "uid": "nothing" });
        assert_eq!(refusal(&server, Method::POST, &path, nothing).await, missing);

        let query = json!({ "kind": "event", "targets": [event, "nothing"] });
        let pages = post(&server, "/connections/query", query.clone()).await;
        assert_eq!(pages.as_array().unwrap().len(), 1);
        assert_eq!(pages[0]["page"]["title"], "회의록");
        assert_eq!(pages[0]["occurrenceDate"], "2027-01-05");

        calendar(&server, Method::DELETE, &format!("/{event}"), json!({})).await;
        let left = read(&server, &path).await;
        assert_eq!(left[0]["title"], "회의", "still says what it was");
        assert_eq!(left[0]["detail"], Value::Null);

        let connection = format!("/connections/{}", made["id"].as_str().unwrap());
        let removed = send(&server, Method::DELETE, Actor::User, &connection, &json!({})).await;
        assert_eq!(removed.status, StatusCode::NO_CONTENT);
        let gone = refused(404, "MEMO_CONNECTION_NOT_FOUND");
        assert_eq!(refusal(&server, Method::DELETE, &connection, json!({})).await, gone);
        assert_eq!(post(&server, "/connections/query", query).await, json!([]));
        server.stop().await;
    }

    #[tokio::test]
    async fn follows_events_that_change() {
        let server = start("memo_connection_moves").await;
        let page = create(&server, json!({})).await;
        let event = meeting(&server).await;
        for date in ["2027-01-05", "2027-01-06", "2027-01-08"] {
            connect(&server, &page, &event, Some(date)).await;
        }
        let whole = (event.clone(), None, Some("2027-01-04".to_owned()));
        connect(&server, &page, &event, None).await;

        // One of them becomes an event of its own on another day.
        let path = format!("/{event}");
        let change = json!({ "scope": "one", "occurrenceDate": "2027-01-05", "startDate": "2027-01-20", "endDate": "2027-01-20" });
        let single = uid(&calendar(&server, Method::PATCH, &path, change).await);
        let mut expected = vec![
            whole.clone(),
            on(&event, "2027-01-06"),
            on(&event, "2027-01-08"),
            (single.clone(), None, Some("2027-01-20".to_owned())),
        ];
        expected.sort();
        assert_eq!(events(&server, &page).await, expected);

        // Those from one day on become another event, a day later.
        let change = json!({ "scope": "following", "occurrenceDate": "2027-01-08", "startDate": "2027-01-09", "endDate": "2027-01-09" });
        let rest = uid(&calendar(&server, Method::PATCH, &path, change).await);
        let mut expected = vec![
            whole,
            on(&event, "2027-01-06"),
            on(&rest, "2027-01-09"),
            (rest.clone(), None, Some("2027-01-09".to_owned())),
            (single.clone(), None, Some("2027-01-20".to_owned())),
        ];
        expected.sort();
        assert_eq!(events(&server, &page).await, expected);

        // All of them two days later.
        let change = json!({ "scope": "all", "occurrenceDate": "2027-01-04", "startDate": "2027-01-06", "endDate": "2027-01-06" });
        calendar(&server, Method::PATCH, &path, change).await;
        assert!(events(&server, &page).await.contains(&on(&event, "2027-01-08")));

        // The first ones are left out, and the others stay where they are.
        let change = json!({ "startDate": "2027-01-08", "endDate": "2027-01-08" });
        calendar(&server, Method::PATCH, &path, change).await;
        assert!(events(&server, &page).await.contains(&on(&event, "2027-01-08")));
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_connections_to_nobody_else() {
        let server = start("memo_connection_private").await;
        let page = create(&server, json!({ "title": "함께 보는 회의록" })).await;
        let event = meeting(&server).await;
        let made = connect(&server, &page, &event, None).await;
        sqlx::query("INSERT INTO memo_grant (page_id, user_id, role, granted_by) VALUES (?, ?, 'manager', ?)")
            .bind(&page)
            .bind(OTHER_ID)
            .bind(USER_ID)
            .execute(&server.state.database)
            .await
            .unwrap();
        let path = format!("/pages/{page}/connections");
        let seen = server.get(Actor::Admin, &format!("/api/memo{path}")).await;
        assert_eq!((seen.status, &seen.body["data"]), (StatusCode::OK, &json!([])));
        let query = json!({ "kind": "event", "targets": [event] });
        let found = send(&server, Method::POST, Actor::Admin, "/connections/query", &query).await;
        assert_eq!(found.body["data"], json!([]));
        let connection = format!("/connections/{}", made["id"].as_str().unwrap());
        let removed = send(&server, Method::DELETE, Actor::Admin, &connection, &json!({})).await;
        assert_eq!(removed.status, StatusCode::NOT_FOUND);
        // The event of somebody else is not there for them either.
        let new = json!({ "id": id(), "kind": "event", "uid": event });
        let refused = send(&server, Method::POST, Actor::Admin, &path, &new).await;
        assert_eq!(refused.body["error"]["code"], "CALENDAR_EVENT_NOT_FOUND");
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_only_those_who_have_never_had_an_event() {
        let server = start("memo_calendar_use").await;
        for table in ["calendar_event", "deleted_calendar_event", "calendar_subscription"] {
            sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE user_id = ?")))
                .bind(USER_ID)
                .execute(&server.state.database)
                .await
                .unwrap();
        }
        let state = async || read(&server, "/calendar").await["state"].clone();
        assert_eq!(state().await, "ask");
        assert!(read(&server, "/calendar").await["timeZone"].is_string());
        let choose = |shows: bool| json!({ "showsCalendar": shows });
        send(&server, Method::PATCH, Actor::User, "/settings", &choose(true)).await;
        assert_eq!(state().await, "on");
        send(&server, Method::PATCH, Actor::User, "/settings", &choose(false)).await;
        meeting(&server).await;
        assert_eq!(state().await, "off", "having events does not count more than what the user says");
        sqlx::query("UPDATE memo_space SET settings = '{}'")
            .execute(&server.state.database)
            .await
            .unwrap();
        assert_eq!(state().await, "on");
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_devices_that_the_calendar_has_changed() {
        let server = start("memo_calendar_live").await;
        let page = create(&server, json!({})).await;
        let events = server
            .state
            .memo
            .events(USER_ID, HashSet::new(), None, || async { true })
            .await
            .unwrap();
        let mut events = Box::pin(events);
        let mut next = async || {
            let event = timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
            json!([event.name(), event])
        };
        assert_eq!(next().await[0], "changed");
        let event = meeting(&server).await;
        assert_eq!(next().await, json!(["calendar", {}]));
        connect(&server, &page, &event, None).await;
        assert_eq!(next().await, json!(["connected", { "pageId": page }]));
        server.stop().await;
    }
}
