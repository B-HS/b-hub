//! Forms, which anybody can answer whom they are open for. Mostly nobody has to sign in.

use std::sync::Arc;

use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{get, post},
};
use uuid::Uuid;

use super::limit_visitors;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, ForwardedFor, Id, ValidJson},
    memo::{Memo, NewAnswers, OpenForm, Thanks},
    rate_limit::{RateLimits, client_key},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/forms/{id}", get(show))
        .route(
            "/forms/{id}/answers",
            post(answer).route_layer(from_fn_with_state(state.clone(), limit_answers)),
        )
        .route_layer(from_fn_with_state(state.clone(), limit_visitors))
}

/// Every answer becomes a row, so nobody gets to send many.
async fn limit_answers(client: ForwardedFor, State(limits): State<Arc<RateLimits>>, request: Request, next: Next) -> Response {
    let usage = limits.memo_forms.count(&client_key(client.address()));
    usage.enforce(request, next).await
}

pub async fn show(user: Option<CurrentUser>, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<OpenForm>> {
    memo.form(visitor(user.as_ref()), id).await.map(Success)
}

pub async fn answer(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(answers): ValidJson<NewAnswers>,
) -> Result<(StatusCode, Success<Thanks>)> {
    let thanks = memo.answer_form(visitor(user.as_ref()), id, answers).await?;
    Ok((StatusCode::CREATED, Success(thanks)))
}

fn visitor(user: Option<&CurrentUser>) -> Option<&str> {
    user.map(|CurrentUser(user)| &*user.id)
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, change, create_database, name},
            tests::{id, post, read, send, start},
        },
        testing::{Actor, TestServer},
    };

    /// A form for a party. Whoever comes says what they eat.
    struct Party {
        source: String,
        form: String,
        title: Value,
        comes: Value,
        food: Value,
        note: Value,
    }

    async fn party(server: &TestServer, settings: Value) -> Party {
        let (database, source) = create_database(server, "모임").await;
        let title = read(server, &format!("/databases/{database}")).await["sources"][0]["properties"][0].clone();
        let comes = add(server, &source, json!({ "name": "와요", "type": "checkbox" })).await;
        let food = json!({ "name": "음식", "type": "multi_select", "options": [{ "name": "고기" }, { "name": "채소" }] });
        let food = add(server, &source, food).await;
        let note = add(server, &source, json!({ "name": "비밀 메모", "type": "text" })).await;
        let mut form = json!({
            "isOpen": true, "title": "토요일 모임", "doneTitle": "고맙습니다",
            "questions": [
                { "propertyId": title["id"], "text": "이름이 뭐예요?", "isRequired": true },
                { "propertyId": comes["id"] },
                {
                    "propertyId": food["id"], "isRequired": true, "maxChoices": 1,
                    "shownIf": { "propertyId": comes["id"], "anyOf": ["true"] },
                },
            ],
        });
        form.as_object_mut().unwrap().extend(settings.as_object().unwrap().clone());
        let new = json!({ "pageId": database, "sourceId": source, "type": "form", "config": { "form": form } });
        let form = post(server, "/views", new).await["id"].as_str().unwrap().to_owned();
        Party {
            source,
            form,
            title,
            comes,
            food,
            note,
        }
    }

    async fn answer(server: &TestServer, actor: Actor, form: &str, answers: Value) -> (u16, Value) {
        let answer = send(server, Method::POST, actor, &format!("/forms/{form}/answers"), &answers).await;
        (answer.status.as_u16(), answer.body)
    }

    #[tokio::test]
    async fn makes_rows_of_what_strangers_answer() {
        let server = start("memo_form").await;
        let Party {
            source,
            form,
            title,
            comes,
            food,
            note,
        } = party(&server, json!({})).await;
        let shown = server.get(Actor::Nobody, &format!("/api/memo/forms/{form}")).await.body["data"].clone();
        assert_eq!(
            (&shown["title"], &shown["questions"][0]["text"]),
            (&json!("토요일 모임"), &json!("이름이 뭐예요?"))
        );
        assert_eq!(shown["questions"][2]["options"][1]["name"], "채소");
        assert!(!shown.to_string().contains("비밀 메모"), "only what is asked");

        let options = &food["options"];
        let first = json!({ "id": id(), "title": "나래", "values": {
            name(&comes): { "checkbox": true }, name(&food): { "multi_select": [options[1]["id"]] }, name(&note): { "text": "몰래" },
        } });
        let (status, thanks) = answer(&server, Actor::Nobody, &form, first.clone()).await;
        assert_eq!(
            (status, &thanks["data"]),
            (201, &json!({ "title": "고맙습니다", "text": "", "pageId": null }))
        );
        // The same again does not make another one, and neither does it change what is there.
        let mut again = first.clone();
        again["title"] = json!("다른 이름");
        assert_eq!(answer(&server, Actor::Nobody, &form, again).await.0, 201);
        let rows = post(&server, &format!("/sources/{source}/query"), json!({})).await["items"].clone();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!((&rows[0]["title"], &rows[0]["createdBy"]), (&json!("나래"), &Value::Null));
        assert_eq!(rows[0]["values"].get(name(&note)), None, "nobody has asked for that");

        // What depends on another answer is only asked with that.
        let (status, refused) = answer(
            &server,
            Actor::Nobody,
            &form,
            json!({ "values": { name(&comes): { "checkbox": true } } }),
        )
        .await;
        assert_eq!((status, &refused["error"]["code"]), (400, &json!("VALIDATION_ERROR")));
        let fields: Vec<_> = refused["error"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["path"].clone())
            .collect();
        assert_eq!(fields, [format!("values.{}", name(&title)), format!("values.{}", name(&food))]);
        let absent = json!({ "title": "다솜", "values": { name(&food): { "multi_select": [options[0]["id"]] } } });
        assert_eq!(answer(&server, Actor::Nobody, &form, absent).await.0, 201);
        let rows = post(&server, &format!("/sources/{source}/query"), json!({ "text": "다솜" })).await["items"].clone();
        assert_eq!(rows[0]["values"], json!({}));
        let both = json!({ "title": "라온", "values": {
            name(&comes): { "checkbox": true }, name(&food): { "multi_select": [options[0]["id"], options[1]["id"]] },
        } });
        assert_eq!(
            answer(&server, Actor::Nobody, &form, both).await.1["error"]["code"],
            "MEMO_VALUE_INVALID"
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_nobody_where_they_are() {
        let server = start("memo_form_place").await;
        let (database, source) = create_database(&server, "모임").await;
        let title = read(&server, &format!("/databases/{database}")).await["sources"][0]["properties"][0].clone();
        let place = add(&server, &source, json!({ "name": "어디", "type": "place" })).await;
        let form = json!({ "isOpen": true, "questions": [
            { "propertyId": title["id"], "isRequired": true }, { "propertyId": place["id"], "isRequired": true },
        ] });
        let new = json!({ "pageId": database, "sourceId": source, "type": "form", "config": { "form": form } });
        let form = post(&server, "/views", new).await["id"].as_str().unwrap().to_owned();
        let shown = server.get(Actor::Nobody, &format!("/api/memo/forms/{form}")).await.body["data"].clone();
        assert_eq!(shown["questions"].as_array().unwrap().len(), 1);
        let here = json!({ "place": { "name": "서울숲", "latitude": 37.5443, "longitude": 127.0374 } });
        let told = json!({ "title": "나래", "values": { name(&place): here } });
        let (status, refused) = answer(&server, Actor::Nobody, &form, told).await;
        assert_eq!((status, &refused["error"]["code"]), (400, &json!("MEMO_VALUE_INVALID")));
        assert_eq!(answer(&server, Actor::Nobody, &form, json!({ "title": "나래" })).await.0, 201);
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_only_whom_it_is_open_for() {
        let server = start("memo_form_audience").await;
        let settings = json!({ "audience": "signed_in", "respondentRole": "commenter" });
        let Party { form, .. } = party(&server, settings).await;
        let path = format!("/api/memo/forms/{form}");
        assert_eq!(server.get(Actor::Nobody, &path).await.status, 401);
        let (status, thanks) = answer(&server, Actor::Admin, &form, json!({ "title": "마루" })).await;
        assert_eq!(status, 201);
        let page = server
            .get(Actor::Admin, &format!("/api/memo/pages/{}", name_of(&thanks["data"]["pageId"])))
            .await;
        assert_eq!((page.status.as_u16(), &page.body["data"]["title"]), (200, &json!("마루")));
        // Naming the row of somebody else does not open it.
        let theirs = json!({ "id": thanks["data"]["pageId"], "title": "바람" });
        let (_, thanks) = answer(&server, Actor::Editor, &form, theirs).await;
        assert_eq!(thanks["data"]["pageId"], Value::Null);

        let mut config = read(&server, "/changes").await["views"]
            .as_array()
            .unwrap()
            .iter()
            .find(|view| view["id"] == json!(form))
            .unwrap()["config"]
            .clone();
        config["form"]["audience"] = json!("members");
        change(&server, Method::PATCH, &format!("/views/{form}"), json!({ "config": config })).await;
        assert_eq!(server.get(Actor::Editor, &path).await.status, 404);
        config["form"]["isOpen"] = json!(false);
        config["form"]["audience"] = json!("anyone");
        change(&server, Method::PATCH, &format!("/views/{form}"), json!({ "config": config })).await;
        assert_eq!(
            answer(&server, Actor::Nobody, &form, json!({ "title": "하루" })).await.1["error"]["code"],
            "MEMO_FORM_CLOSED"
        );
        assert_eq!(
            server.get(Actor::User, &path).await.status,
            200,
            "its owner looks at it before it opens"
        );
        server.stop().await;
    }

    fn name_of(id: &Value) -> &str {
        id.as_str().unwrap()
    }
}
