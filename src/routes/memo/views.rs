use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{patch, post, put},
};
use uuid::Uuid;

use super::{limit, pages::NewCopy};
use crate::{
    AppState,
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson},
    memo::{Memo, NewView, RowQuery, RowsFound, View, ViewChange, ViewChanges, ViewPreference},
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let asking = Router::new()
        .route("/sources/{id}/query", post(rows))
        .route("/views/{id}/duplicate", post(duplicate_view))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/views", post(add_view))
        .route("/views/{id}", patch(change_view).delete(delete_view))
        .route("/views/{id}/preference", put(prefer).delete(forget_preference))
        .merge(asking)
}

pub async fn rows(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(query): ValidJson<RowQuery>,
) -> Result<Success<RowsFound>> {
    memo.rows(&user.id, id, query).await.map(Success)
}

pub async fn add_view(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewView>,
) -> Result<(StatusCode, Success<View>)> {
    let view = changed_view(&memo, &user.id, ViewChange::Add(new)).await?;
    Ok((StatusCode::CREATED, view))
}

pub async fn change_view(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<ViewChanges>,
) -> Result<Success<View>> {
    changed_view(&memo, &user.id, ViewChange::Change(id, changes)).await
}

pub async fn duplicate_view(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(copy): ValidJson<NewCopy>,
) -> Result<(StatusCode, Success<View>)> {
    let view = changed_view(&memo, &user.id, ViewChange::Duplicate(id, copy.id)).await?;
    Ok((StatusCode::CREATED, view))
}

pub async fn delete_view(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.change_view(&user.id, ViewChange::Delete(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What the user has chosen only for themselves.
pub async fn prefer(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(preference): ValidJson<ViewPreference>,
) -> Result<Success<View>> {
    changed_view(&memo, &user.id, ViewChange::Prefer(id, Some(preference))).await
}

pub async fn forget_preference(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<View>> {
    changed_view(&memo, &user.id, ViewChange::Prefer(id, None)).await
}

async fn changed_view(memo: &Memo, user_id: &str, change: ViewChange) -> Result<Success<View>> {
    let view = memo.change_view(user_id, change).await?;
    view.map(Success).ok_or(AppError::MemoViewNotFound)
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, change, create_database, name},
            tests::{create, id, mutate, post, read, refusal, refused, start},
        },
        testing::{Actor, TestServer},
    };

    async fn query(server: &TestServer, source: &str, query: Value) -> Value {
        post(server, &format!("/sources/{source}/query"), query).await
    }

    fn titles(rows: &Value) -> Vec<&str> {
        rows.as_array().unwrap().iter().map(|row| row["title"].as_str().unwrap()).collect()
    }

    /// Finds rows with one condition for a property.
    async fn find(server: &TestServer, source: &str, property: &Value, operator: &str, value: Value) -> Vec<String> {
        let mut condition = json!({ "propertyId": property["id"], "operator": operator });
        if !value.is_null() {
            condition["value"] = value;
        }
        let found = query(server, source, json!({ "filter": { "conditions": [condition] } })).await;
        titles(&found["items"]).into_iter().map(str::to_owned).collect()
    }

    /// Books with a value of every kind that can be asked for.
    struct Books {
        source: String,
        database: String,
        status: Value,
        tags: Value,
        price: Value,
        day: Value,
        note: Value,
        done: Value,
    }

    async fn books(server: &TestServer) -> Books {
        let (database, source) = create_database(server, "책").await;
        let status = add(server, &source, json!({ "name": "상태", "type": "status", "config": {} })).await;
        let options = json!([{ "name": "소설" }, { "name": "한국" }, { "name": "시" }]);
        let tags = add(
            server,
            &source,
            json!({ "name": "갈래", "type": "multi_select", "options": options }),
        )
        .await;
        let price = add(server, &source, json!({ "name": "값", "type": "number" })).await;
        let day = add(server, &source, json!({ "name": "날짜", "type": "date" })).await;
        let note = add(server, &source, json!({ "name": "한마디", "type": "text" })).await;
        let done = add(server, &source, json!({ "name": "읽음", "type": "checkbox" })).await;
        let status_of = |place: usize| json!({ "status": status["options"][place]["id"] });
        let tag = |place: usize| tags["options"][place]["id"].clone();
        let rows = [
            json!({ "title": "가", "values": {
                name(&status): status_of(0), name(&tags): { "multi_select": [tag(0), tag(1)] }, name(&price): { "number": 12000.0 },
                name(&day): { "date": { "from": "2027-02-03" } }, name(&note): { "text": "Apple 이야기" },
            } }),
            json!({ "title": "나", "values": {
                name(&status): status_of(2), name(&tags): { "multi_select": [tag(2)] }, name(&price): { "number": 8000.0 },
                // It is the 4th already in Seoul.
                name(&day): { "date": { "from": "2027-02-03T15:30:00Z", "timeZone": "Asia/Seoul" } }, name(&done): { "checkbox": true },
            } }),
            json!({ "title": "다", "values": {
                name(&status): status_of(2), name(&tags): { "multi_select": [tag(0)] }, name(&price): { "number": 20000.0 },
                name(&day): { "date": { "from": "2027-01-30", "to": "2027-02-10" } }, name(&note): { "text": "apple 100%" },
            } }),
            json!({ "title": "라", "values": { name(&status): null } }),
        ];
        for mut row in rows {
            row["sourceId"] = json!(source);
            create(server, row).await;
        }
        Books {
            source,
            database,
            status,
            tags,
            price,
            day,
            note,
            done,
        }
    }

    #[tokio::test]
    async fn finds_rows_by_what_they_have() {
        let server = start("memo_view_filter").await;
        let books = books(&server).await;
        let Books {
            source,
            status,
            tags,
            price,
            day,
            note,
            done,
            ..
        } = &books;
        let status_id = |place: usize| status["options"][place]["id"].clone();
        let tag = |place: usize| tags["options"][place]["id"].clone();
        for (property, operator, value, expected) in [
            (note, "contains", json!("APPLE"), vec!["가", "다"]),
            (note, "contains", json!("100%"), vec!["다"]),
            (note, "starts_with", json!("apple 이"), vec!["가"]),
            (note, "not_contains", json!("100"), vec!["가", "나", "라"]),
            (note, "empty", Value::Null, vec!["나", "라"]),
            (price, ">", json!(8000), vec!["가", "다"]),
            (price, "<=", json!(12000), vec!["가", "나"]),
            (price, "!=", json!(8000), vec!["가", "다", "라"]),
            (price, "empty", Value::Null, vec!["라"]),
            (status, "any_of", json!([status_id(0)]), vec!["가"]),
            (status, "none_of", json!([status_id(0)]), vec!["나", "다", "라"]),
            (status, "group_any_of", json!(["complete"]), vec!["나", "다"]),
            (status, "group_none_of", json!(["complete"]), vec!["가", "라"]),
            (tags, "any_of", json!([tag(0)]), vec!["가", "다"]),
            (tags, "all_of", json!([tag(0), tag(1)]), vec!["가"]),
            (tags, "not_empty", Value::Null, vec!["가", "나", "다"]),
            (done, "is", json!(true), vec!["나"]),
            (done, "is", json!(false), vec!["가", "다", "라"]),
            (day, "is", json!("2027-02-03"), vec!["가"]),
            (day, "is", json!("2027-02-04"), vec!["나"]),
            (day, "before", json!("2027-02-03"), vec!["다"]),
            (day, "on_or_after", json!("2027-02-03"), vec!["가", "나"]),
            (day, "empty", Value::Null, vec!["라"]),
        ] {
            assert_eq!(
                find(&server, source, property, operator, value.clone()).await,
                expected,
                "{operator} {value}"
            );
        }

        // A calendar shows everything that goes on in a week.
        let february = json!(["2027-02-07", "2027-02-13"]);
        let condition = json!({ "propertyId": day["id"], "operator": "between", "side": "any", "value": february });
        let found = query(&server, source, json!({ "filter": { "conditions": [condition] } })).await;
        assert_eq!(titles(&found["items"]), ["다"]);

        let invalid = refused(400, "MEMO_FILTER_INVALID");
        for (property, operator, value) in [
            (price, "contains", json!("12")),
            (status, "any_of", json!([])),
            (day, "is", json!("내일")),
            (&json!({ "id": id() }), "is", json!(true)),
        ] {
            let filter = json!({ "conditions": [{ "propertyId": property["id"], "operator": operator, "value": value }] });
            let path = format!("/sources/{source}/query");
            assert_eq!(refusal(&server, Method::POST, &path, json!({ "filter": filter })).await, invalid);
        }
        // Pages outside of a database have no properties.
        let filter = json!({ "conditions": [{ "propertyId": done["id"], "operator": "is", "value": true }] });
        assert_eq!(
            refusal(&server, Method::POST, "/pages/query", json!({ "filter": filter })).await.0,
            400
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn sorts_rows_and_gives_them_in_parts() {
        let server = start("memo_view_sort").await;
        let books = books(&server).await;
        let Books {
            source, price, note, done, ..
        } = &books;
        let either = json!({ "match": "any", "conditions": [
            { "propertyId": done["id"], "operator": "is", "value": true },
            { "match": "all", "conditions": [
                { "propertyId": price["id"], "operator": ">=", "value": 12000 },
                { "propertyId": note["id"], "operator": "contains", "value": "이야기" },
            ] },
        ] });
        let sorts = json!([{ "propertyId": price["id"], "direction": "desc" }]);
        let found = query(
            &server,
            source,
            json!({ "filter": either, "sorts": sorts, "properties": [price["id"]] }),
        )
        .await;
        assert_eq!(titles(&found["items"]), ["가", "나"]);
        assert_eq!(found["items"][0]["values"], json!({ name(price): { "number": 12000.0 } }));

        // Rows without a value come last in both directions.
        for (direction, expected) in [("asc", ["나", "가", "다", "라"]), ("desc", ["다", "가", "나", "라"])] {
            let sorts = json!([{ "propertyId": price["id"], "direction": direction }]);
            assert_eq!(titles(&query(&server, source, json!({ "sorts": sorts })).await["items"]), expected);
        }
        let by_title = json!([{ "field": "title", "direction": "desc" }]);
        let first = query(&server, source, json!({ "sorts": by_title, "limit": 3 })).await;
        assert_eq!(titles(&first["items"]), ["라", "다", "나"]);
        let rest = query(
            &server,
            source,
            json!({ "sorts": by_title, "limit": 3, "cursor": first["nextCursor"] }),
        )
        .await;
        assert_eq!((titles(&rest["items"]), &rest["nextCursor"]), (vec!["가"], &Value::Null));
        let found = query(&server, source, json!({ "text": "apple 소설" })).await;
        assert_eq!(titles(&found["items"]), ["가", "다"]);
        assert_eq!(query(&server, source, json!({ "text": "apple 없는말" })).await["items"], json!([]));
        assert_eq!(titles(&query(&server, source, json!({ "text": "한국" })).await["items"]), ["가"]);

        server.stop().await;
    }

    #[tokio::test]
    async fn puts_rows_into_groups() {
        let server = start("memo_view_group").await;
        let books = books(&server).await;
        let Books {
            source,
            status,
            tags,
            price,
            day,
            done,
            ..
        } = &books;
        let keys = |found: &Value| {
            let groups = found["groups"].as_array().unwrap().iter();
            groups
                .map(|group| (group["key"].clone(), group["count"].as_u64().unwrap()))
                .collect::<Vec<_>>()
        };
        let option = |property: &Value, place: usize| property["options"][place]["id"].clone();

        let calculations = json!([
            { "propertyId": price["id"], "function": "sum" },
            { "propertyId": price["id"], "function": "median" },
            { "propertyId": done["id"], "function": "percent_checked" },
            { "propertyId": status["id"], "function": "count_per_group" },
            { "propertyId": day["id"], "function": "date_range" },
        ]);
        let found = query(
            &server,
            source,
            json!({ "group": { "propertyId": status["id"] }, "calculations": calculations }),
        )
        .await;
        assert_eq!(keys(&found), [(option(status, 0), 1), (option(status, 2), 2), (Value::Null, 1)]);
        assert_eq!(found["count"], 4);
        let results = |of: &Value| {
            of["calculations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|one| one["value"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            results(&found),
            [
                json!(40000.0),
                json!(12000.0),
                json!(0.25),
                json!({ "todo": 1, "complete": 2 }),
                json!(11)
            ]
        );
        assert_eq!(results(&found["groups"][1])[0], 28000.0);
        assert_eq!(results(&found["groups"][2])[0], Value::Null);
        assert_eq!(titles(&found["groups"][1]["items"]), ["나", "다"]);
        assert_eq!(found["items"], json!([]));

        // A row with two options is in two groups.
        let by_tag = json!({ "propertyId": tags["id"] });
        let found = query(&server, source, json!({ "group": by_tag, "limit": 1 })).await;
        assert_eq!(
            keys(&found),
            [(option(tags, 0), 2), (option(tags, 1), 1), (option(tags, 2), 1), (Value::Null, 1)]
        );
        let group = &found["groups"][0];
        assert_eq!((titles(&group["items"]), &group["nextCursor"]), (vec!["가"], &json!("1")));
        let more = json!({ "group": by_tag, "groupKeys": [group["key"]], "cursor": group["nextCursor"] });
        assert_eq!(titles(&query(&server, source, more).await["items"]), ["다"]);

        for (group, expected) in [
            (
                json!({ "propertyId": status["id"], "by": "status_group" }),
                vec![(json!("todo"), 1), (json!("complete"), 2), (Value::Null, 1)],
            ),
            (
                json!({ "propertyId": price["id"], "size": 10000 }),
                vec![(json!(0.0), 1), (json!(10000.0), 1), (json!(20000.0), 1), (Value::Null, 1)],
            ),
            (
                json!({ "propertyId": day["id"], "by": "month" }),
                vec![(json!("2027-01-01"), 1), (json!("2027-02-01"), 2), (Value::Null, 1)],
            ),
            (
                json!({ "propertyId": day["id"], "direction": "desc" }),
                vec![
                    (json!("2027-02-04"), 1),
                    (json!("2027-02-03"), 1),
                    (json!("2027-01-30"), 1),
                    (Value::Null, 1),
                ],
            ),
            (json!({ "propertyId": done["id"] }), vec![(json!(false), 3), (json!(true), 1)]),
        ] {
            assert_eq!(keys(&query(&server, source, json!({ "group": group })).await), expected, "{group}");
        }

        let lanes = json!({ "group": { "propertyId": status["id"] }, "subgroup": { "propertyId": done["id"] } });
        let found = query(&server, source, lanes).await;
        let inner = &found["groups"][1];
        assert_eq!(
            (keys(inner), &inner["items"]),
            (vec![(json!(false), 1), (json!(true), 1)], &json!([]))
        );
        assert_eq!(titles(&inner["groups"][1]["items"]), ["나"]);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_views_of_a_database() {
        let server = start("memo_view_keep").await;
        let books = books(&server).await;
        let Books {
            source,
            database,
            price,
            done,
            ..
        } = &books;
        let views = async || read(&server, &format!("/databases/{database}")).await["views"].clone();
        let first = views().await[0].clone();
        assert_eq!((&first["type"], &first["sourceId"]), (&json!("table"), &json!(source)));
        let path = format!("/views/{}", name(&first));
        assert_eq!(
            refusal(&server, Method::DELETE, &path, json!({})).await,
            refused(409, "MEMO_LAST_VIEW")
        );

        let unread = json!({ "match": "all", "conditions": [{ "propertyId": done["id"], "operator": "is", "value": false }] });
        let config = json!({
            "filter": unread,
            "sorts": [{ "propertyId": price["id"], "direction": "desc" }],
            "properties": [{ "propertyId": price["id"], "isVisible": true, "width": 120 }],
            "card": { "picture": "cover", "size": "large", "isFitted": false, "hasColoredColumns": true },
        });
        let new = json!({ "id": id(), "pageId": database, "sourceId": source, "type": "gallery", "name": "안 읽음", "config": config });
        let view = post(&server, "/views", new.clone()).await;
        assert_eq!((&view["config"], &view["revision"]), (&config, &json!(1)));
        // The same request again does not make another one.
        assert_eq!(post(&server, "/views", new).await["id"], view["id"]);
        assert_eq!(views().await.as_array().unwrap().len(), 2);
        let of_view = json!({ "viewId": view["id"] });
        assert_eq!(titles(&query(&server, source, of_view.clone()).await["items"]), ["다", "가", "라"]);

        // What a user has chosen for themselves takes the place of it.
        let path = format!("/views/{}", name(&view));
        let own = json!({ "sorts": [{ "field": "title" }] });
        let preferred = change(&server, Method::PUT, &format!("{path}/preference"), own.clone()).await;
        assert_eq!(
            preferred["preference"],
            json!({ "sorts": [{ "field": "title", "direction": "asc" }] })
        );
        assert_eq!(titles(&query(&server, source, of_view.clone()).await["items"]), ["가", "다", "라"]);
        let forgotten = change(&server, Method::DELETE, &format!("{path}/preference"), json!({})).await;
        assert_eq!(forgotten["preference"], Value::Null);

        let invalid = json!({ "conditions": [{ "propertyId": price["id"], "operator": "is", "value": "비쌈" }] });
        let refusal_of_filter = refusal(&server, Method::PATCH, &path, json!({ "config": { "filter": invalid } })).await;
        assert_eq!(refusal_of_filter, refused(400, "MEMO_FILTER_INVALID"));

        // Devices send the same while they are offline, and learn about views as about everything else.
        let renamed = json!([
            { "id": id(), "type": "view.update", "viewId": view["id"], "changes": { "name": "읽을 것" } },
            { "id": id(), "type": "preference.set", "viewId": view["id"], "preference": own },
        ]);
        for result in mutate(&server, renamed).await["results"].as_array().unwrap() {
            assert_eq!(result["status"], "applied", "{result}");
        }
        let changes = read(&server, "/changes").await;
        let known = changes["views"]
            .as_array()
            .unwrap()
            .iter()
            .find(|known| known["id"] == view["id"])
            .unwrap()
            .clone();
        assert_eq!((&known["name"], &known["revision"]), (&json!("읽을 것"), &json!(2)));
        assert!(known["preference"].is_object());

        // A condition goes with its property.
        change(&server, Method::DELETE, &format!("/properties/{}", name(done)), json!({})).await;
        let left = views().await[1]["config"].clone();
        assert_eq!(left["filter"], json!({ "match": "all", "conditions": [] }));
        assert_eq!(left["sorts"], config["sorts"]);

        let copy = post(&server, &format!("{path}/duplicate"), json!({})).await;
        assert_eq!(copy["config"], left);
        assert_eq!(change(&server, Method::DELETE, &path, json!({})).await, Value::Null);
        let deleted = read(&server, "/changes").await["deleted"].clone();
        assert_eq!(deleted, json!([{ "entity": "view", "id": view["id"] }]));

        // The copy of a database has views of its own, for its own properties.
        let twin = post(&server, &format!("/pages/{database}/duplicate"), json!({})).await;
        let twin = read(&server, &format!("/databases/{}", name(&twin))).await;
        let twin_view = &twin["views"][1];
        assert_eq!(twin_view["sourceId"], twin["sources"][0]["id"]);
        let twin_price = twin["sources"][0]["properties"]
            .as_array()
            .unwrap()
            .iter()
            .find(|property| property["name"] == "값")
            .unwrap();
        assert_eq!(twin_view["config"]["sorts"][0]["propertyId"], twin_price["id"]);

        // Locked databases keep their views, but not what a user prefers.
        change(&server, Method::PATCH, &format!("/pages/{database}"), json!({ "isReadOnly": true })).await;
        let copy_path = format!("/views/{}", name(&copy));
        let locked = refusal(&server, Method::PATCH, &copy_path, json!({ "name": "x" })).await;
        assert_eq!(locked, refused(409, "MEMO_PAGE_READ_ONLY"));
        change(&server, Method::PUT, &format!("{copy_path}/preference"), json!({})).await;
        let stranger = server.request(Method::DELETE, Actor::Admin, &format!("/api/memo{copy_path}")).await;
        assert_eq!(stranger.status, 404);
        server.stop().await;
    }

    #[tokio::test]
    async fn adds_up_what_charts_show() {
        let server = start("memo_view_chart").await;
        let books = books(&server).await;
        let Books {
            source,
            database,
            status,
            price,
            ..
        } = &books;
        let chart = json!({ "type": "bar", "value": { "propertyId": price["id"], "function": "sum" }, "groupLabel": "상태" });
        let config = json!({ "group": { "propertyId": status["id"] }, "chart": chart });
        let new = json!({ "pageId": database, "sourceId": source, "type": "chart", "config": config });
        let view = post(&server, "/views", new).await;
        assert_eq!(view["config"]["chart"]["value"], chart["value"]);
        let found = query(&server, source, json!({ "viewId": view["id"], "limit": 0 })).await;
        assert_eq!((&found["count"], &found["items"]), (&json!(4), &json!([])));
        let bars = found["groups"].as_array().unwrap().iter();
        let bars: Vec<_> = bars
            .map(|bar| {
                assert_eq!(bar["items"], json!([]), "charts need no rows");
                (bar["count"].as_u64().unwrap(), bar["calculations"][0]["value"].clone())
            })
            .collect();
        assert_eq!(bars, [(1, json!(12000.0)), (2, json!(28000.0)), (1, Value::Null)]);

        // A single number needs no groups.
        let number = query(&server, source, json!({ "limit": 0 })).await;
        assert_eq!((&number["count"], &number["nextCursor"]), (&json!(4), &Value::Null));
        let lines = json!({ "chart": { "lines": vec![json!({ "value": 1.0 }); 11] } });
        let many = refusal(
            &server,
            Method::PATCH,
            &format!("/views/{}", name(&view)),
            json!({ "config": lines }),
        )
        .await;
        assert_eq!(many.0, 400);
        server.stop().await;
    }

    #[tokio::test]
    async fn puts_views_together_on_a_dashboard() {
        let server = start("memo_view_dashboard").await;
        let books = books(&server).await;
        let Books {
            source, database, done, ..
        } = &books;
        let views = async |database: &str| {
            let views = read(&server, &format!("/databases/{database}")).await["views"].clone();
            views.as_array().unwrap().clone()
        };
        let dashboard = post(
            &server,
            "/views",
            json!({ "pageId": database, "type": "dashboard", "name": "한눈에" }),
        )
        .await;
        assert_eq!((&dashboard["sourceId"], &dashboard["type"]), (&Value::Null, &json!("dashboard")));
        for body in [
            json!({ "pageId": database, "type": "dashboard", "sourceId": source }),
            json!({ "pageId": database, "type": "table" }),
            json!({ "pageId": database, "type": "dashboard", "blockId": dashboard["id"] }),
        ] {
            assert_eq!(refusal(&server, Method::POST, "/views", body).await.0, 400);
        }
        let widget = json!({ "pageId": database, "sourceId": source, "type": "list", "blockId": dashboard["id"] });
        let widget = post(&server, "/views", widget).await;
        let read_ones = json!({ "conditions": [{ "propertyId": done["id"], "operator": "is", "value": true }] });
        let config = json!({ "dashboard": {
            "rows": [{ "height": "small", "widgets": [{ "viewId": widget["id"], "width": 6 }] }],
            "filters": [{ "sourceId": source, "filter": read_ones }],
        } });
        let path = format!("/views/{}", name(&dashboard));
        let dashboard = change(&server, Method::PATCH, &path, json!({ "config": config })).await;
        assert_eq!(dashboard["config"]["dashboard"]["rows"], config["dashboard"]["rows"]);
        assert_eq!(refusal(&server, Method::PATCH, &path, json!({ "type": "table" })).await.0, 400);
        let shared = json!({ "viewId": widget["id"], "also": read_ones });
        assert_eq!(titles(&query(&server, source, shared).await["items"]), ["나"]);

        // Copies have views of their own on them.
        let own = |views: &[Value], of: &Value| -> Vec<Value> {
            let widgets = views.iter().filter(|view| view["blockId"] == of["id"]);
            widgets.map(|view| view["id"].clone()).collect()
        };
        let named = |dashboard: &Value| vec![dashboard["config"]["dashboard"]["rows"][0]["widgets"][0]["viewId"].clone()];
        let copy = post(&server, &format!("{path}/duplicate"), json!({})).await;
        let all = views(database).await;
        assert_eq!(own(&all, &copy), named(&copy));
        assert_ne!(named(&copy), named(&dashboard));
        let twin = post(&server, &format!("/pages/{database}/duplicate"), json!({})).await;
        let twin = read(&server, &format!("/databases/{}", name(&twin))).await;
        let copied = twin["views"].as_array().unwrap();
        let of_twin = copied.iter().find(|view| view["type"] == "dashboard").unwrap();
        assert_eq!(own(copied, of_twin), named(of_twin));
        let condition = &of_twin["config"]["dashboard"]["filters"][0];
        assert_eq!(condition["sourceId"], twin["sources"][0]["id"]);
        assert_ne!(
            condition["filter"]["conditions"][0]["propertyId"], done["id"],
            "it has properties of its own"
        );

        // What is on it goes with it.
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(own(&views(database).await, &dashboard), [Value::Null; 0]);
        change(&server, Method::DELETE, &format!("/views/{}", name(&copy)), json!({})).await;
        let table = all.iter().find(|view| view["type"] == "table").unwrap();
        let last = refusal(&server, Method::DELETE, &format!("/views/{}", name(table)), json!({})).await;
        assert_eq!(last, refused(409, "MEMO_LAST_VIEW"));
        server.stop().await;
    }

    #[tokio::test]
    async fn always_shows_a_source_that_is_left() {
        let server = start("memo_view_source").await;
        let (first, inbox) = create_database(&server, "받은 것").await;
        let (second, _) = create_database(&server, "일").await;
        let other = post(&server, &format!("/databases/{first}/sources"), json!({ "title": "둘째" })).await;
        let views = async |database: &str| read(&server, &format!("/databases/{database}")).await["views"].clone();
        let shown = views(&first).await;
        assert_eq!((&shown[0]["sourceId"], &shown[1]["sourceId"]), (&json!(inbox), &other["id"]));
        change(&server, Method::DELETE, &format!("/views/{}", name(&shown[1])), json!({})).await;
        // Nothing is left to show the other source with, so it gets a view again.
        post(&server, &format!("/sources/{inbox}/move"), json!({ "databaseId": second })).await;
        assert!(
            views(&first)
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|view| view["sourceId"] == other["id"])
        );
        assert!(
            views(&second)
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|view| view["sourceId"] == json!(inbox))
        );

        // A view in the text of a page belongs to a block of it.
        let note = create(&server, json!({ "title": "메모" })).await;
        let linked = json!({ "pageId": note, "sourceId": inbox, "type": "list" });
        assert_eq!(
            refusal(&server, Method::POST, "/views", linked.clone()).await,
            refused(409, "MEMO_NO_DATABASE")
        );
        let mut linked = linked;
        linked["blockId"] = json!("block-1");
        let linked = post(&server, "/views", linked).await;
        assert_eq!(linked["blockId"], "block-1");
        change(&server, Method::DELETE, &format!("/views/{}", name(&linked)), json!({})).await;
        server.stop().await;
    }
}
