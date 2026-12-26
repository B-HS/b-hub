use std::time::Duration;

use axum::http::Method;
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::rbms::testing::{Answer, FREE_TOKEN, GameServer, OWNER_TOKEN, PUBLIC_URL, Request};

const FOLDERS: &str = "/fe/me/folders";
const CONTRACT: &str = include_str!("../../../../contract/rbms/server-responses/user-folder-detail.json");
const UNKNOWN_ID: &str = "uf_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// How the game reads a folder. A field that is missing here has no default there either.
#[derive(Debug, Deserialize)]
struct FolderOfGame {
    #[serde(flatten)]
    summary: SummaryOfGame,
    items: Vec<ItemOfGame>,
}

#[derive(Debug, Deserialize)]
struct SummaryOfGame {
    id: String,
    name: String,
    description: String,
    is_public: bool,
    position: u32,
    item_count: u32,
    updated_at: i64,
}

#[derive(Debug, Deserialize)]
struct ItemOfGame {
    md5: String,
    sha256: String,
    title: String,
    artist: String,
    note: String,
    #[serde(default)]
    download_url: String,
}

#[derive(Debug, Deserialize)]
struct IndexOfGame {
    folders: Vec<SummaryOfGame>,
}

fn md5(digit: &str) -> String {
    digit.repeat(32)
}

fn request(method: Method, path: &str, session: &str) -> Request {
    Request::new(method, path).session(session).on_page()
}

fn path(folder: &str, rest: &str) -> String {
    format!("{FOLDERS}/{folder}{rest}")
}

/// Creates a folder and returns its id.
async fn create(server: &GameServer, session: &str, name: &str) -> String {
    let answer = server
        .send(&request(Method::POST, FOLDERS, session).json(json!({ "name": name })))
        .await;
    assert_eq!(answer.status, 201, "{}", answer.body);
    answer.body["data"]["id"].as_str().unwrap().to_owned()
}

/// Every address of the pages, with a body that it accepts.
fn addresses(folder: &str) -> Vec<(Method, String, Value)> {
    let chart = json!({ "items": [{ "md5": md5("a") }] });
    vec![
        (Method::GET, FOLDERS.to_owned(), Value::Null),
        (Method::POST, FOLDERS.to_owned(), json!({ "name": "new" })),
        (Method::PUT, path("order", ""), json!({ "folder_ids": [folder] })),
        (Method::GET, path("containing/", &md5("a")), Value::Null),
        (Method::GET, path(folder, ""), Value::Null),
        (Method::PATCH, path(folder, ""), json!({ "name": "renamed" })),
        (Method::POST, path(folder, "/items"), chart.clone()),
        (Method::PUT, path(folder, "/items"), chart),
        (Method::POST, path(folder, "/items/remove"), json!({ "md5s": [md5("a")] })),
        (Method::DELETE, path(folder, ""), Value::Null),
    ]
}

fn is_about_one_folder(path: &str) -> bool {
    path.contains("/uf_")
}

fn refusal(answer: &Answer) -> (u16, &str) {
    (answer.status, answer.code())
}

#[tokio::test]
async fn only_the_player_gets_to_their_folders() {
    let server = GameServer::start("rbms_folder_access").await;
    let (owner, stranger) = (server.sign_in("rbms-user-owner").await, server.sign_in("rbms-user-free").await);
    let folder = create(&server, &owner, "mine").await;
    for (method, path, body) in addresses(&folder) {
        let place = format!("{method} {path}");
        let with_body = |request: Request| if body.is_null() { request } else { request.json(body.clone()) };
        let plain = || with_body(Request::new(method.clone(), &path));
        for (request, expected) in [
            (plain(), (401, "UNAUTHORIZED")),
            (plain().token(OWNER_TOKEN), (401, "UNAUTHORIZED")),
            (plain().on_page().session("unknown"), (401, "UNAUTHORIZED")),
            (
                plain().on_page().header("cookie", &format!("__Host-trip.session={owner}")),
                (401, "UNAUTHORIZED"),
            ),
            (plain().on_page().session("hub-other"), (409, "GAME_ACCOUNT_REQUIRED")),
        ] {
            // Without a cookie, a page of this site is not needed to find out that nobody is signed in.
            assert_eq!(refusal(&server.send(&request).await), expected, "{place}");
        }
        if method != Method::GET {
            for request in [
                plain().session(&owner),
                plain().session(&owner).header("origin", "https://evil.example.test"),
            ] {
                assert_eq!(refusal(&server.send(&request).await), (403, "FORBIDDEN"), "{place}");
            }
        }
        if is_about_one_folder(&path) {
            let foreign = server.send(&plain().on_page().session(&stranger)).await;
            assert_eq!(refusal(&foreign), (404, "IR_FOLDER_NOT_FOUND"), "{place}");
            let malformed = path.replace(&folder, "uf_x");
            let malformed = with_body(request(method.clone(), &malformed, &owner));
            let malformed = server.send(&malformed).await;
            assert_eq!(refusal(&malformed), (400, "VALIDATION_ERROR"), "{place}");
            assert_eq!(malformed.body["error"]["details"], json!({ "field": "folderId" }), "{place}");
        }
        if !body.is_null() {
            for text in ["", "{", "[]", "null", "{}"] {
                let broken = request(method.clone(), &path, &owner).json(Value::Null).text(text);
                assert_eq!(refusal(&server.send(&broken).await), (400, "VALIDATION_ERROR"), "{place} {text}");
            }
        }
    }
    let foreign = server
        .send(&request(Method::PUT, &path("order", ""), &stranger).json(json!({ "folder_ids": [folder] })))
        .await;
    assert_eq!(foreign.body["error"]["details"], json!({ "reason": "set_mismatch" }));
    assert_eq!(server.send(&Request::get(FOLDERS).session(&stranger)).await.body["data"], json!([]));

    // Nothing of that has changed the folder, and everything works for its player, also when they came through the hub.
    let listed = server.send(&Request::get(FOLDERS).session("hub-owner")).await;
    assert_eq!(listed.body["data"][0]["name"], "mine");
    assert_eq!(listed.body["data"][0]["item_count"], 0);
    for (method, path, body) in addresses(&folder) {
        if path == self::path("order", "") {
            continue;
        }
        let expected = match method {
            Method::DELETE => 204,
            Method::POST if path == FOLDERS => 201,
            _ => 200,
        };
        let sent = request(method.clone(), &path, "hub-owner");
        let answer = server.send(&if body.is_null() { sent } else { sent.json(body) }).await;
        assert_eq!(answer.status, expected, "{method} {path} {}", answer.body);
        assert_eq!(answer.headers["cache-control"], "private, no-store", "{method} {path}");
    }
    server.stop().await;
}

#[tokio::test]
async fn only_the_player_reads_their_folders_in_the_game() {
    let server = GameServer::start("rbms_folder_game_access").await;
    let owner = server.sign_in("rbms-user-owner").await;
    let folder = create(&server, &owner, "mine").await;
    for path in ["/players/owner/folders".to_owned(), format!("/players/owner/folders/{folder}")] {
        for (request, expected) in [
            (Request::get(&path), (401, "UNAUTHORIZED")),
            (Request::get(&path).token("rbms_unknown"), (401, "UNAUTHORIZED")),
            (Request::get(&path).token("rbms_unknown").session(&owner), (401, "UNAUTHORIZED")),
            (
                Request::get(&path).header("cookie", &format!("__Host-trip.session={owner}")),
                (401, "UNAUTHORIZED"),
            ),
            (Request::get(&path).token(FREE_TOKEN), (403, "FORBIDDEN")),
            (Request::get(&path).session("hub-admin"), (403, "FORBIDDEN")),
            (Request::get(&path.replace("owner", "Owner")).token(OWNER_TOKEN), (403, "FORBIDDEN")),
            (Request::get(&path).token(OWNER_TOKEN), (200, "")),
            (Request::get(&path).session(&owner), (200, "")),
        ] {
            let answer = server.send(&request).await;
            assert_eq!(refusal(&answer), expected, "{path}");
            assert_eq!(answer.headers["cache-control"], "private, no-store");
        }
    }
    for (path, expected) in [
        (format!("/players/Kuro_neko/folders/{folder}"), (404, "IR_FOLDER_NOT_FOUND")),
        (format!("/players/Kuro_neko/folders/{UNKNOWN_ID}"), (404, "IR_FOLDER_NOT_FOUND")),
        ("/players/Kuro_neko/folders/rating_counted".to_owned(), (404, "IR_FOLDER_NOT_FOUND")),
        ("/players/Kuro_neko/folders/rating_other".to_owned(), (400, "VALIDATION_ERROR")),
    ] {
        assert_eq!(
            refusal(&server.send(&Request::get(&path).token(FREE_TOKEN)).await),
            expected,
            "{path}"
        );
    }
    server.stop().await;
}

/// The folder of the contract is stored as it is, together with the chart that was made for its player.
#[tokio::test]
async fn answers_the_game_as_agreed() {
    let server = GameServer::start("rbms_folder_contract").await;
    let contract = CONTRACT.replace("https://example.test", PUBLIC_URL);
    let expected: Value = serde_json::from_str(&contract).unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let id = text(&expected["id"]);
    sqlx::query("INSERT INTO rbms_user_folder (id, account_id, name, description, item_count, updated_at) VALUES (?, 'rbms-user-owner', ?, ?, 2, ?)")
        .bind(&id)
        .bind(text(&expected["name"]))
        .bind(text(&expected["description"]))
        .bind(expected["updated_at"].as_i64().unwrap())
        .execute(server.database())
        .await
        .unwrap();
    for (position, item) in (0..).zip(expected["items"].as_array().unwrap()) {
        sqlx::query("INSERT INTO rbms_user_folder_item (folder_id, md5, sha256, title, artist, note, position) VALUES (?, ?, NULLIF(?, ''), ?, ?, ?, ?)")
            .bind(&id)
            .bind(text(&item["md5"]))
            .bind(text(&item["sha256"]))
            .bind(text(&item["title"]))
            .bind(text(&item["artist"]))
            .bind(text(&item["note"]))
            .bind(position)
            .execute(server.database())
            .await
            .unwrap();
    }
    // The second chart was made for somebody else, who is not named.
    for (id, account, item) in [
        ("tc_0123456789abcdef0123456789abcdef", "rbms-user-owner", 0),
        ("tc_ffffffffffffffffffffffffffffffff", "rbms-user-free", 1),
    ] {
        sqlx::query(
            "INSERT INTO rbms_training_chart (id, account_id, md5, sha256, title, play_level, bpm, note_count, length_ms, generator_version,
                 spec, request, profile_snapshot, bms, provider, model, created_at)
             VALUES (?, ?, ?, REPEAT('0', 64), '', 1, 1, 1, 1, 1, '{}', '{}', '{}', '', '', '', 0)",
        )
        .bind(id)
        .bind(account)
        .bind(text(&expected["items"][item]["md5"]))
        .execute(server.database())
        .await
        .unwrap();
    }

    let detail = server
        .send(&Request::get(&format!("/players/owner/folders/{id}")).token(OWNER_TOKEN))
        .await;
    assert_eq!(detail.body, expected);
    assert_eq!(detail.headers["content-type"], "application/json");
    let folder: FolderOfGame = serde_json::from_value(detail.body).unwrap();
    let SummaryOfGame {
        is_public,
        position,
        item_count,
        ..
    } = folder.summary;
    assert_eq!((is_public, position, item_count, folder.items.len()), (false, 0, 2, 2));
    let first = &folder.items[0];
    assert_eq!(
        first.download_url,
        format!("{PUBLIC_URL}/api/training/tc_0123456789abcdef0123456789abcdef/chart.zip")
    );
    assert_eq!((first.artist.as_str(), first.note.as_str()), ("R-BMS", "trill"));
    let second = &folder.items[1];
    assert_eq!(
        (second.md5.len(), &*second.sha256, &*second.title, &*second.download_url),
        (32, "", "Example", "")
    );

    // The pages get the same in their envelope.
    let page = server.send(&Request::get(&path(&id, "")).session("hub-owner")).await;
    assert_eq!(page.body, json!({ "success": true, "data": expected }));
    assert_eq!(page.headers["content-type"], "application/json");

    let index = server.send(&Request::get("/players/owner/folders").token(OWNER_TOKEN)).await;
    let mut summary = expected;
    summary.as_object_mut().unwrap().remove("items");
    assert_eq!(index.body, json!({ "folders": [summary] }));
    let index: IndexOfGame = serde_json::from_value(index.body).unwrap();
    let own = &index.folders[0];
    assert_eq!((&own.id, &*own.name, own.updated_at), (&id, "Training", 1_793_750_400_000));
    assert_eq!(own.description, "Training charts R-BMS made for you");
    server.stop().await;
}

/// Somebody with a result on a chart of a table also gets the two folders that the server makes, after their own ones.
#[tokio::test]
async fn adds_the_rating_folders_in_the_game() {
    let server = GameServer::start("rbms_folder_rating").await;
    let table = server.rbms().bundled_table().unwrap();
    let rated = table.entries.iter().find(|entry| entry.level == "1").unwrap();
    for statement in [
        "UPDATE rbms_chart SET md5 = ? WHERE sha256 = REPEAT('ab', 32)",
        "INSERT INTO rbms_chart_best (account_id, chart_sha256, scratch_auto, clear, assist_grade, ex_score, minbp, score_id, updated_at)
         SELECT 'rbms-user-owner', REPEAT('ab', 32), 0, 6, 0, 1800, 3, 'sc_seed-owner-2', '2026-01-01' FROM DUAL WHERE ? <> ''",
    ] {
        sqlx::query(statement).bind(&rated.md5).execute(server.database()).await.unwrap();
    }
    let own = create(&server, "hub-owner", "mine").await;

    let index = server.send(&Request::get("/players/owner/folders").token(OWNER_TOKEN)).await;
    let index: IndexOfGame = serde_json::from_value(index.body).unwrap();
    let ids: Vec<_> = index.folders.iter().map(|folder| folder.id.as_str()).collect();
    assert_eq!(ids, [&own, "rating_counted", "rating_candidates"]);
    assert!((0..3).eq(index.folders.iter().map(|folder| folder.position)));
    for listed in &index.folders[1..] {
        let detail = server
            .send(&Request::get(&format!("/players/owner/folders/{}", listed.id)).token(OWNER_TOKEN))
            .await;
        assert_eq!(detail.headers["cache-control"], "private, no-store");
        let folder: FolderOfGame = serde_json::from_value(detail.body).unwrap();
        assert_eq!(folder.summary.updated_at, listed.updated_at);
        assert_eq!(folder.summary.name, listed.name);
        assert_eq!(folder.items.len(), usize::try_from(listed.item_count).unwrap());
    }
    assert!(index.folders[1].name.starts_with("RATING "));
    let counted = server
        .send(&Request::get("/players/owner/folders/rating_counted").token(OWNER_TOKEN))
        .await;
    assert_eq!(counted.body["items"][0]["md5"], rated.md5.as_str());

    // The pages do not know them.
    let listed = server.send(&Request::get(FOLDERS).session("hub-owner")).await;
    assert_eq!(listed.body["data"].as_array().unwrap().len(), 1);
    let removed = server
        .send(&request(Method::DELETE, &path("rating_counted", ""), "hub-owner"))
        .await;
    assert_eq!(refusal(&removed), (400, "VALIDATION_ERROR"));
    server.stop().await;
}

#[tokio::test]
async fn keeps_the_folders_of_a_player_in_order() {
    let server = GameServer::start("rbms_folder_order").await;
    let owner = &server.sign_in("rbms-user-owner").await;
    let created = server
        .send(&request(Method::POST, FOLDERS, owner).json(json!({ "name": " 연습 12단 ", "description": "하루 한 판" })))
        .await;
    assert_eq!(created.status, 201);
    let first = created.body["data"].clone();
    let expected = json!({
        "id": first["id"], "name": "연습 12단", "description": "하루 한 판", "is_public": false, "position": 0, "item_count": 0,
        "updated_at": first["updated_at"],
    });
    assert_eq!(first.to_string(), expected.to_string());
    let first = first["id"].as_str().unwrap();
    let (second, third) = (&create(&server, owner, "b").await, &create(&server, owner, "c").await);

    // The database takes these for the same name.
    let taken = server
        .send(&request(Method::POST, FOLDERS, owner).json(json!({ "name": "B" })))
        .await;
    assert_eq!(refusal(&taken), (409, "IR_FOLDER_NAME_TAKEN"));
    let taken = server
        .send(&request(Method::PATCH, &path(second, ""), owner).json(json!({ "name": "c" })))
        .await;
    assert_eq!(refusal(&taken), (409, "IR_FOLDER_NAME_TAKEN"));
    // Its own name is not taken.
    let renamed = server
        .send(&request(Method::PATCH, &path(second, ""), owner).json(json!({ "name": "B", "description": "memo" })))
        .await;
    assert_eq!(
        (renamed.status, &renamed.body["data"]["name"], &renamed.body["data"]["description"]),
        (200, &json!("B"), &json!("memo"))
    );

    let order = |ids: Value| request(Method::PUT, &path("order", ""), owner).json(json!({ "folder_ids": ids }));
    for ids in [
        json!([]),
        json!([first, second]),
        json!([first, first, second]),
        json!([first, second, UNKNOWN_ID]),
    ] {
        let refused = server.send(&order(ids)).await;
        assert_eq!(refusal(&refused), (400, "VALIDATION_ERROR"));
        assert_eq!(refused.body["error"]["details"], json!({ "reason": "set_mismatch" }));
    }
    let ordered = server.send(&order(json!([third, second, first]))).await;
    let names = |answer: &Answer| {
        let folders = answer.body["data"].as_array().unwrap().iter();
        folders
            .map(|folder| (folder["name"].as_str().unwrap().to_owned(), folder["position"].as_i64().unwrap()))
            .collect::<Vec<_>>()
    };
    let expected = |names: &[&str]| {
        (0..)
            .zip(names)
            .map(|(position, name)| ((*name).to_owned(), position))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&ordered), expected(&["c", "B", "연습 12단"]));

    let removed = server.send(&request(Method::DELETE, &path(third, ""), owner)).await;
    assert_eq!((removed.status, removed.body), (204, Value::Null));
    assert_eq!(
        refusal(&server.send(&request(Method::DELETE, &path(third, ""), owner)).await),
        (404, "IR_FOLDER_NOT_FOUND")
    );
    assert_eq!(
        names(&server.send(&Request::get(FOLDERS).session(owner)).await),
        expected(&["B", "연습 12단"])
    );
    server.stop().await;
}

#[tokio::test]
async fn changes_the_charts_of_a_folder() {
    let server = GameServer::start("rbms_folder_items").await;
    let owner = &server.sign_in("rbms-user-owner").await;
    let table = server.rbms().bundled_table().unwrap();
    let listed = &table.entries[0];
    let folder = &create(&server, owner, "main").await;
    create(&server, owner, "taken").await;
    let change = async |method: Method, rest: &str, body: Value| server.send(&request(method, &path(folder, rest), owner).json(body)).await;
    let read = async || server.send(&Request::get(&path(folder, "")).session(owner)).await.body["data"].clone();

    let sent = json!({ "items": [
        { "md5": md5("AB").get(..32), "title": "보낸 제목", "note": " 오른손 " },
        { "md5": listed.md5, "title": "보낸 제목", "artist": "보낸 작곡가", "sha256": "" },
        { "md5": md5("c"), "sha256": "C".repeat(64), "title": "a\nb", "artist": "x".repeat(300) },
        { "md5": md5("c") },
    ] });
    let added = change(Method::POST, "/items", sent).await;
    assert_eq!(added.status, 200, "{}", added.body);
    let updated_at = added.body["data"]["updated_at"].as_i64().unwrap();
    let expected = json!({ "added": 3, "removed": 0, "skipped": 1, "item_count": 3, "updated_at": updated_at });
    assert_eq!(added.body["data"].to_string(), expected.to_string());
    let stored = read().await;
    assert_eq!(
        stored["items"],
        json!([
            { "md5": "ab".repeat(16), "sha256": "ab".repeat(32), "title": "첫 곡", "artist": "작곡가", "note": "오른손" },
            { "md5": listed.md5, "sha256": "", "title": listed.title, "artist": listed.artist, "note": "" },
            { "md5": md5("c"), "sha256": "c".repeat(64), "title": "ab", "artist": "x".repeat(200), "note": "" },
        ])
    );
    assert_eq!((&stored["item_count"], &stored["updated_at"]), (&json!(3), &json!(updated_at)));

    for (chart, folders) in [(md5("C"), json!([folder])), (md5("d"), json!([]))] {
        let found = server.send(&Request::get(&path("containing/", &chart)).session(owner)).await;
        assert_eq!(found.body, json!({ "success": true, "data": folders }));
    }
    let malformed = server.send(&Request::get(&path("containing/", "x")).session(owner)).await;
    assert_eq!(
        (malformed.status, &malformed.body["error"]["details"]),
        (400, &json!({ "field": "md5" }))
    );

    // Nothing of a change that comes too late or has a taken name is stored.
    let late = json!({ "items": [], "base_updated_at": updated_at - 1, "name": "late" });
    assert_eq!(refusal(&change(Method::PUT, "/items", late).await), (409, "IR_FOLDER_CONFLICT"));
    let taken = json!({ "items": [], "base_updated_at": updated_at, "name": "Taken" });
    assert_eq!(refusal(&change(Method::PUT, "/items", taken).await), (409, "IR_FOLDER_NAME_TAKEN"));
    assert_eq!(read().await, stored);

    // Charts that stay keep their description, but not their note.
    let content = json!({ "items": [
        { "md5": md5("c"), "title": "다른 제목", "note": "왼손" }, { "md5": md5("d"), "title": "새 곡" }, { "md5": "ab".repeat(16) }, { "md5": md5("d") },
    ], "base_updated_at": updated_at, "name": "renamed", "description": "with charts" });
    let replaced = change(Method::PUT, "/items", content).await.body["data"].clone();
    let counts = ["added", "removed", "skipped", "item_count"].map(|name| replaced[name].as_i64().unwrap());
    assert_eq!(counts, [1, 1, 1, 3]);
    assert!(replaced["updated_at"].as_i64().unwrap() > updated_at);
    let stored = read().await;
    assert_eq!(
        (&stored["name"], &stored["description"], &stored["updated_at"]),
        (&json!("renamed"), &json!("with charts"), &replaced["updated_at"])
    );
    let items: Vec<_> = stored["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| [&item["title"], &item["note"]])
        .collect();
    assert_eq!(items, [["ab", "왼손"], ["새 곡", ""], ["첫 곡", ""]]);

    let removed = change(Method::POST, "/items/remove", json!({ "md5s": [md5("D"), md5("d"), md5("e")] }))
        .await
        .body["data"]
        .clone();
    let counts = ["added", "removed", "skipped", "item_count"].map(|name| removed[name].as_i64().unwrap());
    assert_eq!(counts, [0, 1, 0, 2]);
    let emptied = change(Method::PUT, "/items", json!({ "items": [] })).await.body["data"].clone();
    assert_eq!((&emptied["removed"], &emptied["item_count"]), (&json!(2), &json!(0)));
    assert_eq!(read().await["name"], "renamed");
    server.stop().await;
}

#[tokio::test]
async fn limits_how_often_and_how_much() {
    let server = GameServer::start("rbms_folder_quota").await;
    let (owner, stranger) = (&server.sign_in("rbms-user-owner").await, &server.sign_in("rbms-user-free").await);
    let folder = &create(&server, stranger, "large").await;
    let too_large = request(Method::PUT, &path(folder, "/items"), stranger).json(json!({ "more": "x".repeat(512 * 1024) }));
    assert_eq!(refusal(&server.send(&too_large).await), (413, "IR_PAYLOAD_TOO_LARGE"));
    // As large as the editor can make it. This is read in the background.
    let items: Vec<_> = (0..2000)
        .map(|number| json!({ "md5": format!("{number:032x}"), "sha256": format!("{number:064x}"), "title": "가".repeat(20) }))
        .collect();
    let largest = request(Method::PUT, &path(folder, "/items"), stranger).json(json!({ "items": items }));
    let stored = server.send(&largest).await;
    assert_eq!((stored.status, &stored.body["data"]["added"]), (200, &json!(2000)));
    let read = server
        .send(&Request::get(&format!("/players/Kuro_neko/folders/{folder}")).token(FREE_TOKEN))
        .await;
    let read: FolderOfGame = serde_json::from_value(read.body).unwrap();
    assert!((0..2000).eq(read.items.iter().map(|item| usize::from_str_radix(&item.md5, 16).unwrap())));

    // The pages and the game share what is read, and every change counts, even one that is refused.
    let empty = request(Method::POST, FOLDERS, owner).json(json!({ "name": "" }));
    for _ in 0..60 {
        assert_eq!(server.send(&empty).await.status, 400);
    }
    let refused = server.send(&empty).await;
    assert_eq!(refusal(&refused), (429, "RATE_LIMITED"));
    assert!(refused.headers.contains_key("retry-after"));
    for number in 0..120 {
        let request = if number % 2 == 0 {
            Request::get(FOLDERS).session(owner)
        } else {
            Request::get("/players/owner/folders").token(OWNER_TOKEN)
        };
        assert_eq!(server.send(&request).await.status, 200);
    }
    for request in [
        Request::get(FOLDERS).session(owner),
        Request::get("/players/owner/folders").token(OWNER_TOKEN),
    ] {
        assert_eq!(refusal(&server.send(&request).await), (429, "RATE_LIMITED"));
    }
    assert_eq!(server.send(&Request::get(FOLDERS).session(stranger)).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn many_changes_of_one_player_leave_room_for_others() {
    let server = GameServer::start("rbms_folder_crowd").await;
    let owner = &server.sign_in("rbms-user-owner").await;
    let folder = &create(&server, owner, "busy").await;
    // While this keeps the lock, no change of the owner can end.
    let mut other = server.database().begin().await.unwrap();
    sqlx::query("SELECT id FROM rbms_account WHERE id = 'rbms-user-owner' FOR UPDATE")
        .execute(&mut *other)
        .await
        .unwrap();
    let save = request(Method::PUT, &path(folder, "/items"), owner).json(json!({ "items": [{ "md5": md5("a") }] }));
    let saves = join_all((0..40).map(|_| server.send(&save)));
    let run = json!({
        "chart": { "md5": md5("e"), "sha256": "e".repeat(64), "title": "title" },
        "player": { "id": "Kuro_neko" },
        "mode": "BEAT_7K",
        "clear": "Normal",
        "ex_score": 1000,
        "judge": { "pgreat": 0, "great": 1000, "good": 0, "bad": 0, "poor": 0, "miss": 0, "fast": 0, "slow": 0, "combobreak": 0 },
        "total_notes": 1000,
        "options": { "gauge": "Normal", "random": "Off", "scratch_auto": false, "lntype": 0, "input_device": "keyboard", "assist": [] },
        "played_at": 1_790_000_000_000_i64,
    });
    let others = async {
        sleep(Duration::from_millis(500)).await;
        let submitted = server.send(&Request::post("/scores").token(FREE_TOKEN).json(run)).await;
        let listed = server.send(&Request::get("/players/Kuro_neko/folders").token(FREE_TOKEN)).await;
        other.rollback().await.unwrap();
        (submitted, listed)
    };
    let (saves, (submitted, listed)) = tokio::join!(saves, others);
    assert_eq!((submitted.status, listed.status), (201, 200), "{} {}", submitted.body, listed.body);
    let statuses: Vec<_> = saves.iter().map(|answer| answer.status).collect();
    assert!(statuses.iter().all(|status| matches!(status, 200 | 503)), "{statuses:?}");
    assert!(statuses.contains(&200));
    server.stop().await;
}
