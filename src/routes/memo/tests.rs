use std::io::Cursor;

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use base64::{Engine, prelude::BASE64_STANDARD};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    config::Config,
    storage::StorageConfig,
    testing::{Actor, Answer, TestServer},
};

const BASE: &str = "/api/memo";
const ORIGIN: &str = "https://memo.example.test";

/// Changes only count when they come from a site that the hub knows.
pub async fn start(name: &str) -> TestServer {
    start_with(name, |_| ()).await
}

pub async fn start_with(name: &str, change: impl FnOnce(&mut Config)) -> TestServer {
    TestServer::start_configured(name, |config| {
        config.trusted_origins = vec![ORIGIN.parse().unwrap()];
        config.max_upload_bytes = 1024 * 1024;
        config.storage = Some(StorageConfig {
            endpoint: "https://account.r2.example.test".parse().unwrap(),
            access_key_id: "id".to_owned(),
            secret_access_key: "secret".to_owned(),
            bucket: "files".to_owned(),
        });
        change(config);
    })
    .await
}

pub fn id() -> String {
    Uuid::new_v4().to_string()
}

pub async fn send(server: &TestServer, method: Method, actor: Actor, path: &str, body: &Value) -> Answer {
    let headers = HeaderMap::from_iter([
        (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
        (header::ORIGIN, HeaderValue::from_static(ORIGIN)),
    ]);
    server
        .request_with(method, actor, &format!("{BASE}{path}"), headers, body.to_string().into_bytes())
        .await
}

/// Reads something of the user, who has to be allowed to.
pub async fn read(server: &TestServer, path: &str) -> Value {
    let answer = server.get(Actor::User, &format!("{BASE}{path}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
    answer.body["data"].clone()
}

pub async fn post(server: &TestServer, path: &str, body: Value) -> Value {
    let answer = send(server, Method::POST, Actor::User, path, &body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.body);
    answer.body["data"].clone()
}

pub async fn refusal(server: &TestServer, method: Method, path: &str, body: Value) -> (u16, String) {
    let answer = send(server, method, Actor::User, path, &body).await;
    (
        answer.status.as_u16(),
        answer.body["error"]["code"].as_str().unwrap_or_default().to_owned(),
    )
}

/// Gives the user another role.
pub async fn become_a(server: &TestServer, role: &str) {
    sqlx::query("UPDATE user SET role = ? WHERE id = 'compare-user-normal'")
        .bind(role)
        .execute(&server.database)
        .await
        .unwrap();
}

/// Where and when a page was written.
pub fn origin() -> Value {
    json!({ "at": "2026-12-31T00:55:00.000Z", "latitude": 37.571, "longitude": 126.977, "name": "서울숲" })
}

pub async fn create(server: &TestServer, body: Value) -> String {
    post(server, "/pages", body).await["id"].as_str().unwrap().to_owned()
}

pub async fn mutate(server: &TestServer, mutations: Value) -> Value {
    post(server, "/mutations", json!({ "mutations": mutations })).await
}

fn titles(pages: &Value) -> Vec<&str> {
    pages
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["title"].as_str().unwrap())
        .collect()
}

/// Reads a list two at a time, and gives the ids of all that it has.
pub async fn read_in_pairs(server: &TestServer, path: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut cursor = String::new();
    loop {
        let list = read(server, &format!("{path}?limit=2{cursor}")).await;
        ids.extend(
            list["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["id"].as_str().unwrap().to_owned()),
        );
        let Some(next) = list["nextCursor"].as_str() else {
            return ids;
        };
        cursor = format!("&cursor={next}");
    }
}

pub fn refused(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}

#[tokio::test]
async fn begins_with_a_folder_that_stays() {
    let server = start("memo_begin").await;
    sqlx::query("DELETE FROM memo_space").execute(&server.state.database).await.unwrap();
    let (first, second) = tokio::join!(read(&server, "/bootstrap"), read(&server, "/bootstrap"));
    assert_eq!(first["spaceId"], second["spaceId"]);
    let folders = first["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0]["systemName"], "notes");
    assert_eq!(first["counts"], json!({ "pages": 0, "trash": 0, "expired": 0 }));

    let folder = format!("/pages/{}", folders[0]["id"].as_str().unwrap());
    let system = refused(409, "MEMO_SYSTEM_FOLDER");
    assert_eq!(
        refusal(&server, Method::PATCH, &folder, json!({ "title": "다른 이름" })).await,
        system
    );
    assert_eq!(
        refusal(&server, Method::POST, &format!("{folder}/move"), json!({ "position": "a5" })).await,
        system
    );
    assert_eq!(refusal(&server, Method::POST, &format!("{folder}/trash"), json!({})).await, system);
    server.stop().await;
}

#[tokio::test]
async fn keeps_pages_in_a_tree() {
    let server = start("memo_tree").await;
    let notes = read(&server, "/bootstrap").await["folders"][0]["id"].clone();
    let page = post(
        &server,
        "/pages",
        json!({ "title": "장보기", "icon": { "type": "emoji", "value": "🛒" } }),
    )
    .await;
    assert_eq!(page["parentId"], notes);
    assert_eq!(page["kind"], "page");

    let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
    let trip = create(&server, json!({ "parentId": folder, "title": "오사카" })).await;
    let packing = create(&server, json!({ "parentId": trip, "title": "짐" })).await;
    let detail = read(&server, &format!("/pages/{packing}")).await;
    assert_eq!(titles(&detail["path"]), ["여행", "오사카"]);
    assert_eq!(detail["childCount"], 0);
    assert_eq!(read(&server, &format!("/pages/{trip}")).await["childCount"], 1);
    assert_eq!(read(&server, &format!("/pages/{folder}")).await["parentId"], Value::Null);

    let page_id = page["id"].as_str().unwrap();
    let moved = post(&server, &format!("/pages/{page_id}/move"), json!({ "parentId": trip })).await;
    assert_eq!(moved["parentId"], trip);
    assert_eq!(moved["updatedAt"], page["updatedAt"], "moving is not editing");
    let children = format!("/pages?parentId={trip}");
    assert_eq!(titles(&read(&server, &children).await["items"]), ["짐", "장보기"]);
    assert_eq!(read(&server, &format!("/pages/{packing}")).await["position"], "a0");
    // Clients choose places before the first one like this.
    post(&server, &format!("/pages/{page_id}/move"), json!({ "position": "Zz" })).await;
    assert_eq!(titles(&read(&server, &children).await["items"]), ["장보기", "짐"]);

    assert_eq!(
        refusal(
            &server,
            Method::POST,
            &format!("/pages/{trip}/move"),
            json!({ "parentId": packing })
        )
        .await,
        refused(400, "MEMO_TREE_CYCLE")
    );
    assert_eq!(
        refusal(&server, Method::POST, &format!("/pages/{trip}/move"), json!({ "parentId": trip })).await,
        refused(400, "MEMO_TREE_CYCLE")
    );
    assert_eq!(
        refusal(&server, Method::POST, "/pages", json!({ "parentId": id() })).await,
        refused(404, "MEMO_PAGE_NOT_FOUND")
    );
    server.stop().await;
}

#[tokio::test]
async fn does_not_let_the_tree_grow_too_deep() {
    let server = start("memo_depth").await;
    let ids: Vec<_> = (0..50).map(|_| id()).collect();
    let mutations: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(depth, page)| {
            let parent = depth.checked_sub(1).map(|above| ids[above].clone());
            json!({ "id": id(), "type": "page.create", "page": { "id": page, "parentId": parent, "title": depth.to_string() } })
        })
        .collect();
    let outcomes = mutate(&server, json!(mutations)).await;
    assert!(
        outcomes["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|result| result["status"] == "applied")
    );
    let too_deep = refused(400, "MEMO_TREE_TOO_DEEP");
    assert_eq!(
        refusal(&server, Method::POST, "/pages", json!({ "parentId": ids[49] })).await,
        too_deep
    );

    let other = create(&server, json!({ "parentId": null })).await;
    create(&server, json!({ "parentId": other })).await;
    assert_eq!(
        refusal(
            &server,
            Method::POST,
            &format!("/pages/{other}/move"),
            json!({ "parentId": ids[48] })
        )
        .await,
        too_deep
    );
    post(&server, &format!("/pages/{other}/move"), json!({ "parentId": ids[47] })).await;
    assert_eq!(
        read(&server, &format!("/pages/{}", ids[49])).await["path"]
            .as_array()
            .unwrap()
            .len(),
        49
    );

    // Everything goes to the trash and comes back at once.
    post(&server, &format!("/pages/{}/trash", ids[0]), json!({})).await;
    assert_eq!(
        read(&server, "/bootstrap").await["counts"],
        json!({ "pages": 0, "trash": 1, "expired": 0 })
    );
    post(&server, &format!("/pages/{}/restore", ids[0]), json!({})).await;
    assert_eq!(
        read(&server, "/bootstrap").await["counts"],
        json!({ "pages": 52, "trash": 0, "expired": 0 })
    );
    server.stop().await;
}

#[tokio::test]
async fn changes_only_what_a_request_names() {
    let server = start("memo_update").await;
    let page = post(
        &server,
        "/pages",
        json!({ "title": "초안", "icon": { "type": "symbol", "name": "star", "color": "blue" } }),
    )
    .await;
    let path = format!("/pages/{}", page["id"].as_str().unwrap());
    let update = async |changes: Value| {
        let answer = send(&server, Method::PATCH, Actor::User, &path, &changes).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["data"].clone()
    };

    let pinned = update(json!({ "isPinned": true })).await;
    assert_eq!((&pinned["title"], &pinned["icon"]), (&page["title"], &page["icon"]));
    assert_eq!(pinned["updatedAt"], page["updatedAt"]);
    assert_eq!(pinned["revision"], 2);
    assert_eq!(update(json!({ "isPinned": true })).await["revision"], 2, "nothing has changed");
    assert_eq!(update(json!({ "icon": null })).await["icon"], Value::Null);

    update(json!({ "isReadOnly": true })).await;
    assert_eq!(
        refusal(&server, Method::PATCH, &path, json!({ "title": "고침" })).await,
        refused(409, "MEMO_PAGE_READ_ONLY")
    );
    update(json!({ "isPinned": false })).await;
    assert_eq!(update(json!({ "isReadOnly": false, "title": "고침" })).await["title"], "고침");

    for invalid in [
        json!({ "title": "가".repeat(1001) }),
        json!({ "icon": { "type": "emoji", "value": "" } }),
        json!({ "icon": { "type": "picture" } }),
        json!({ "isPinned": "yes" }),
    ] {
        assert_eq!(
            refusal(&server, Method::PATCH, &path, invalid).await,
            refused(400, "VALIDATION_ERROR")
        );
    }
    for position in ["", "a0 ", "가", "a00"] {
        assert_eq!(
            refusal(&server, Method::POST, &format!("{path}/move"), json!({ "position": position })).await,
            refused(400, "VALIDATION_ERROR"),
            "{position:?}"
        );
    }
    server.stop().await;
}

/// A picture that hardly gets smaller when it is written, as an address with the content in it.
pub fn icon_of(side: u32, format: ImageFormat) -> String {
    let picture = RgbImage::from_fn(side, side, |x, y| {
        Rgb([0, 1, 2].map(|color| (x * 7919 + y * 104_729 + color * 31 + x * y).to_le_bytes()[1]))
    });
    let mut content = Cursor::new(Vec::new());
    picture.write_to(&mut content, format).unwrap();
    format!(
        "data:{};base64,{}",
        format.to_mime_type(),
        BASE64_STANDARD.encode(content.into_inner())
    )
}

#[tokio::test]
async fn takes_small_pictures_as_icons() {
    let server = start("memo_picture_icon").await;
    let icon = json!({ "type": "picture", "data": icon_of(48, ImageFormat::Png) });
    let folder = create(&server, json!({ "kind": "folder", "title": "여행", "icon": icon })).await;
    let database = create(&server, json!({ "kind": "database", "title": "할 일", "icon": icon })).await;
    assert_eq!(read(&server, &format!("/pages/{database}")).await["icon"], icon);
    let source = post(
        &server,
        &format!("/databases/{database}/sources"),
        json!({ "title": "둘째", "icon": icon }),
    )
    .await;
    assert_eq!(source["icon"], icon);

    // A list in which every page has one, sorted by something else.
    for number in 0..50 {
        create(
            &server,
            json!({ "parentId": folder, "title": format!("메모 {number}"), "icon": icon }),
        )
        .await;
    }
    let list = read(&server, "/pages?view=all&limit=100").await;
    let items = list["items"].as_array().unwrap();
    assert!(items.len() >= 50 && items.iter().filter(|page| page["icon"] == icon).count() >= 50);
    let copy = post(&server, &format!("/pages/{folder}/duplicate"), json!({})).await;
    assert_eq!(copy["icon"], icon);

    let path = format!("/pages/{folder}");
    for (data, is_taken) in [
        (icon_of(64, ImageFormat::Jpeg), true),
        (icon_of(40, ImageFormat::WebP), true),
        (icon_of(128, ImageFormat::Png), false),
        (icon_of(48, ImageFormat::Gif), false),
        (icon_of(40, ImageFormat::Png).replace("image/png", "image/webp"), false),
        ("data:image/svg+xml;base64,PHN2Zy8+".to_owned(), false),
        ("data:image/png;base64,?".to_owned(), false),
        ("https://example.com/icon.png".to_owned(), false),
    ] {
        let changes = json!({ "icon": { "type": "picture", "data": data } });
        let answer = send(&server, Method::PATCH, Actor::User, &path, &changes).await;
        assert_eq!(answer.status == StatusCode::OK, is_taken, "{} {data}", answer.body);
    }
    let flat = RgbImage::new(200, 200);
    let mut content = Cursor::new(Vec::new());
    flat.write_to(&mut content, ImageFormat::Png).unwrap();
    let data = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(content.into_inner()));
    assert_eq!(
        refusal(
            &server,
            Method::PATCH,
            &path,
            json!({ "icon": { "type": "picture", "data": data } })
        )
        .await,
        refused(400, "VALIDATION_ERROR"),
        "it is small, but has too many pixels"
    );
    server.stop().await;
}

#[tokio::test]
async fn brings_back_what_was_deleted_together() {
    let server = start("memo_trash").await;
    let folder = create(&server, json!({ "kind": "folder", "title": "폴더" })).await;
    let page = create(&server, json!({ "parentId": folder, "title": "먼저 지운 것" })).await;
    let other = create(&server, json!({ "parentId": folder, "title": "남은 것" })).await;
    let below = create(&server, json!({ "parentId": other, "title": "그 아래" })).await;

    post(&server, &format!("/pages/{page}/trash"), json!({})).await;
    let deleted = post(&server, &format!("/pages/{folder}/trash"), json!({})).await;
    assert_eq!(deleted["trashRootId"], folder);
    assert_eq!(read(&server, &format!("/pages/{below}")).await["trashRootId"], folder);
    assert_eq!(titles(&read(&server, "/pages?view=trash").await["items"]), ["폴더", "먼저 지운 것"]);
    assert_eq!(
        titles(&read(&server, &format!("/pages?parentId={folder}")).await["items"]),
        ["남은 것"]
    );
    assert_eq!(read(&server, "/pages").await["items"], json!([]));
    assert_eq!(
        refusal(&server, Method::POST, &format!("/pages/{other}/move"), json!({ "parentId": null })).await,
        refused(409, "MEMO_PAGE_IN_TRASH")
    );

    // A device that was offline wrote into the folder. The page must not disappear with it.
    let late = post(&server, "/pages", json!({ "parentId": folder, "title": "늦게 온 것" })).await;
    assert_eq!(late["trashedAt"], Value::Null);
    let notes = late["parentId"].clone();

    // Its folder is still in the trash, so it comes back somewhere else.
    assert_eq!(post(&server, &format!("/pages/{page}/restore"), json!({})).await["parentId"], notes);
    let restored = post(&server, &format!("/pages/{folder}/restore"), json!({})).await;
    assert_eq!((&restored["trashedAt"], &restored["parentId"]), (&Value::Null, &Value::Null));
    assert_eq!(read(&server, &format!("/pages/{below}")).await["trashedAt"], Value::Null);

    // Only a part of what was deleted together.
    post(&server, &format!("/pages/{folder}/trash"), json!({})).await;
    assert_eq!(
        post(&server, &format!("/pages/{other}/restore"), json!({})).await["parentId"],
        notes
    );
    assert_eq!(read(&server, &format!("/pages/{below}")).await["trashedAt"], Value::Null);
    assert_ne!(read(&server, &format!("/pages/{folder}")).await["trashedAt"], Value::Null);
    server.stop().await;
}

#[tokio::test]
async fn keeps_where_a_page_was_written() {
    let server = start("memo_origin").await;
    let refused_for_others = refused(403, "MEMO_NOT_ALLOWED");
    let plain = create(&server, json!({ "title": "그냥" })).await;
    let new = json!({ "title": "산책", "origin": origin() });
    assert_eq!(refusal(&server, Method::POST, "/pages", new.clone()).await, refused_for_others);
    let path = format!("/pages/{plain}");
    let change = json!({ "origin": origin() });
    assert_eq!(refusal(&server, Method::PATCH, &path, change.clone()).await, refused_for_others);
    let written = id();
    let outcomes = mutate(
        &server,
        json!([
            { "id": id(), "type": "page.update", "pageId": plain, "changes": change },
            { "id": id(), "type": "page.create", "page": { "id": written, "title": "쓴 것" } },
        ]),
    )
    .await;
    assert_eq!(outcomes["results"][0]["error"]["code"], "MEMO_NOT_ALLOWED");
    assert_eq!(outcomes["results"][1]["status"], "applied");

    become_a(&server, "admin").await;
    let page = create(&server, new).await;
    let before = read(&server, &path).await;
    let outcomes = mutate(
        &server,
        json!([{ "id": id(), "type": "page.update", "pageId": plain, "changes": change }]),
    )
    .await;
    assert_eq!(outcomes["results"][0]["status"], "applied");
    let after = read(&server, &path).await;
    assert_eq!((&after["origin"], &after["updatedAt"]), (&origin(), &before["updatedAt"]));
    assert_ne!(after["seq"], before["seq"], "other devices hear of it");
    for path in ["/bootstrap", "/changes", "/pages"] {
        assert!(read(&server, path).await.to_string().contains("서울숲"), "{path}");
    }

    // The copy was not written there.
    let copy = post(&server, &format!("/pages/{page}/duplicate"), json!({})).await;
    assert_eq!(copy["origin"], Value::Null);
    let with = |changes: Value| {
        let mut origin = origin();
        origin.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        json!({ "origin": origin })
    };
    for wrong in [
        json!({ "latitude": 91 }),
        json!({ "longitude": null }),
        json!({ "placeId": "I1" }),
        json!({ "at": null }),
        json!({ "name": "가".repeat(201) }),
        json!({ "address": "서울 성동구" }),
        json!({ "weather": { "temperature": -3.5 } }),
    ] {
        let answer = refusal(&server, Method::PATCH, &path, with(wrong.clone())).await;
        assert_eq!(answer.0, 400, "{wrong}");
    }
    let numbered = with(json!({ "latitude": null, "longitude": null, "placeId": "I521E", "name": null }));
    for (change, kept) in [
        (numbered, json!({ "at": "2026-12-31T00:55:00.000Z", "placeId": "I521E" })),
        (with(json!({ "latitude": 37.571_049 })), origin()),
    ] {
        let changed = send(&server, Method::PATCH, Actor::User, &path, &change).await;
        assert_eq!(changed.body["data"]["origin"], kept);
    }

    // Whoever is no administrator anymore can still take it away.
    become_a(&server, "user").await;
    let path = format!("/pages/{page}");
    let emptied = send(&server, Method::PATCH, Actor::User, &path, &json!({ "origin": null })).await;
    assert_eq!(emptied.body["data"]["origin"], Value::Null);
    server.stop().await;
}

#[tokio::test]
async fn hides_everything_from_others() {
    let server = start("memo_others").await;
    let page = create(&server, json!({ "title": "비밀" })).await;
    let missing = |answer: Answer| (answer.status.as_u16(), answer.body["error"]["code"].as_str().unwrap().to_owned());
    let not_found = refused(404, "MEMO_PAGE_NOT_FOUND");
    for (method, path, body) in [
        (Method::GET, format!("/pages/{page}"), json!({})),
        (Method::GET, format!("/pages?parentId={page}"), json!({})),
        (Method::PATCH, format!("/pages/{page}"), json!({ "title": "바꿈" })),
        (Method::POST, format!("/pages/{page}/move"), json!({ "parentId": null })),
        (Method::POST, format!("/pages/{page}/trash"), json!({})),
        (Method::POST, format!("/pages/{page}/restore"), json!({})),
        (Method::POST, "/pages".to_owned(), json!({ "parentId": page })),
    ] {
        for actor in [Actor::Admin, Actor::Editor] {
            assert_eq!(
                missing(send(&server, method.clone(), actor, &path, &body).await),
                not_found,
                "{method} {path}"
            );
        }
        let nobody = send(&server, method.clone(), Actor::Nobody, &path, &body).await;
        assert_eq!(nobody.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    let taken = send(&server, Method::POST, Actor::Admin, "/pages", &json!({ "id": page })).await;
    assert_eq!(missing(taken), refused(409, "MEMO_ID_TAKEN"));
    let mutation = json!({ "mutations": [{ "id": id(), "type": "page.update", "pageId": page, "changes": { "title": "바꿈" } }] });
    let answer = send(&server, Method::POST, Actor::Admin, "/mutations", &mutation).await;
    assert_eq!(answer.body["data"]["results"][0]["error"]["code"], "MEMO_PAGE_NOT_FOUND");
    let changes = server.get(Actor::Admin, "/api/memo/changes").await;
    assert!(!changes.body.to_string().contains(&page));
    assert_eq!(read(&server, &format!("/pages/{page}")).await["title"], "비밀");
    server.stop().await;
}

#[tokio::test]
async fn applies_what_was_done_offline_once() {
    let server = start("memo_offline").await;
    let (folder, page) = (id(), id());
    let mutations = json!([
        { "id": id(), "type": "page.create", "page": { "id": folder, "kind": "folder", "title": "새 폴더" } },
        { "id": id(), "type": "page.create", "page": { "id": page, "parentId": folder, "title": "쓴 것" } },
        { "id": id(), "type": "page.move", "pageId": folder, "parentId": page },
        { "id": id(), "type": "page.update", "pageId": page, "changes": { "title": "고친 것" } },
        { "id": id(), "type": "page.trash", "pageId": page },
    ]);
    let outcomes = mutate(&server, mutations.clone()).await;
    let statuses: Vec<_> = outcomes["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["applied", "applied", "rejected", "applied", "applied"]);
    let refusal_of_one = &outcomes["results"][2]["error"];
    assert_eq!(refusal_of_one["code"], "MEMO_TREE_CYCLE");
    assert!(refusal_of_one["message"].is_string());

    let before = read(&server, &format!("/pages/{page}")).await;
    assert_eq!(before["title"], "고친 것");
    post(&server, &format!("/pages/{page}/restore"), json!({})).await;
    let again = mutate(&server, mutations).await;
    assert_eq!(again["results"], outcomes["results"], "the answers are the same");
    assert_eq!(
        read(&server, &format!("/pages/{page}")).await["trashedAt"],
        Value::Null,
        "nothing happened again"
    );

    // Creating it again under another name of the request gets what is there.
    let same = post(&server, "/pages", json!({ "id": page, "title": "다른 제목" })).await;
    assert_eq!(same["title"], "고친 것");
    let too_many: Vec<_> = (0..101)
        .map(|_| json!({ "id": id(), "type": "page.trash", "pageId": page }))
        .collect();
    for invalid in [
        json!([]),
        json!(too_many),
        json!([{ "id": id(), "type": "page.explode", "pageId": page }]),
    ] {
        assert_eq!(
            refusal(&server, Method::POST, "/mutations", json!({ "mutations": invalid })).await,
            refused(400, "VALIDATION_ERROR")
        );
    }
    server.stop().await;
}

/// Reads all changes after a cursor, a few at a time.
async fn catch_up(server: &TestServer, cursor: &mut Option<String>) -> Vec<Value> {
    let mut pages = Vec::new();
    loop {
        let after = cursor.as_ref().map_or_default(|cursor| format!("&cursor={cursor}"));
        let changes = read(server, &format!("/changes?limit=2{after}")).await;
        pages.extend(changes["pages"].as_array().unwrap().iter().cloned());
        *cursor = Some(changes["nextCursor"].as_str().unwrap().to_owned());
        if changes["hasMore"] == false {
            return pages;
        }
    }
}

#[tokio::test]
async fn tells_every_device_what_has_changed() {
    let server = start("memo_changes").await;
    let folder = create(&server, json!({ "kind": "folder", "title": "가" })).await;
    let page = create(&server, json!({ "parentId": folder, "title": "나" })).await;
    let mut cursor = None;
    assert_eq!(titles(&json!(catch_up(&server, &mut cursor).await)), ["메모", "가", "나"]);
    assert_eq!(catch_up(&server, &mut cursor).await, [] as [Value; 0]);

    for title in ["다", "라"] {
        send(
            &server,
            Method::PATCH,
            Actor::User,
            &format!("/pages/{page}"),
            &json!({ "title": title }),
        )
        .await;
    }
    let changed = catch_up(&server, &mut cursor).await;
    assert_eq!(titles(&json!(changed)), ["라"], "it is there once");
    let deleted = post(&server, &format!("/pages/{folder}/trash"), json!({})).await;
    let mut gone = catch_up(&server, &mut cursor).await;
    gone.sort_by_key(|page| page["title"].as_str().unwrap().to_owned());
    assert_eq!(titles(&json!(gone)), ["가", "라"], "what is below has changed as well");
    assert!(gone.iter().all(|page| page["trashRootId"] == deleted["id"]));
    post(&server, &format!("/pages/{folder}/restore"), json!({})).await;
    assert_eq!(catch_up(&server, &mut cursor).await.len(), 2);
    let numbers = read(&server, "/changes").await;
    let numbers: Vec<_> = numbers["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|page| page["seq"].as_u64().unwrap())
        .collect();
    assert!(numbers.is_sorted_by(|one, next| one < next), "{numbers:?}");

    // What was deleted for good is remembered, however long a client was away.
    sqlx::query("UPDATE memo_change SET is_deleted = TRUE WHERE entity_id = ?")
        .bind(&page)
        .execute(&server.state.database)
        .await
        .unwrap();
    assert_eq!(
        read(&server, "/changes").await["deleted"],
        json!([{ "entity": "page", "id": page }])
    );
    // The last one is from the future, as after the database was put back to an earlier state.
    for cursor in ["unreadable", "MTAwMA"] {
        assert_eq!(
            refusal(&server, Method::GET, &format!("/changes?cursor={cursor}"), json!({})).await,
            refused(410, "MEMO_CURSOR_EXPIRED"),
            "{cursor}"
        );
    }
    read(&server, "/changes").await;
    server.stop().await;
}

#[tokio::test]
async fn counts_changes_that_arrive_together() {
    let server = start("memo_together").await;
    let creations = (0..12).map(|number| post(&server, "/pages", json!({ "title": number.to_string() })));
    let pages = futures_util::future::join_all(creations).await;
    let mut numbers: Vec<_> = pages.iter().map(|page| page["seq"].as_u64().unwrap()).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 12);
    assert_eq!(catch_up(&server, &mut None).await.len(), 13);
    server.stop().await;
}

#[tokio::test]
async fn lists_a_few_pages_at_a_time() {
    let server = start("memo_lists").await;
    let folder = create(&server, json!({ "kind": "folder", "title": "폴더" })).await;
    for number in 0..5 {
        create(&server, json!({ "parentId": folder, "title": number.to_string() })).await;
    }
    sqlx::query("UPDATE memo_page SET updated_at = '2026-12-29 00:00:00.000' WHERE title IN ('1', '2', '3')")
        .execute(&server.state.database)
        .await
        .unwrap();
    for (path, is_sorted) in [(format!("/pages?parentId={folder}&"), true), ("/pages?".to_owned(), false)] {
        let mut seen = Vec::new();
        let mut cursor = String::new();
        loop {
            let list = read(&server, &format!("{path}limit=2{cursor}")).await;
            seen.extend(titles(&list["items"]).into_iter().map(str::to_owned));
            let Some(next) = list["nextCursor"].as_str() else { break };
            cursor = format!("&cursor={next}");
        }
        if !is_sorted {
            seen.sort();
        }
        assert_eq!(seen, ["0", "1", "2", "3", "4"], "{path}");
    }
    for invalid in ["limit=0", "limit=101", "cursor=1", "cursor=1_2", "view=nothing", "parentId=1"] {
        assert_eq!(
            refusal(&server, Method::GET, &format!("/pages?{invalid}"), json!({})).await,
            refused(400, "VALIDATION_ERROR"),
            "{invalid}"
        );
    }
    server.stop().await;
}
