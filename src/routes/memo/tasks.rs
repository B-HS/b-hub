//! Rows that are made of templates and tables, and the ones that are tasks.

use axum::{
    Router,
    extract::State,
    http::{
        HeaderValue, StatusCode,
        header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    },
    middleware::from_fn_with_state,
    response::IntoResponse,
    routing::{get, post},
};
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    filename::international_attachment,
    memo::{CsvImport, CsvReceipt, Memo, Offset, Page, TaskList},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/sources/{id}/csv", post(import_csv))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/sources/{id}/templates", get(templates))
        .route("/sources/{id}/csv", get(export_csv))
        .route("/my-tasks", get(my_tasks))
        .merge(changing)
}

pub async fn templates(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Vec<Page>>> {
    memo.templates(&user.id, id).await.map(Success)
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct TaskQuery {
    cursor: Option<Offset>,
    #[garde(inner(range(min = 1, max = 100)))]
    limit: Option<u32>,
}

pub async fn my_tasks(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<TaskQuery>,
) -> Result<Success<TaskList>> {
    memo.my_tasks(&user.id, query.cursor, query.limit).await.map(Success)
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct CsvQuery {
    /// Leaves out what the view does not show.
    view_id: Option<Uuid>,
}

pub async fn export_csv(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidQuery(query): ValidQuery<CsvQuery>,
) -> Result<impl IntoResponse> {
    let export = memo.export_csv(&user.id, id, query.view_id).await?;
    let headers = [
        (CONTENT_TYPE, HeaderValue::from_static("text/csv; charset=utf-8")),
        (CONTENT_DISPOSITION, international_attachment(&format!("{}.csv", export.title))),
    ];
    Ok((headers, export.text))
}

pub async fn import_csv(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(import): ValidJson<CsvImport>,
) -> Result<(StatusCode, Success<CsvReceipt>)> {
    let receipt = memo.import_csv(&user.id, id, import).await?;
    Ok((StatusCode::CREATED, Success(receipt)))
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, change, create_database, find, name},
            tests::{create, id, post, read, refusal, refused, start},
        },
        testing::{Actor, TestServer},
    };

    async fn values(server: &TestServer, page: &str) -> Value {
        read(server, &format!("/pages/{page}")).await["values"].clone()
    }

    async fn set(server: &TestServer, page: &str, values: Value) {
        change(server, Method::PATCH, &format!("/pages/{page}/values"), json!({ "values": values })).await;
    }

    async fn settle(server: &TestServer, source: &str, settings: Value) {
        change(
            server,
            Method::PATCH,
            &format!("/sources/{source}"),
            json!({ "settings": settings }),
        )
        .await;
    }

    async fn markdown(server: &TestServer, page: &str) -> String {
        let written = read(server, &format!("/pages/{page}/markdown")).await;
        written["markdown"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn makes_rows_of_templates() {
        let server = start("memo_template").await;
        let (database, source) = create_database(&server, "회의").await;
        let place = add(&server, &source, json!({ "name": "장소", "type": "text" })).await;
        let day = add(&server, &source, json!({ "name": "날", "type": "date" })).await;
        let who = add(&server, &source, json!({ "name": "적은 사람", "type": "person" })).await;
        let template = create(
            &server,
            json!({
                "sourceId": source, "title": "주간 회의", "isTemplate": true, "markdown": "## 안건\n\n- 지난주",
                "values": { name(&place): { "text": "3층" } },
            }),
        )
        .await;
        create(&server, json!({ "parentId": template, "title": "자료" })).await;
        settle(
            &server,
            &source,
            json!({
                "defaultTemplateId": template,
                "templates": { template.as_str(): { name(&day): "today", name(&who): "me" } },
            }),
        )
        .await;

        let templates = read(&server, &format!("/sources/{source}/templates")).await;
        assert_eq!(
            (templates.as_array().unwrap().len(), &templates[0]["isTemplate"]),
            (1, &json!(true))
        );
        let rows = post(&server, &format!("/sources/{source}/query"), json!({})).await;
        assert_eq!(rows["items"], json!([]));

        let copy = uuid::Uuid::new_v4();
        let wanted = json!({ "id": copy, "sourceId": source, "templateId": template, "values": { name(&place): { "text": "5층" } } });
        let row = create(&server, wanted.clone()).await;
        // The same request again changes nothing.
        assert_eq!(create(&server, wanted).await, row);
        let made = read(&server, &format!("/pages/{row}")).await;
        assert_eq!(made["title"], "주간 회의");
        // Only rows have numbers, so the template has not used up the first one.
        assert_eq!((&made["isTemplate"], &made["itemNumber"]), (&json!(false), &json!(1)));
        let made = &made["values"];
        assert_eq!(made[name(&place)], json!({ "text": "5층" }));
        assert!(made[name(&day)]["date"]["from"].is_string(), "{made}");
        assert_eq!(made[name(&who)]["person"].as_array().unwrap().len(), 1);
        assert_eq!(markdown(&server, &row).await.trim(), "## 안건\n\n- 지난주");
        let below = read(&server, &format!("/pages?parentId={row}")).await;
        assert_eq!(below["items"][0]["title"], "자료");
        assert_eq!(values(&server, &template).await[name(&place)], json!({ "text": "3층" }));

        let rows = post(&server, &format!("/sources/{source}/query"), json!({})).await;
        assert_eq!(rows["items"].as_array().unwrap().len(), 1);
        let refusals = [
            json!({ "sourceId": source, "templateId": row }),
            json!({ "sourceId": source, "templateId": template, "markdown": "다른 글" }),
        ];
        for mut wanted in refusals {
            wanted["id"] = json!(uuid::Uuid::new_v4());
            wanted["kind"] = json!("page");
            let answer = refusal(&server, Method::POST, "/pages", wanted.clone()).await;
            assert_eq!(answer, refused(409, "MEMO_NO_TEMPLATE"), "{wanted}");
        }
        assert_eq!(
            read(&server, &format!("/databases/{database}")).await["sources"][0]["settings"]["defaultTemplateId"],
            json!(template)
        );
    }

    #[tokio::test]
    async fn makes_pages_of_templates() {
        let server = start("memo_page_template").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "양식" })).await;
        let template = create(
            &server,
            json!({ "parentId": folder, "title": "주간 회고", "isTemplate": true, "markdown": "## 잘한 일" }),
        )
        .await;
        let titles = async |view: &str| {
            let list = read(&server, &format!("/pages?view={view}")).await;
            let items = list["items"].as_array().unwrap().iter();
            items.map(|page| page["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(
            (titles("templates").await, titles("all").await),
            (vec!["주간 회고".to_owned()], vec![])
        );
        assert_eq!(read(&server, "/bootstrap").await["counts"]["pages"], 0);

        // It goes to the default folder, or to where the request says.
        let page = create(&server, json!({ "templateId": template })).await;
        let made = read(&server, &format!("/pages/{page}")).await;
        assert_eq!((&made["title"], &made["isTemplate"]), (&json!("주간 회고"), &json!(false)));
        assert_ne!(made["parentId"], json!(folder));
        assert_eq!(markdown(&server, &page).await.trim(), "## 잘한 일");
        let named = json!({ "id": uuid::Uuid::new_v4(), "templateId": template, "parentId": folder, "title": "12월" });
        let named = post(&server, "/pages", named).await;
        assert_eq!((&named["parentId"], &named["title"]), (&json!(folder), &json!("12월")));
        // In a database it is a row.
        let (database, source) = create_database(&server, "회고").await;
        let row = post(&server, "/pages", json!({ "templateId": template, "parentId": database })).await;
        assert_eq!((&row["sourceId"], &row["itemNumber"]), (&json!(source), &json!(1)));

        // Pages become templates, and pages again.
        let page = format!("/pages/{page}");
        let turn = async |is_template: bool| refusal(&server, Method::PATCH, &page, json!({ "isTemplate": is_template })).await;
        assert_eq!(turn(true).await, (200, String::new()));
        assert_eq!(titles("templates").await.len(), 2);
        assert_eq!(turn(false).await, (200, String::new()));
        assert_eq!(titles("templates").await.len(), 1);
        let row = format!("/pages/{}", row["id"].as_str().unwrap());
        let no_template = refused(409, "MEMO_NO_TEMPLATE");
        let change = json!({ "isTemplate": true });
        assert_eq!(refusal(&server, Method::PATCH, &row, change.clone()).await, no_template);
        assert_eq!(
            refusal(&server, Method::PATCH, &format!("/pages/{folder}"), change).await,
            no_template
        );
        let wrong = json!({ "id": uuid::Uuid::new_v4(), "kind": "folder", "isTemplate": true });
        assert_eq!(refusal(&server, Method::POST, "/pages", wrong).await, no_template);
        let publish = json!({ "audience": "anyone", "options": {} });
        let publication = format!("/pages/{template}/publication");
        assert_eq!(
            refusal(&server, Method::PUT, &publication, publish).await,
            refused(409, "MEMO_CANNOT_PUBLISH")
        );
    }

    #[tokio::test]
    async fn knows_which_sprint_a_task_is_in() {
        let server = start("memo_sprints").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "제품" })).await;
        let make = async |title: &str| {
            let database = create(&server, json!({ "kind": "database", "parentId": folder, "title": title })).await;
            let source = read(&server, &format!("/databases/{database}")).await["sources"][0]["id"].clone();
            source.as_str().unwrap().to_owned()
        };
        let (sprints, tasks) = (make("스프린트").await, make("할 일").await);
        let day = add(&server, &sprints, json!({ "name": "기간", "type": "date" })).await;
        let state = add(&server, &sprints, json!({ "name": "상태", "type": "status" })).await;
        let config = json!({ "relation": { "sourceId": sprints }, "isSingle": true });
        let sprint = add(&server, &tasks, json!({ "name": "스프린트", "type": "relation", "config": config })).await;
        let many = json!({ "relation": { "sourceId": sprints } });
        let many = add(&server, &tasks, json!({ "name": "관련", "type": "relation", "config": many })).await;
        let wanted =
            |relation: &Value, date: &Value| json!({ "relationId": relation["id"], "dateId": date["id"], "statusId": state["id"] });
        let path = format!("/sources/{tasks}");
        for wrong in [wanted(&many, &day), wanted(&sprint, &state), wanted(&day, &day)] {
            let change = json!({ "settings": { "sprints": wrong } });
            assert_eq!(
                refusal(&server, Method::PATCH, &path, change).await,
                refused(400, "MEMO_PROPERTY_CONFIG")
            );
        }
        let five = vec![&sprint["id"]; 5];
        let change = json!({ "settings": { "page": { "pinned": five } } });
        assert_eq!(
            refusal(&server, Method::PATCH, &path, change).await,
            refused(400, "VALIDATION_ERROR")
        );
        let settings = json!({ "sprints": wanted(&sprint, &day), "page": { "pinned": [sprint["id"]], "place": "side" } });
        settle(&server, &tasks, settings.clone()).await;

        // Copied together, the tasks look at the copies.
        let copy = post(&server, &format!("/pages/{folder}/duplicate"), json!({})).await;
        let copies = read(&server, &format!("/pages?parentId={}", copy["id"].as_str().unwrap())).await;
        let find = async |title: &str| {
            let page = copies["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|page| page["title"] == title)
                .unwrap();
            let database = read(&server, &format!("/databases/{}", page["id"].as_str().unwrap())).await;
            database["sources"][0].clone()
        };
        let (sprints, tasks) = (find("스프린트").await, find("할 일").await);
        let id_of = |source: &Value, name: &str| {
            let properties = source["properties"].as_array().unwrap().iter();
            properties.clone().find(|property| property["name"] == name).unwrap()["id"].clone()
        };
        let copied = &tasks["settings"];
        assert_eq!(copied["sprints"]["relationId"], id_of(&tasks, "스프린트"));
        assert_eq!(copied["sprints"]["dateId"], id_of(&sprints, "기간"));
        assert_eq!(copied["sprints"]["statusId"], id_of(&sprints, "상태"));
        assert_eq!(copied["page"], json!({ "pinned": [id_of(&tasks, "스프린트")], "place": "side" }));
        assert_ne!(copied, &settings);

        // A copy of the tasks alone keeps the sprints that there are.
        let alone = read(&server, &format!("/pages?parentId={folder}")).await;
        let alone = alone["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|page| page["title"] == "할 일")
            .unwrap()["id"]
            .clone();
        let alone = post(&server, &format!("/pages/{}/duplicate", alone.as_str().unwrap()), json!({})).await;
        let alone = read(&server, &format!("/databases/{}", alone["id"].as_str().unwrap())).await;
        assert_eq!(alone["sources"][0]["settings"]["sprints"]["dateId"], day["id"]);
    }

    /// A source whose rows have parts, wait for each other, and are tasks.
    async fn plan(server: &TestServer) -> (String, [Value; 5]) {
        let (_, source) = create_database(server, "계획").await;
        let itself = |name: &str, mirror: &str, is_single: bool| {
            let config = json!({ "relation": { "sourceId": source }, "isSingle": is_single });
            json!({ "name": name, "type": "relation", "config": config, "mirror": { "name": mirror } })
        };
        let parent = add(server, &source, itself("상위", "하위", true)).await;
        let first = add(server, &source, itself("먼저 할 일", "막고 있는 일", false)).await;
        let day = add(server, &source, json!({ "name": "날", "type": "date" })).await;
        let done = add(server, &source, json!({ "name": "끝", "type": "checkbox" })).await;
        let who = add(server, &source, json!({ "name": "담당", "type": "person" })).await;
        (source, [parent, first, day, done, who])
    }

    fn date(from: &str, to: Option<&str>) -> Value {
        json!({ "date": { "from": from, "to": to, "timeZone": null } })
    }

    #[tokio::test]
    async fn keeps_parts_and_order_of_rows() {
        let server = start("memo_dependency").await;
        let (source, [parent, first, day, ..]) = plan(&server).await;
        let row = async |title: &str, values: Value| create(&server, json!({ "sourceId": source, "title": title, "values": values })).await;
        settle(&server, &source, json!({ "parentId": parent["id"] })).await;
        let whole = row("전체", json!({})).await;
        let part = row("부분", json!({ name(&parent): { "relation": [whole] } })).await;
        let piece = row("조각", json!({ name(&parent): { "relation": [part] } })).await;
        let circle = json!({ "values": { name(&parent): { "relation": [piece] } } });
        let answer = refusal(&server, Method::PATCH, &format!("/pages/{whole}/values"), circle).await;
        assert_eq!(answer, refused(400, "MEMO_TREE_CYCLE"));

        let settings = json!({ "dependencies": { "relationId": first["id"], "dateId": day["id"], "shift": "when_overlapping", "skipsWeekends": true } });
        settle(&server, &source, settings).await;
        // The 1st of February in 2027 is a Monday.
        let plan = row("설계", json!({ name(&day): date("2027-02-01", Some("2027-02-02")) })).await;
        let build = row(
            "만들기",
            json!({ name(&day): date("2027-02-03", Some("2027-02-04")), name(&first): { "relation": [plan] } }),
        )
        .await;
        let test = row(
            "시험",
            json!({ name(&day): date("2027-02-05", None), name(&first): { "relation": [build] } }),
        )
        .await;
        let party = row(
            "잔치",
            json!({ name(&day): date("2027-02-26", None), name(&first): { "relation": [test] } }),
        )
        .await;
        set(&server, &plan, json!({ name(&day): date("2027-02-01", Some("2027-02-04")) })).await;
        let expected = [
            (&build, date("2027-02-05", Some("2027-02-06"))),
            (&test, date("2027-02-08", None)),
            (&party, date("2027-02-26", None)),
        ];
        for (id, expected) in expected {
            let found = values(&server, id).await[name(&day)].clone();
            assert_eq!(
                (&found["date"]["from"], &found["date"]["to"]),
                (&expected["date"]["from"], &expected["date"]["to"]),
                "{id}"
            );
        }
        let wrong = json!({ "settings": { "parentId": first["id"] } });
        let answer = refusal(&server, Method::PATCH, &format!("/sources/{source}"), wrong).await;
        assert_eq!(answer, refused(400, "MEMO_PROPERTY_CONFIG"));
    }

    #[tokio::test]
    async fn gathers_the_tasks_of_a_user() {
        let server = start("memo_task").await;
        let (source, [_, _, day, done, who]) = plan(&server).await;
        settle(
            &server,
            &source,
            json!({ "tasks": { "statusId": done["id"], "dateId": day["id"] } }),
        )
        .await;
        let row = async |title: &str, values: Value| create(&server, json!({ "sourceId": source, "title": title, "values": values })).await;
        row("언젠가", json!({})).await;
        let late = row("늦게", json!({ name(&day): date("2027-03-01", None) })).await;
        row("일찍", json!({ name(&day): date("2027-02-01", None) })).await;
        row("끝난 것", json!({ name(&done): { "checkbox": true } })).await;
        let titles = async || {
            let tasks = read(&server, "/my-tasks").await;
            let items = tasks["items"].as_array().unwrap().iter();
            items.map(|row| row["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(titles().await, ["일찍", "늦게", "언젠가"]);
        let page = read(&server, "/my-tasks?limit=2").await;
        assert_eq!(page["items"][0]["values"][name(&day)]["date"]["from"], "2027-02-01");
        let cursor = page["nextCursor"].to_string();
        let rest = read(&server, &format!("/my-tasks?cursor={}", cursor.trim_matches('"'))).await;
        assert_eq!((rest["items"].as_array().unwrap().len(), &rest["nextCursor"]), (1, &Value::Null));

        // With a person, only what is theirs is a task of the user.
        settle(
            &server,
            &source,
            json!({ "tasks": { "statusId": done["id"], "dateId": day["id"], "personId": who["id"] } }),
        )
        .await;
        assert_eq!(titles().await, [""; 0]);
        set(&server, &late, json!({ name(&who): { "person": ["compare-user-normal"] } })).await;
        assert_eq!(titles().await, ["늦게"]);
    }

    #[tokio::test]
    async fn reads_and_writes_tables() {
        let server = start("memo_csv").await;
        let (database, source) = create_database(&server, "장보기").await;
        let price = add(&server, &source, json!({ "name": "값", "type": "number" })).await;
        let twice = json!({ "name": "두 배", "type": "formula", "config": { "formula": { "expression": "prop(\"값\") * 2" } } });
        add(&server, &source, twice).await;
        let import = json!({
            "id": id(),
            "csv": "제목,값,가게,산 날\n\"사과, 배\",\"1,200\",시장,2027-02-01\n우유,비쌈,마트,2027-02-02\n빵,900,시장,\n과자,,마트,2027-02-03 ~ 2027-02-04\n",
        });
        let path = format!("/sources/{source}/csv");
        let receipt = post(&server, &path, import.clone()).await;
        assert_eq!((&receipt["rowCount"], &receipt["lostCount"]), (&json!(4), &json!(1)));
        let shop = find(&receipt["source"], &json!("가게"));
        assert_eq!((&shop["type"], shop["options"].as_array().unwrap().len()), (&json!("select"), 2));
        assert_eq!(find(&receipt["source"], &json!("산 날"))["type"], "date");
        // The same request again adds nothing.
        post(&server, &path, import).await;
        let found = post(&server, &format!("/sources/{source}/query"), json!({})).await;
        assert_eq!(found["items"].as_array().unwrap().len(), 4);
        assert_eq!(found["items"][0]["values"][name(&price)], json!({ "number": 1200.0 }));

        let export = async |query: &str| {
            let answer = server.get(Actor::User, &format!("/api/memo{path}{query}")).await;
            String::from_utf8(answer.bytes).unwrap().trim_start_matches('\u{feff}').to_owned()
        };
        let text = export("").await;
        let mut lines = text.lines();
        let header = lines.next().unwrap();
        assert!(header.contains("값,두 배,가게,산 날"), "{text}");
        assert_eq!(lines.next(), Some("\"사과, 배\",1200,2400,시장,2027-02-01"), "{text}");
        assert_eq!(text.lines().count(), 5);

        let config = json!({
            "filter": { "conditions": [{ "propertyId": price["id"], "operator": "not_empty" }] },
            "sorts": [{ "propertyId": price["id"] }],
            "properties": [{ "propertyId": shop["id"], "isVisible": true }, { "propertyId": price["id"], "isVisible": true }],
        });
        let view = json!({ "pageId": database, "type": "table", "name": "비싼 것", "sourceId": source, "config": config });
        let view = post(&server, "/views", view).await;
        let text = export(&format!("?viewId={}", name(&view))).await;
        assert_eq!(text.lines().skip(1).collect::<Vec<_>>(), ["빵,시장,900", "\"사과, 배\",시장,1200"]);
    }
}
