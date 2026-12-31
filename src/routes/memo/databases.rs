use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{get, patch, post, put},
};
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use super::{limit, pages::NewCopy};
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    memo::{
        Conversion, Database, Memo, NewOption, NewProperty, NewSource, NewType, OptionChanges, PropertyChanges, Row, RowChanges, Source,
        SourceChanges, SourceMove, StructureChange, ValueChanges,
    },
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/databases/{id}/sources", post(add_source))
        .route("/sources/{id}/move", post(move_source))
        .route("/sources/{id}/restore", post(restore_source))
        .route("/sources/{id}/properties", post(add_property))
        .route("/sources/{id}/values", patch(change_rows))
        .route("/properties/{id}/restore", post(restore_property))
        .route("/properties/{id}/duplicate", post(duplicate_property))
        .route("/properties/{id}/type", put(convert_property).post(try_conversion))
        .route("/properties/{id}/options", post(add_option))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/databases/{id}", get(show))
        .route("/sources/{id}", patch(change_source).delete(trash_source))
        .route("/properties/{id}", patch(change_property).delete(delete_property))
        .route("/options/{id}", patch(change_option).delete(delete_option))
        .route("/pages/{id}/values", patch(change_values))
        .merge(changing)
}

#[derive(Deserialize, Validate)]
pub struct NewValues {
    #[garde(length(min = 1, max = 200))]
    values: ValueChanges,
}

pub async fn show(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Database>> {
    memo.database(&user.id, id).await.map(Success)
}

/// Each of these answers with the whole source, because clients keep it as one.
pub async fn add_source(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewSource>,
) -> Result<(StatusCode, Success<Source>)> {
    let source = memo.restructure(&user.id, StructureChange::AddSource(id, new)).await?;
    Ok((StatusCode::CREATED, Success(source)))
}

pub async fn change_source(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<SourceChanges>,
) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::ChangeSource(id, changes))
        .await
        .map(Success)
}

pub async fn move_source(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(destination): ValidJson<SourceMove>,
) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::MoveSource(id, destination))
        .await
        .map(Success)
}

pub async fn trash_source(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::TrashSource(id)).await.map(Success)
}

pub async fn restore_source(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::RestoreSource(id)).await.map(Success)
}

pub async fn add_property(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewProperty>,
) -> Result<(StatusCode, Success<Source>)> {
    let source = memo.restructure(&user.id, StructureChange::AddProperty(id, new)).await?;
    Ok((StatusCode::CREATED, Success(source)))
}

pub async fn change_property(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<PropertyChanges>,
) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::ChangeProperty(id, changes))
        .await
        .map(Success)
}

pub async fn convert_property(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewType>,
) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::ConvertProperty(id, new))
        .await
        .map(Success)
}

/// Tells what would become of the values, so that clients can ask before they get lost.
pub async fn try_conversion(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewType>,
) -> Result<Success<Conversion>> {
    memo.try_conversion(&user.id, id, new).await.map(Success)
}

pub async fn delete_property(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::DeleteProperty(id)).await.map(Success)
}

pub async fn restore_property(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::RestoreProperty(id)).await.map(Success)
}

pub async fn duplicate_property(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(copy): ValidJson<NewCopy>,
) -> Result<(StatusCode, Success<Source>)> {
    let source = memo.restructure(&user.id, StructureChange::DuplicateProperty(id, copy.id)).await?;
    Ok((StatusCode::CREATED, Success(source)))
}

pub async fn add_option(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(new): ValidJson<NewOption>,
) -> Result<(StatusCode, Success<Source>)> {
    let source = memo.restructure(&user.id, StructureChange::AddOption(id, new)).await?;
    Ok((StatusCode::CREATED, Success(source)))
}

pub async fn change_option(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<OptionChanges>,
) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::ChangeOption(id, changes))
        .await
        .map(Success)
}

pub async fn delete_option(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Source>> {
    memo.restructure(&user.id, StructureChange::DeleteOption(id)).await.map(Success)
}

pub async fn change_rows(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<RowChanges>,
) -> Result<Success<Vec<Row>>> {
    memo.change_rows(&user.id, id, changes).await.map(Success)
}

pub async fn change_values(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(NewValues { values }): ValidJson<NewValues>,
) -> Result<Success<Row>> {
    memo.change_values(&user.id, page_id, values).await.map(Success)
}

#[cfg(test)]
pub mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::tests::{create, id, mutate, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    pub async fn change(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let answer = send(server, method, Actor::User, path, &body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    /// Makes a database, and names its first source.
    pub async fn create_database(server: &TestServer, title: &str) -> (String, String) {
        let database = create(server, json!({ "kind": "database", "title": title })).await;
        let source = read(server, &format!("/databases/{database}")).await["sources"][0]["id"].clone();
        (database, source.as_str().unwrap().to_owned())
    }

    /// Adds a property, and names it.
    pub async fn add(server: &TestServer, source: &str, property: Value) -> Value {
        let name = property["name"].clone();
        let source = post(server, &format!("/sources/{source}/properties"), property).await;
        find(&source, &name)
    }

    pub fn find(source: &Value, name: &Value) -> Value {
        let properties = source["properties"].as_array().unwrap();
        properties.iter().find(|property| property["name"] == *name).unwrap().clone()
    }

    pub fn name(value: &Value) -> &str {
        value["id"].as_str().unwrap()
    }

    async fn write(server: &TestServer, page: &str, values: Value) -> Value {
        change(server, Method::PATCH, &format!("/pages/{page}/values"), json!({ "values": values })).await["values"].clone()
    }

    #[tokio::test]
    async fn keeps_rows_with_values_of_every_type() {
        let server = start("memo_database").await;
        let (database, source) = create_database(&server, "할 일").await;
        let status = add(&server, &source, json!({ "name": "상태", "type": "status" })).await;
        let options = status["options"].as_array().unwrap();
        assert_eq!(options.len(), 3);
        assert_eq!(options[0]["group"], "todo");
        let tags = json!({ "name": "분류", "type": "multi_select", "options": [{ "name": "집" }, { "name": "일", "color": "blue" }] });
        let tags = add(&server, &source, tags).await;
        let price = json!({ "name": "값", "type": "number", "config": { "number": { "unit": "won" }, "default": { "number": 1000.0 } } });
        let price = add(&server, &source, price).await;
        let day = add(&server, &source, json!({ "name": "날짜", "type": "date" })).await;
        let done = add(&server, &source, json!({ "name": "끝", "type": "checkbox" })).await;
        let number = add(
            &server,
            &source,
            json!({ "name": "번호", "type": "unique_id", "config": { "prefix": "TASK" } }),
        )
        .await;

        // A row gets what it names, and the defaults of the rest.
        let when = json!({ "date": { "from": "2027-02-03", "to": null, "timeZone": null } });
        let row = json!({ "sourceId": source, "title": "청소", "values": { name(&day): when } });
        let row = post(&server, "/pages", row).await;
        assert_eq!((&row["parentId"], &row["sourceId"]), (&json!(database), &json!(source)));
        assert_eq!(row["itemNumber"], 1);
        let page = read(&server, &format!("/pages/{}", name(&row))).await;
        let expected = json!({ name(&day): when, name(&price): { "number": 1000.0 }, name(&status): { "status": options[0]["id"] } });
        assert_eq!(page["values"], expected);

        // Below the database it is a row as well.
        let second = create(&server, json!({ "parentId": database, "title": "장보기" })).await;
        let both = json!([tags["options"][1]["id"], tags["options"][0]["id"]]);
        let values = json!({ name(&tags): { "multi_select": both }, name(&done): { "checkbox": true }, name(&price): null });
        let values = write(&server, &second, values).await;
        assert_eq!(values[name(&tags)]["multi_select"], both);
        assert_eq!(values[name(&done)]["checkbox"], true);
        assert_eq!(values.get(name(&price)), None);

        let invalid = refused(400, "MEMO_VALUE_INVALID");
        for value in [
            json!({ name(&price): { "text": "열둘" } }),
            json!({ name(&status): { "status": id() } }),
            json!({ name(&day): { "date": { "from": "2027-02-03", "to": "2027-02-01" } } }),
            json!({ name(&number): { "number": 7.0 } }),
        ] {
            let path = format!("/pages/{second}/values");
            assert_eq!(refusal(&server, Method::PATCH, &path, json!({ "values": value })).await, invalid);
        }
        let note = create(&server, json!({ "title": "메모" })).await;
        let refused_note = refusal(
            &server,
            Method::PATCH,
            &format!("/pages/{note}/values"),
            json!({ "values": { name(&done): null } }),
        )
        .await;
        assert_eq!(refused_note, refused(409, "MEMO_NO_ROW"));

        // Rows are among the changes with what they have, and not among the notes.
        let changes = read(&server, "/changes").await;
        assert_eq!(changes["values"][&second][name(&done)]["checkbox"], true);
        assert_eq!(changes["sources"][0]["properties"].as_array().unwrap().len(), 7);
        let overview = read(&server, "/bootstrap").await;
        assert_eq!(overview["counts"]["pages"], 1);
        assert!(
            overview["folders"]
                .as_array()
                .unwrap()
                .iter()
                .any(|folder| folder["kind"] == "database")
        );
        assert_eq!(read(&server, "/pages").await["items"].as_array().unwrap().len(), 1);

        let set = json!([{ "id": id(), "type": "value.set", "pageId": second, "values": { name(&done): null } }]);
        assert_eq!(mutate(&server, set).await["results"][0]["status"], "applied");
        let history = read(&server, &format!("/pages/{second}/history")).await;
        let changed = history["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "values_changed")
            .unwrap()
            .clone();
        // Both changes are one entry, from the beginning of the first to the end of the last.
        assert_eq!(changed["details"]["from"][name(&done)], Value::Null);
        assert_eq!(changed["details"]["to"][name(&done)], Value::Null);
        assert_eq!(changed["details"]["to"][name(&tags)]["multi_select"], both);

        let stranger = server.get(Actor::Admin, &format!("/api/memo/databases/{database}")).await;
        assert_eq!(stranger.status, 404);
        server.stop().await;
    }

    #[tokio::test]
    async fn knows_places_and_who_has_checked_a_row() {
        let server = start("memo_database_place").await;
        let (_, source) = create_database(&server, "가게").await;
        let place = add(&server, &source, json!({ "name": "어디", "type": "place" })).await;
        let checked = add(&server, &source, json!({ "name": "확인", "type": "verification" })).await;
        let row = create(&server, json!({ "sourceId": source, "title": "빵집" })).await;
        let bakery = json!({ "place": { "name": "연남동 빵집", "address": "서울 마포구", "latitude": 37.56, "longitude": 126.92 } });
        let claimed = json!({ "verification": { "until": "2027-06-01", "by": "somebody", "at": null } });
        let values = write(&server, &row, json!({ name(&place): bakery, name(&checked): claimed })).await;
        assert_eq!(values[name(&place)], bakery);
        let verification = &values[name(&checked)]["verification"];
        assert_eq!(verification["until"], "2027-06-01");
        assert_eq!(verification["by"], "compare-user-normal", "nobody says it for somebody else");
        assert!(verification["at"].is_string());
        for (id, operator, value) in [(&place, "contains", json!("빵집")), (&checked, "not_empty", Value::Null)] {
            let mut condition = json!({ "propertyId": id["id"], "operator": operator });
            if !value.is_null() {
                condition["value"] = value;
            }
            let query = json!({ "filter": { "conditions": [condition] }, "sorts": [{ "propertyId": id["id"] }] });
            let found = post(&server, &format!("/sources/{source}/query"), query).await;
            assert_eq!(found["items"].as_array().unwrap().len(), 1, "{operator}");
        }
        let path = format!("/pages/{row}/values");
        for wrong in [
            json!({ "name": "어딘가", "latitude": 137.0, "longitude": 0.0 }),
            json!({ "name": "어딘가" }),
            json!({ "name": "반쪽", "latitude": 37.0 }),
            json!({ "name": "둘 다", "latitude": 37.0, "longitude": 127.0, "placeId": "I1" }),
            json!({ "name": "주소까지", "address": "서울", "placeId": "I1" }),
            json!({ "name": "빈칸", "placeId": "I 1" }),
        ] {
            let values = json!({ "values": { name(&place): { "place": wrong } } });
            let answer = refusal(&server, Method::PATCH, &path, values).await;
            assert_eq!(answer, refused(400, "MEMO_VALUE_INVALID"), "{wrong}");
        }
        // Apple knows the rest of this one.
        let numbered = json!({ "place": { "name": "수족관", "address": null, "latitude": null, "longitude": null, "placeId": "I521E" } });
        let values = write(&server, &row, json!({ name(&place): numbered })).await;
        assert_eq!(values[name(&place)], json!({ "place": { "name": "수족관", "placeId": "I521E" } }));
        let values = write(&server, &row, json!({ name(&checked): null })).await;
        assert_eq!(values.get(name(&checked)), None);
        server.stop().await;
    }

    #[tokio::test]
    async fn changes_properties_without_losing_values() {
        let server = start("memo_property").await;
        let (_, source) = create_database(&server, "책").await;
        let kind = add(&server, &source, json!({ "name": "갈래", "type": "text" })).await;
        let texts = ["소설, 한국", "시", "소설"];
        let mut rows = Vec::new();
        for text in texts {
            let values = json!({ name(&kind): { "text": text } });
            rows.push(create(&server, json!({ "sourceId": source, "values": values })).await);
        }
        let path = format!("/properties/{}/type", name(&kind));
        let trial = post(&server, &path, json!({ "type": "number" })).await;
        assert_eq!(trial, json!({ "valueCount": 3, "lostCount": 3 }));
        let changed = change(&server, Method::PUT, &path, json!({ "type": "multi_select" })).await;
        let options = find(&changed, &json!("갈래"))["options"].clone();
        let mut names: Vec<_> = options
            .as_array()
            .unwrap()
            .iter()
            .map(|option| option["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["소설", "시", "한국"]);
        let values = async |row: &str| read(&server, &format!("/pages/{row}")).await["values"][name(&kind)].clone();
        assert_eq!(values(&rows[0]).await["multi_select"].as_array().unwrap().len(), 2);

        // Two options become one, and the rows keep it once.
        let named = |wanted: &str| options.as_array().unwrap().iter().find(|option| option["name"] == wanted).unwrap()["id"].clone();
        let (novel, korean) = (named("소설"), named("한국"));
        let merged = format!("/options/{}", korean.as_str().unwrap());
        change(&server, Method::PATCH, &merged, json!({ "name": "소설" })).await;
        assert_eq!(values(&rows[0]).await["multi_select"], json!([novel]));
        change(
            &server,
            Method::DELETE,
            &format!("/options/{}", named("시").as_str().unwrap()),
            json!({}),
        )
        .await;
        assert_eq!(values(&rows[1]).await, Value::Null);

        // A copy has the same values with options of its own.
        let copied = post(&server, &format!("/properties/{}/duplicate", name(&kind)), json!({})).await;
        let copy = find(&copied, &json!("갈래 (1)"));
        let page = read(&server, &format!("/pages/{}", rows[2])).await;
        assert_eq!(page["values"][name(&copy)]["multi_select"], json!([copy["options"][0]["id"]]));
        assert_ne!(copy["options"][0]["id"], novel);

        // What was deleted comes back, under another name if that is taken.
        let path = format!("/properties/{}", name(&kind));
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(values(&rows[0]).await, Value::Null);
        assert_eq!(
            refusal(&server, Method::PATCH, &path, json!({ "name": "x" })).await,
            refused(404, "MEMO_PROPERTY_NOT_FOUND")
        );
        add(&server, &source, json!({ "name": "갈래", "type": "url" })).await;
        let restored = post(&server, &format!("{path}/restore"), json!({})).await;
        assert_eq!(find(&restored, &json!("갈래 (2)"))["id"], kind["id"]);
        assert_eq!(values(&rows[0]).await["multi_select"], json!([novel]));

        let title = restored["properties"][0].clone();
        assert_eq!(title["type"], "title");
        let title_path = format!("/properties/{}", name(&title));
        let refusal_of_title = refusal(&server, Method::DELETE, &title_path, json!({})).await;
        assert_eq!(refusal_of_title, refused(409, "MEMO_TITLE_PROPERTY"));
        let taken = json!({ "name": "갈래", "type": "text" });
        let taken = refusal(&server, Method::POST, &format!("/sources/{source}/properties"), taken).await;
        assert_eq!(taken, refused(409, "MEMO_NAME_TAKEN"));
        server.stop().await;
    }

    #[tokio::test]
    async fn moves_rows_and_sources() {
        let server = start("memo_source_move").await;
        let (first, inbox) = create_database(&server, "받은 것").await;
        let (second, work) = create_database(&server, "일").await;
        let kind = json!({ "name": "종류", "type": "select", "options": [{ "name": "메일" }, { "name": "전화" }] });
        let from = add(&server, &inbox, kind).await;
        let to = add(&server, &work, json!({ "name": "종류", "type": "select" })).await;
        let row = create(
            &server,
            json!({ "sourceId": inbox, "values": { name(&from): { "select": from["options"][1]["id"] } } }),
        )
        .await;

        // Properties with the same name and type take the value over, and the option is made.
        let moved = post(&server, &format!("/pages/{row}/move"), json!({ "sourceId": work })).await;
        assert_eq!((&moved["parentId"], &moved["sourceId"]), (&json!(second), &json!(work)));
        let page = read(&server, &format!("/pages/{row}")).await;
        let source = read(&server, &format!("/databases/{second}")).await["sources"][0].clone();
        let option = find(&source, &json!("종류"))["options"][0].clone();
        assert_eq!(option["name"], "전화");
        assert_eq!(page["values"], json!({ name(&to): { "select": option["id"] } }));

        // Outside it is a page like any other, and it remembers its values.
        let notes = read(&server, "/bootstrap").await["folders"][0]["id"].clone();
        let outside = post(&server, &format!("/pages/{row}/move"), json!({ "parentId": notes })).await;
        assert_eq!((&outside["sourceId"], &outside["itemNumber"]), (&Value::Null, &Value::Null));
        assert_eq!(read(&server, &format!("/pages/{row}")).await.get("values"), None);
        let back = post(&server, &format!("/pages/{row}/move"), json!({ "parentId": second })).await;
        assert_eq!(back["itemNumber"], 2);
        assert_eq!(read(&server, &format!("/pages/{row}")).await["values"], page["values"]);

        let folder = create(&server, json!({ "kind": "folder", "title": "폴더" })).await;
        let refused_folder = refusal(&server, Method::POST, &format!("/pages/{folder}/move"), json!({ "sourceId": work })).await;
        assert_eq!(refused_folder, refused(409, "MEMO_ROWS_ARE_PAGES"));

        // A database always has a source.
        let path = format!("/sources/{work}/move");
        let destination = json!({ "databaseId": first });
        assert_eq!(
            refusal(&server, Method::POST, &path, destination.clone()).await,
            refused(409, "MEMO_LAST_SOURCE")
        );
        post(&server, &format!("/databases/{second}/sources"), json!({ "title": "다른 것" })).await;
        assert_eq!(post(&server, &path, destination).await["databaseId"], json!(first));
        assert_eq!(read(&server, &format!("/pages/{row}")).await["parentId"], json!(first));
        assert_eq!(
            read(&server, &format!("/databases/{first}")).await["sources"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn deletes_sources_with_their_rows() {
        let server = start("memo_source_trash").await;
        let (database, source) = create_database(&server, "기록").await;
        let other = post(&server, &format!("/databases/{database}/sources"), json!({ "title": "둘째" })).await;
        let row = create(&server, json!({ "sourceId": other["id"], "title": "행" })).await;
        let below = create(&server, json!({ "parentId": row, "title": "행 아래" })).await;
        let path = format!("/sources/{}", name(&other));
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_ne!(read(&server, &format!("/pages/{below}")).await["trashedAt"], Value::Null);
        // The trash shows no rows that nobody has deleted one by one.
        assert_eq!(read(&server, "/pages?view=trash").await["items"], json!([]));
        let last = refusal(&server, Method::DELETE, &format!("/sources/{source}"), json!({})).await;
        assert_eq!(last, refused(409, "MEMO_LAST_SOURCE"));

        post(&server, &format!("{path}/restore"), json!({})).await;
        assert_eq!(read(&server, &format!("/pages/{below}")).await["trashedAt"], Value::Null);

        // A row whose source is gone goes to the notes.
        change(&server, Method::DELETE, &path, json!({})).await;
        let restored = post(&server, &format!("/pages/{row}/restore"), json!({})).await;
        assert_eq!(restored["sourceId"], Value::Null);
        assert_ne!(restored["parentId"], json!(database));
        create(&server, json!({ "sourceId": other["id"], "title": "늦은 행" })).await;

        change(&server, Method::DELETE, "/trash", json!({})).await;
        let sources = read(&server, &format!("/databases/{database}")).await["sources"].clone();
        assert_eq!(sources.as_array().unwrap().len(), 1);
        let deleted = read(&server, "/changes").await["deleted"].clone();
        assert_eq!(deleted, json!([{ "entity": "source", "id": other["id"] }]));

        // The database goes with everything in it.
        create(&server, json!({ "sourceId": source, "title": "첫 행" })).await;
        post(&server, &format!("/pages/{database}/trash"), json!({})).await;
        let refused_row = refusal(
            &server,
            Method::POST,
            &format!("/sources/{source}/properties"),
            json!({ "name": "x", "type": "text" }),
        )
        .await;
        assert_eq!(refused_row, refused(409, "MEMO_PAGE_IN_TRASH"));
        let purged = change(&server, Method::DELETE, "/trash", json!({})).await;
        assert_eq!(purged["pageCount"], 2);
        let left = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM memo_source WHERE id = ?").bind(&source);
        assert_eq!(left.fetch_one(&server.state.database).await.unwrap(), 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn copies_databases_and_makes_them_of_folders() {
        let server = start("memo_database_copy").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "요리" })).await;
        let soup = create(&server, json!({ "parentId": folder, "title": "국", "markdown": "물을 끓인다" })).await;
        let rice = create(&server, json!({ "parentId": folder, "title": "밥" })).await;
        let database = post(&server, &format!("/pages/{folder}/convert"), json!({ "kind": "database" })).await;
        assert_eq!((&database["kind"], &database["id"]), (&json!("database"), &json!(folder)));
        assert_eq!(read(&server, &format!("/pages/{rice}")).await["itemNumber"], 2);
        let source = read(&server, &format!("/databases/{folder}")).await["sources"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let taste = json!({ "name": "맛", "type": "select", "options": [{ "name": "매운맛" }] });
        let taste = add(&server, &source, taste).await;
        write(&server, &soup, json!({ name(&taste): { "select": taste["options"][0]["id"] } })).await;

        let copy = post(&server, &format!("/pages/{folder}/duplicate"), json!({})).await;
        let copied = read(&server, &format!("/databases/{}", name(&copy))).await["sources"][0].clone();
        assert_ne!(copied["id"], json!(source));
        let copied_taste = find(&copied, &json!("맛"));
        let rows = read(&server, &format!("/pages?parentId={}", name(&copy))).await["items"].clone();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        let row = read(&server, &format!("/pages/{}", name(&rows[0]))).await;
        assert_eq!((&row["title"], &row["sourceId"]), (&json!("국"), &copied["id"]));
        assert_eq!(
            row["values"],
            json!({ name(&copied_taste): { "select": copied_taste["options"][0]["id"] } })
        );

        // The copy of one row stands beside it.
        let twin = post(&server, &format!("/pages/{soup}/duplicate"), json!({})).await;
        assert_eq!((&twin["sourceId"], &twin["itemNumber"]), (&json!(source), &json!(3)));
        let twin = read(&server, &format!("/pages/{}", name(&twin))).await;
        assert_eq!(twin["values"], json!({ name(&taste): { "select": taste["options"][0]["id"] } }));

        // Versions keep the values, and bring them back.
        let versions = format!("/pages/{soup}/versions");
        let version = post(&server, &versions, json!({ "name": "매운 국" })).await;
        write(&server, &soup, json!({ name(&taste): null })).await;
        let newer = post(&server, &versions, json!({})).await;
        assert_ne!(newer["id"], version["id"], "only the values are different");
        post(&server, &format!("{versions}/{}/restore", name(&version)), json!({})).await;
        let page = read(&server, &format!("/pages/{soup}")).await;
        assert_eq!(page["values"], twin["values"]);
        server.stop().await;
    }

    #[tokio::test]
    async fn locks_databases_and_changes_many_rows() {
        let server = start("memo_database_lock").await;
        let (database, source) = create_database(&server, "명단").await;
        let done = add(&server, &source, json!({ "name": "확인", "type": "checkbox" })).await;
        let mut rows = Vec::new();
        for title in ["가", "나", "다"] {
            rows.push(create(&server, json!({ "sourceId": source, "title": title })).await);
        }
        let lock = json!({ "isReadOnly": true });
        change(&server, Method::PATCH, &format!("/pages/{database}"), lock).await;
        let locked = refused(409, "MEMO_PAGE_READ_ONLY");
        let property = json!({ "name": "x", "type": "text" });
        assert_eq!(
            refusal(&server, Method::POST, &format!("/sources/{source}/properties"), property).await,
            locked
        );

        // The rows can still change, all of them or none.
        let path = format!("/sources/{source}/values");
        let checked = json!({ name(&done): { "checkbox": true } });
        let of = |ids: &[String]| ids.iter().map(|id| json!({ "pageId": id, "values": checked })).collect::<Vec<_>>();
        let changed = change(&server, Method::PATCH, &path, json!({ "rows": of(&rows) })).await;
        assert_eq!(changed.as_array().unwrap().len(), 3);
        assert_eq!(changed[2]["values"], checked);
        let note = create(&server, json!({ "title": "메모" })).await;
        let nothing = json!([{ "pageId": rows[0], "values": { name(&done): null } }, { "pageId": note, "values": {} }]);
        assert_eq!(
            refusal(&server, Method::PATCH, &path, json!({ "rows": nothing })).await,
            refused(409, "MEMO_NO_ROW")
        );
        assert_eq!(read(&server, &format!("/pages/{}", rows[0])).await["values"], checked);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_the_files_of_properties() {
        let server = start("memo_value_files").await;
        let (_, source) = create_database(&server, "영수증").await;
        let files = add(&server, &source, json!({ "name": "사진", "type": "files" })).await;
        let row = create(&server, json!({ "sourceId": source })).await;
        let file = id();
        sqlx::query(
            "INSERT INTO memo_file (id, space_id, asset_id, file_hash, kind, name, detached_at)
             SELECT ?, id, 0, REPEAT('a', 64), 'image', '영수증.png', NOW(3) FROM memo_space
             WHERE id = (SELECT space_id FROM memo_page WHERE id = ?)",
        )
        .bind(&file)
        .bind(&row)
        .execute(&server.state.database)
        .await
        .unwrap();
        let is_detached = async || {
            let time = sqlx::query_scalar::<_, bool>("SELECT detached_at IS NOT NULL FROM memo_file");
            time.fetch_one(&server.state.database).await.unwrap()
        };
        let path = format!("/pages/{row}/values");
        let unknown = json!({ "values": { name(&files): { "files": [id()] } } });
        assert_eq!(
            refusal(&server, Method::PATCH, &path, unknown).await,
            refused(404, "MEMO_FILE_NOT_FOUND")
        );
        write(&server, &row, json!({ name(&files): { "files": [file] } })).await;
        assert!(!is_detached().await);
        assert_eq!(read(&server, "/files").await["items"][0]["pageIds"], json!([row]));
        write(&server, &row, json!({ name(&files): null })).await;
        assert!(is_detached().await);
        server.stop().await;
    }
}
