//! Relations between rows, and what is worked out through them.

use axum::{
    Router,
    extract::State,
    middleware::from_fn_with_state,
    routing::{get, patch, post},
};
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{FormulaCheck, FormulaDraft, Memo, Offset, RelatedPages, RelationChange, Row},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/pages/{id}/values/{propertyId}", patch(change_relation))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/pages/{id}/values/{propertyId}", get(related))
        .route("/formulas/check", post(check_formula))
        .merge(changing)
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct RelatedQuery {
    cursor: Option<Offset>,
}

/// Lists all rows that a relation leads to. The row itself only has the first ones.
pub async fn related(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, property_id)): Id<(Uuid, Uuid)>,
    ValidQuery(query): ValidQuery<RelatedQuery>,
) -> Result<Success<RelatedPages>> {
    memo.related(&user.id, page_id, property_id, query.cursor).await.map(Success)
}

pub async fn change_relation(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, property_id)): Id<(Uuid, Uuid)>,
    ValidJson(change): ValidJson<RelationChange>,
) -> Result<Success<Row>> {
    memo.change_relation(&user.id, page_id, property_id, change).await.map(Success)
}

/// Tells whether a formula can be read, without storing anything.
pub async fn check_formula(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(draft): ValidJson<FormulaDraft>,
) -> Result<Success<FormulaCheck>> {
    memo.check_formula(&user.id, draft).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, change, create_database, name},
            tests::{create, id, post, read, refusal, refused, send, start},
        },
        testing::{Actor, TestServer},
    };

    async fn property(server: &TestServer, source: &str, database: &str, wanted: &str) -> Value {
        let database = read(server, &format!("/databases/{database}")).await;
        let sources = database["sources"].as_array().unwrap();
        let source = sources.iter().find(|known| known["id"] == source).unwrap();
        let properties = source["properties"].as_array().unwrap();
        properties
            .iter()
            .find(|property| property["name"] == wanted)
            .unwrap_or(&Value::Null)
            .clone()
    }

    async fn row(server: &TestServer, source: &str, title: &str, values: Value) -> String {
        create(server, json!({ "sourceId": source, "title": title, "values": values })).await
    }

    async fn value(server: &TestServer, page: &str, property: &Value) -> Value {
        read(server, &format!("/pages/{page}")).await["values"][name(property)].clone()
    }

    async fn set(server: &TestServer, page: &str, property: &Value, to: Value) {
        change(
            server,
            Method::PATCH,
            &format!("/pages/{page}/values"),
            json!({ "values": { name(property): to } }),
        )
        .await;
    }

    async fn titles(server: &TestServer, source: &str, query: Value) -> Vec<String> {
        let found = post(server, &format!("/sources/{source}/query"), query).await;
        let items = found["items"].as_array().unwrap().iter();
        items.map(|row| row["title"].as_str().unwrap().to_owned()).collect()
    }

    /// Projects with their tasks. The relation is stored with the tasks, and projects show it from the other side.
    struct Work {
        projects: (String, String),
        tasks: (String, String),
        /// `project` of a task, and `tasks` of a project.
        project: Value,
        mirror: Value,
        hours: Value,
        done: Value,
        house: String,
        garden: String,
        paint: String,
        plant: String,
        dig: String,
    }

    async fn work(server: &TestServer) -> Work {
        let projects = create_database(server, "프로젝트").await;
        let tasks = create_database(server, "할 일").await;
        let relation = json!({
            "name": "프로젝트", "type": "relation", "config": { "relation": { "sourceId": projects.1 }, "isSingle": true },
            "mirror": { "name": "할 일" },
        });
        let project = add(server, &tasks.1, relation).await;
        let mirror = property(server, &projects.1, &projects.0, "할 일").await;
        assert_eq!(
            (&mirror["mirrorOf"], &mirror["config"]["relation"]["sourceId"]),
            (&project["id"], &json!(tasks.1))
        );
        let hours = add(server, &tasks.1, json!({ "name": "시간", "type": "number" })).await;
        let done = add(server, &tasks.1, json!({ "name": "끝", "type": "checkbox" })).await;
        let house = row(server, &projects.1, "집", json!({})).await;
        let garden = row(server, &projects.1, "마당", json!({})).await;
        let task = async |title: &str, project_id: &str, count: f64, is_done: bool| {
            let values = json!({
                name(&project): { "relation": [project_id] }, name(&hours): { "number": count }, name(&done): { "checkbox": is_done },
            });
            row(server, &tasks.1, title, values).await
        };
        Work {
            paint: task("칠하기", &house, 6.0, true).await,
            plant: task("심기", &garden, 2.0, false).await,
            dig: task("파기", &garden, 3.5, true).await,
            projects,
            tasks,
            project,
            mirror,
            hours,
            done,
            house,
            garden,
        }
    }

    #[tokio::test]
    async fn shows_a_relation_from_both_sides() {
        let server = start("memo_relation").await;
        let work = work(&server).await;
        let mirror = &work.mirror;
        assert_eq!(
            value(&server, &work.garden, mirror).await,
            json!({ "relation": [work.plant, work.dig] })
        );
        // Every task is in one project, so a project takes it away from another one.
        set(&server, &work.house, mirror, json!({ "relation": [work.paint, work.dig] })).await;
        assert_eq!(value(&server, &work.dig, &work.project).await, json!({ "relation": [work.house] }));
        assert_eq!(value(&server, &work.garden, mirror).await, json!({ "relation": [work.plant] }));
        let before = read(&server, "/changes").await["nextCursor"].as_str().unwrap().to_owned();
        let path = format!("/pages/{}/values/{}", work.house, name(mirror));
        let changed = change(
            &server,
            Method::PATCH,
            &path,
            json!({ "add": [work.plant], "remove": [work.paint] }),
        )
        .await;
        assert_eq!(changed["values"][name(mirror)], json!({ "relation": [work.plant, work.dig] }));
        // The rows on the other side have changed as well.
        let changes = read(&server, &format!("/changes?cursor={before}")).await;
        let concerned: Vec<_> = changes["pages"].as_array().unwrap().iter().map(|page| page["id"].clone()).collect();
        for id in [&work.house, &work.garden, &work.plant, &work.paint] {
            assert!(concerned.contains(&json!(id)), "{id}");
        }
        assert_eq!(changes["values"][&work.garden].get(name(mirror)), None);

        // What is in the trash is out of sight for programs, but it keeps its place.
        post(&server, &format!("/pages/{}/trash", work.dig), json!({})).await;
        let related = read(&server, &path).await;
        assert_eq!((&related["count"], &related["items"][0]["title"]), (&json!(1), &json!("심기")));
        post(&server, &format!("/pages/{}/restore", work.dig), json!({})).await;
        assert_eq!(read(&server, &path).await["count"], 2);

        let filter = |operator: &str, ids: &[&String]| json!({ "filter": { "conditions": [{ "propertyId": mirror["id"], "operator": operator, "value": ids }] } });
        assert_eq!(titles(&server, &work.projects.1, filter("any_of", &[&work.dig])).await, ["집"]);
        assert_eq!(titles(&server, &work.projects.1, filter("none_of", &[&work.dig])).await, ["마당"]);
        let sorts = json!({ "sorts": [{ "propertyId": work.project["id"] }] });
        assert_eq!(titles(&server, &work.tasks.1, sorts).await, ["심기", "파기", "칠하기"]);

        let refusals = [
            (&work.plant, &work.project, json!({ "relation": [work.paint] })),
            (&work.plant, &work.project, json!({ "relation": [work.house, work.garden] })),
            (&work.plant, &work.project, json!({ "relation": [id()] })),
        ];
        for (page, property, value) in refusals {
            let body = json!({ "values": { name(property): value } });
            let refusal = refusal(&server, Method::PATCH, &format!("/pages/{page}/values"), body).await;
            assert_eq!(refusal, refused(400, "MEMO_VALUE_INVALID"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_both_sides_together() {
        let server = start("memo_relation_mirror").await;
        let work = work(&server).await;
        let (projects, tasks) = (&work.projects, &work.tasks);
        // Another type would leave the other side alone.
        let path = format!("/properties/{}", name(&work.project));
        let refusal = refusal(&server, Method::PUT, &format!("{path}/type"), json!({ "type": "text" })).await;
        assert_eq!(refusal, refused(400, "MEMO_PROPERTY_CONFIG"));

        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(
            property(&server, &projects.1, &projects.0, "할 일").await["deletedAt"]
                .as_str()
                .map(str::is_empty),
            Some(false)
        );
        assert_eq!(value(&server, &work.garden, &work.mirror).await, Value::Null);
        post(&server, &format!("{path}/restore"), json!({})).await;
        assert_eq!(
            value(&server, &work.garden, &work.mirror).await,
            json!({ "relation": [work.plant, work.dig] })
        );

        // The other side can go and come alone.
        change(&server, Method::PATCH, &path, json!({ "mirror": null })).await;
        assert_eq!(value(&server, &work.garden, &work.mirror).await, Value::Null);
        assert_eq!(value(&server, &work.dig, &work.project).await, json!({ "relation": [work.garden] }));
        change(&server, Method::PATCH, &path, json!({ "mirror": { "name": "일감" } })).await;
        let mirror = property(&server, &projects.1, &projects.0, "일감").await;
        assert_eq!(value(&server, &work.house, &mirror).await, json!({ "relation": [work.paint] }));

        // The copy of the other side is a relation of its own.
        let copy = id();
        post(&server, &format!("/properties/{}/duplicate", name(&mirror)), json!({ "id": copy })).await;
        let copy = json!({ "id": copy });
        assert_eq!(
            value(&server, &work.garden, &copy).await,
            json!({ "relation": [work.plant, work.dig] })
        );
        set(&server, &work.garden, &copy, json!({ "relation": [work.paint] })).await;
        assert_eq!(
            value(&server, &work.garden, &mirror).await,
            json!({ "relation": [work.plant, work.dig] })
        );

        // Copies lead to copies if both were copied together, and otherwise to the originals.
        let both = create(&server, json!({ "title": "일" })).await;
        let alone = post(&server, &format!("/pages/{}/duplicate", tasks.0), json!({})).await;
        for id in [&projects.0, &tasks.0] {
            post(&server, &format!("/pages/{id}/move"), json!({ "parentId": both })).await;
        }
        let find = async |database: &str, title: &str| {
            let database = read(&server, &format!("/databases/{database}")).await;
            let source = name(&database["sources"][0]).to_owned();
            let found = post(&server, &format!("/sources/{source}/query"), json!({})).await;
            let rows = found["items"].as_array().unwrap().clone();
            (
                database["sources"][0]["properties"].clone(),
                rows.into_iter().find(|row| row["title"] == title).unwrap(),
            )
        };
        let (properties, dig) = find(alone["id"].as_str().unwrap(), "파기").await;
        assert_eq!(dig["values"][name(&properties[1])], json!({ "relation": [work.garden] }));
        let copied = post(&server, &format!("/pages/{both}/duplicate"), json!({})).await;
        let children = read(&server, &format!("/pages?parentId={}", copied["id"].as_str().unwrap())).await;
        let copy_of = |title: &str| {
            let found = children["items"].as_array().unwrap().iter().find(|page| page["title"] == title);
            found.unwrap()["id"].as_str().unwrap().to_owned()
        };
        let (properties, dig) = find(&copy_of("할 일"), "파기").await;
        let (mirrors, garden) = find(&copy_of("프로젝트"), "마당").await;
        assert_ne!(garden["id"], json!(work.garden));
        assert_eq!(dig["values"][name(&properties[1])], json!({ "relation": [garden["id"]] }));
        let mirror = mirrors
            .as_array()
            .unwrap()
            .iter()
            .find(|property| property["name"] == "일감")
            .unwrap();
        assert_eq!(mirror["mirrorOf"], properties[1]["id"]);
        assert_eq!(garden["values"][name(mirror)]["relation"].as_array().unwrap().len(), 2);
        server.stop().await;
    }

    #[tokio::test]
    async fn works_out_rollups_and_formulas() {
        let server = start("memo_formula").await;
        let work = work(&server).await;
        let source = &work.projects.1;
        let rollup = async |title: &str, of: &Value, function: &str| {
            let rollup = json!({ "relationId": work.mirror["id"], "propertyId": of["id"], "function": function });
            add(
                &server,
                source,
                json!({ "name": title, "type": "rollup", "config": { "rollup": rollup } }),
            )
            .await
        };
        let total = rollup("걸린 시간", &work.hours, "sum").await;
        let share = rollup("끝난 만큼", &work.done, "percent_checked").await;
        let each = rollup("시간마다", &work.hours, "show_original").await;
        assert_eq!(value(&server, &work.garden, &total).await, json!({ "rollup": { "number": 5.5 } }));
        assert_eq!(value(&server, &work.garden, &share).await, json!({ "rollup": { "number": 0.5 } }));
        assert_eq!(
            value(&server, &work.garden, &each).await,
            json!({ "rollup": { "list": [{ "number": 2.0 }, { "number": 3.5 }] } })
        );

        let formula = async |title: &str, expression: &str| {
            let config = json!({ "formula": { "expression": expression } });
            add(&server, source, json!({ "name": title, "type": "formula", "config": config })).await
        };
        let longest = r#"prop("할 일").sort(-current.prop("시간")).first()"#;
        let longest = formula("가장 긴 일", longest).await;
        let text = r#"if(prop("걸린 시간") > 5.6, "크다", prop("이름") + " " + prop("가장 긴 일").prop("이름"))"#;
        let text = formula("설명", text).await;
        // Names may change, so the ids are kept.
        assert!(text["config"]["formula"]["expression"].as_str().unwrap().contains(name(&total)));
        assert_eq!(
            value(&server, &work.garden, &longest).await,
            json!({ "formula": { "page": work.dig } })
        );
        assert_eq!(
            value(&server, &work.garden, &text).await,
            json!({ "formula": { "text": "마당 파기" } })
        );
        assert_eq!(value(&server, &work.house, &text).await, json!({ "formula": { "text": "크다" } }));
        // Tasks read their project, which reads its tasks.
        let part = json!({ "formula": { "expression": r#"round(prop("시간") / prop("프로젝트").first().prop("걸린 시간"), 2)"# } });
        let part = add(&server, &work.tasks.1, json!({ "name": "몫", "type": "formula", "config": part })).await;
        assert_eq!(value(&server, &work.dig, &part).await, json!({ "formula": { "number": 0.64 } }));

        // Views filter, sort, group and calculate by them.
        let above = json!({ "conditions": [{ "propertyId": total["id"], "operator": ">", "value": 5.8 }] });
        assert_eq!(titles(&server, source, json!({ "filter": above })).await, ["집"]);
        let contains = json!({ "conditions": [{ "propertyId": text["id"], "operator": "contains", "value": "파기" }] });
        assert_eq!(titles(&server, source, json!({ "filter": contains })).await, ["마당"]);
        assert_eq!(
            titles(
                &server,
                source,
                json!({ "sorts": [{ "propertyId": total["id"], "direction": "asc" }] })
            )
            .await,
            ["마당", "집"]
        );
        assert_eq!(
            titles(
                &server,
                source,
                json!({ "sorts": [{ "propertyId": total["id"], "direction": "desc" }] })
            )
            .await,
            ["집", "마당"]
        );
        let query = json!({ "group": { "propertyId": text["id"] }, "calculations": [{ "propertyId": total["id"], "function": "sum" }] });
        let found = post(&server, &format!("/sources/{source}/query"), query).await;
        assert_eq!(
            (&found["calculations"][0]["value"], &found["groups"][0]["key"]),
            (&json!(11.5), &json!("마당 파기"))
        );
        let row = &found["groups"][0]["items"][0]["values"];
        assert_eq!(row[name(&total)], json!({ "rollup": { "number": 5.5 } }));

        // Changes do not have what is worked out, because it changes without them.
        let changes = read(&server, "/changes").await;
        assert_eq!(changes["values"][&work.garden].get(name(&total)), None);

        // Nothing reads itself, however long the way is.
        let circle = json!({ "config": { "formula": { "expression": r#"prop("할 일").map(current.prop("몫")).sum()"# } } });
        let path = format!("/properties/{}", name(&longest));
        change(&server, Method::PATCH, &path, circle).await;
        let circle = json!({ "config": { "rollup": { "relationId": work.mirror["id"], "propertyId": part["id"], "function": "sum" } } });
        let refusal = refusal(&server, Method::PATCH, &format!("/properties/{}", name(&total)), circle).await;
        assert_eq!(refusal, refused(400, "MEMO_FORMULA_INVALID"));
        server.stop().await;
    }

    #[tokio::test]
    async fn checks_formulas_before_they_are_stored() {
        let server = start("memo_formula_check").await;
        let work = work(&server).await;
        let check = async |expression: &str| {
            let draft = json!({ "sourceId": work.tasks.1, "expression": expression, "pageId": work.dig });
            post(&server, "/formulas/check", draft).await
        };
        let fine = check(r#"prop("프로젝트").map(current.prop("이름")).join() + prop("시간")"#).await;
        assert_eq!(
            (&fine["error"], &fine["result"], &fine["value"]),
            (&Value::Null, &json!({ "type": "text" }), &json!({ "text": "마당3.5" }))
        );
        let wrong = check(r#"prop("시간") + prop("없는 것")"#).await;
        assert_eq!(
            wrong["error"],
            json!({ "message": "없는 것 이라는 속성이 없습니다", "position": 18 })
        );
        assert_eq!(wrong["value"], Value::Null);
        let formula =
            |expression: &str| json!({ "name": "수식", "type": "formula", "config": { "formula": { "expression": expression } } });
        let path = format!("/sources/{}/properties", work.tasks.1);
        for (body, expected) in [
            (formula("1 +"), refused(400, "MEMO_FORMULA_INVALID")),
            (formula("prop(\"수식\")"), refused(400, "MEMO_FORMULA_INVALID")),
            (json!({ "name": "수식", "type": "formula" }), refused(400, "MEMO_PROPERTY_CONFIG")),
            (
                json!({ "name": "관계", "type": "relation", "config": { "relation": { "sourceId": id() } } }),
                refused(404, "MEMO_SOURCE_NOT_FOUND"),
            ),
        ] {
            assert_eq!(refusal(&server, Method::POST, &path, body).await, expected);
        }
        let written = add(&server, &work.tasks.1, formula("prop(\"시간\") * 2")).await;
        let body = json!({ "values": { name(&written): { "formula": { "number": 1 } } } });
        let refusal = refusal(&server, Method::PATCH, &format!("/pages/{}/values", work.dig), body).await;
        assert_eq!(refusal, refused(400, "MEMO_VALUE_INVALID"));

        // Visitors see what a formula comes to, and only those rows of a relation that are public.
        change(
            &server,
            Method::PUT,
            &format!("/pages/{}/publication", work.tasks.0),
            json!({ "slug": "tasks" }),
        )
        .await;
        let view = read(&server, &format!("/databases/{}", work.tasks.0)).await["views"][0]["id"].clone();
        let shown = [&written, &work.project].map(|property| json!({ "propertyId": property["id"], "isVisible": true }));
        let path = format!("/views/{}", view.as_str().unwrap());
        change(&server, Method::PATCH, &path, json!({ "config": { "properties": shown } })).await;
        let query = format!("/public/tasks/query/{}", view.as_str().unwrap());
        let found = send(
            &server,
            Method::POST,
            Actor::Nobody,
            &query,
            &json!({ "sorts": [{ "propertyId": written["id"], "direction": "desc" }] }),
        )
        .await;
        let rows = &found.body["data"]["items"];
        assert_eq!(
            (&rows[0]["title"], &rows[0]["values"][name(&written)]),
            (&json!("칠하기"), &json!({ "formula": { "number": 12.0 } }))
        );
        assert_eq!(rows[0]["values"][name(&work.project)], json!({ "relation": [] }));
        assert_eq!(rows[0].get("related"), None);
        server.stop().await;
    }
}
