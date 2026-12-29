//! Buttons and automations. Programs with a token can press buttons, but only the user makes something that goes on by itself.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{get, patch, post},
};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    memo::{Automation, AutomationChanges, Memo, NewAutomation, Press, Ran},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changes = Router::new()
        .route("/automations", post(add))
        .route("/automations/{id}", patch(change).delete(remove))
        .route("/automations/{id}/run", post(run))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new().route("/pages/{id}/automations", get(list)).merge(changes)
}

pub async fn list(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Vec<Automation>>> {
    memo.automations(&user.id, page_id).await.map(Success)
}

pub async fn add(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewAutomation>,
) -> Result<(StatusCode, Success<Automation>)> {
    Ok((StatusCode::CREATED, Success(memo.add_automation(&user.id, new).await?)))
}

pub async fn change(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<AutomationChanges>,
) -> Result<Success<Automation>> {
    memo.change_automation(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.delete_automation(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn run(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(press): ValidJson<Press>,
) -> Result<Success<Ran>> {
    memo.press(&user.id, id, &press).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::Method;
    use serde_json::{Value, json};
    use tokio::time::sleep;

    use crate::{
        routes::memo::{
            databases::tests::{add, change, create_database, name},
            tests::{create, post, read, refusal, refused, send, start},
        },
        testing::{Actor, TestServer},
    };

    const USER: &str = "compare-user-normal";

    struct Tasks {
        source: String,
        database: String,
        status: Value,
        day: Value,
        who: Value,
    }

    async fn tasks(server: &TestServer) -> Tasks {
        let (database, source) = create_database(server, "할 일").await;
        let status = add(server, &source, json!({ "name": "상태", "type": "status" })).await;
        let day = add(server, &source, json!({ "name": "끝낸 날", "type": "date" })).await;
        let who = add(server, &source, json!({ "name": "담당", "type": "person" })).await;
        Tasks {
            source,
            database,
            status,
            day,
            who,
        }
    }

    async fn values(server: &TestServer, row: &str) -> Value {
        read(server, &format!("/pages/{row}")).await["values"].clone()
    }

    /// Automations look at rows after a pause.
    async fn wait_for(server: &TestServer, path: &str, is_there: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..200 {
            let found = read(server, path).await;
            if is_there(&found) {
                return found;
            }
            sleep(Duration::from_millis(25)).await;
        }
        panic!("it never happens: {}", read(server, path).await);
    }

    #[tokio::test]
    async fn does_what_a_button_says() {
        let server = start("memo_button").await;
        let Tasks {
            source,
            status,
            day,
            who,
            database,
        } = tasks(&server).await;
        let row = create(&server, json!({ "sourceId": source, "title": "우유 사기" })).await;
        let done = &status["options"][2];
        let actions = json!([
            { "type": "confirm", "text": "끝낼까요?" },
            { "type": "set_values", "title": "{title} 끝", "values": {
                name(&status): { "status": done["id"] }, name(&day): { "take": "today" }, name(&who): { "take": "actor" },
            } },
            { "type": "add_row", "sourceId": source, "title": "다음 {title}", "values": { name(&status): { "formula": "\"시작 전\"" } } },
            { "type": "notify", "to": ["owner"], "text": "{actor}: {title}" },
        ]);
        let button = json!({ "sourceId": source, "name": "끝내기", "trigger": { "type": "button" }, "actions": actions });
        let button = post(&server, "/automations", button).await;
        assert_eq!(
            (&button["pageId"], &button["trigger"]["type"]),
            (&json!(database), &json!("button"))
        );
        let property = json!({ "name": "끝내기", "type": "button", "config": { "automationId": button["id"] } });
        assert_eq!(add(&server, &source, property).await["config"]["automationId"], button["id"]);
        let path = format!("/automations/{}/run", name(&button));
        assert_eq!(refusal(&server, Method::POST, &path, json!({})).await, refused(409, "MEMO_NO_ROW"));
        let ran = post(&server, &path, json!({ "pageId": row })).await;
        let page = read(&server, &format!("/pages/{row}")).await;
        assert_eq!(page["title"], "우유 사기 끝");
        assert_eq!(page["values"][name(&status)]["status"], done["id"]);
        assert_eq!(page["values"][name(&who)]["person"], json!([USER]));
        assert!(page["values"][name(&day)]["date"]["from"].is_string());
        let next = read(&server, &format!("/pages/{}", ran["pageIds"][0].as_str().unwrap())).await;
        assert_eq!(next["title"], "다음 우유 사기 끝");
        assert_eq!(next["values"][name(&status)]["status"], status["options"][0]["id"]);
        let told = read(&server, "/notifications").await["items"][0].clone();
        assert_eq!((&told["kind"], &told["pageId"]), (&json!("automation"), &json!(row)));
        assert!(told["data"]["text"].as_str().unwrap().ends_with(": 우유 사기 끝"));

        // Somebody else does not press it, and finds nothing.
        let stranger = send(&server, Method::POST, Actor::Admin, &path, &json!({ "pageId": row })).await;
        assert_eq!(stranger.body["error"]["code"], "MEMO_AUTOMATION_NOT_FOUND");
        let on_page = create(&server, json!({ "title": "오늘" })).await;
        let new_note = json!({ "pageId": on_page, "name": "새 일기", "trigger": { "type": "button" }, "actions": [
            { "type": "add_page", "title": "{today} 일기", "markdown": "맑음" },
        ] });
        let new_note = post(&server, "/automations", new_note).await;
        let ran = post(&server, &format!("/automations/{}/run", name(&new_note)), json!({})).await;
        let diary = read(&server, &format!("/pages/{}/markdown", ran["pageIds"][0].as_str().unwrap())).await;
        assert_eq!(diary["markdown"], "맑음\n");
        assert_eq!(
            read(&server, &format!("/pages/{on_page}/automations"))
                .await
                .as_array()
                .unwrap()
                .len(),
            1
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn follows_what_happens_to_rows() {
        let server = start("memo_automation_rows").await;
        let Tasks {
            source,
            database,
            status,
            day,
            who,
        } = tasks(&server).await;
        let done = json!({ "conditions": [{ "propertyId": status["id"], "operator": "group_any_of", "value": ["complete"] }] });
        let ends = json!({
            "sourceId": source, "name": "끝낸 날 적기",
            "trigger": { "type": "rows", "on": ["edited"], "propertyIds": [status["id"]], "filter": done },
            "actions": [{ "type": "set_values", "values": { name(&day): { "take": "now" } } }],
        });
        let ends = post(&server, "/automations", ends).await;
        let begins = json!({
            "sourceId": source, "name": "담당 정하기", "trigger": { "type": "rows", "on": ["added"] },
            "actions": [{ "type": "set_values", "values": { name(&who): { "take": "actor" } } }],
        });
        post(&server, "/automations", begins).await;
        let row = create(&server, json!({ "sourceId": source, "title": "청소" })).await;
        let page = format!("/pages/{row}");
        let found = wait_for(&server, &page, |page| page["values"][name(&who)].is_object()).await;
        assert_eq!(found["values"].get(name(&day)), None, "it is not done yet");
        let change_status = async |place: usize| {
            let values = json!({ "values": { name(&status): { "status": status["options"][place]["id"] } } });
            change(&server, Method::PATCH, &format!("{page}/values"), values).await
        };
        change_status(1).await;
        change_status(2).await;
        wait_for(&server, &page, |page| page["values"][name(&day)].is_object()).await;
        let history = read(&server, &format!("{page}/history")).await["items"].clone();
        assert_eq!(
            (&history[0]["source"], &history[0]["tokenName"]),
            (&json!("automation"), &json!("끝낸 날 적기"))
        );

        // One that cannot do its work stops, and tells whoever has made it.
        let path = format!("/automations/{}", name(&ends));
        let gone = create(&server, json!({ "title": "사라질 곳" })).await;
        let lost = json!({ "actions": [{ "type": "add_page", "parentId": gone, "title": "x" }, { "type": "set_values", "values": { name(&day): { "text": "아무 날" } } }] });
        change(&server, Method::PATCH, &path, lost).await;
        change_status(1).await;
        sleep(Duration::from_millis(200)).await;
        change_status(2).await;
        let list = wait_for(&server, &format!("/pages/{database}/automations"), |list| {
            list[0]["isActive"] == false
        })
        .await;
        assert_eq!(list[0]["failure"]["error"]["code"], "MEMO_VALUE_INVALID");
        // The automation is off a moment before anybody hears of it.
        let told = wait_for(&server, "/notifications", |found| found["items"][0]["kind"] == "automation").await["items"][0].clone();
        assert_eq!(
            (&told["kind"], &told["data"]["failure"]["code"]),
            (&json!("automation"), &json!("MEMO_VALUE_INVALID"))
        );
        let again = change(&server, Method::PATCH, &path, json!({ "isActive": true })).await;
        assert_eq!((&again["isActive"], &again["failure"]), (&json!(true), &Value::Null));
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(values(&server, &row).await[name(&status)]["status"], status["options"][2]["id"]);
        server.stop().await;
    }

    #[tokio::test]
    async fn runs_when_the_time_has_come() {
        let server = start("memo_automation_time").await;
        let Tasks { source, status, .. } = tasks(&server).await;
        let weekly = json!({
            "sourceId": source, "name": "주간 회의",
            "trigger": { "type": "time", "startsAt": "2027-01-04T00:00:00.000Z", "timeZone": "Asia/Seoul", "repeat": { "freq": "WEEKLY" } },
            "actions": [{ "type": "add_row", "sourceId": source, "title": "{today} 회의" }],
        });
        let weekly = post(&server, "/automations", weekly).await;
        assert!(weekly["nextAt"].is_string());
        sqlx::query("UPDATE memo_automation SET next_at = NOW(3) - INTERVAL 1 MINUTE")
            .execute(&server.state.database)
            .await
            .unwrap();
        server.state.memo.ring_due().await.unwrap();
        let path = format!("/pages?parentId={}", name(&json!({ "id": weekly["pageId"] })));
        let rows = wait_for(&server, &path, |rows| rows["items"].as_array().unwrap().len() == 1).await;
        assert!(rows["items"][0]["title"].as_str().unwrap().ends_with(" 회의"));

        let invalid = |trigger: Value, actions: Value| json!({ "sourceId": source, "name": "x", "trigger": trigger, "actions": actions });
        let archive = json!([{ "type": "archive" }]);
        let at = weekly["trigger"].clone();
        assert_eq!(refusal(&server, Method::POST, "/automations", invalid(at, archive)).await.0, 400);
        let text = json!({ "conditions": [{ "propertyId": status["id"], "operator": "contains", "value": "끝" }] });
        let wrong = invalid(json!({ "type": "rows", "on": ["added"], "filter": text }), json!([]));
        assert_eq!(
            refusal(&server, Method::POST, "/automations", wrong).await,
            refused(400, "MEMO_FILTER_INVALID")
        );
        let hook = json!([{ "type": "webhook", "webhookId": status["id"] }]);
        let hook = invalid(json!({ "type": "button" }), hook);
        assert_eq!(
            refusal(&server, Method::POST, "/automations", hook).await,
            refused(404, "MEMO_WEBHOOK_NOT_FOUND")
        );
        server.stop().await;
    }
}
