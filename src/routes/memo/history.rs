use axum::{extract::State, http::StatusCode};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{History, HistoryQuery, Memo, Restoration, Version, VersionDetail, VersionName, Written},
    response::Success,
};

#[derive(Serialize)]
pub struct Text {
    markdown: String,
}

#[derive(Serialize)]
pub struct Deleted {
    id: Uuid,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidQuery(query): ValidQuery<HistoryQuery>,
) -> Result<Success<History>> {
    memo.history(&user.id, page_id, query).await.map(Success)
}

pub async fn versions(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidQuery(query): ValidQuery<HistoryQuery>,
) -> Result<Success<History>> {
    memo.versions(&user.id, page_id, query).await.map(Success)
}

pub async fn add(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(name): ValidJson<VersionName>,
) -> Result<(StatusCode, Success<Version>)> {
    let version = memo.add_version(&user.id, page_id, name).await?;
    Ok((StatusCode::CREATED, Success(version)))
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, id)): Id<(Uuid, Uuid)>,
) -> Result<Success<VersionDetail>> {
    memo.version_detail(&user.id, page_id, id).await.map(Success)
}

pub async fn markdown(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, id)): Id<(Uuid, Uuid)>,
) -> Result<Success<Text>> {
    let markdown = memo.version_markdown(&user.id, page_id, id).await?;
    Ok(Success(Text { markdown }))
}

pub async fn rename(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, id)): Id<(Uuid, Uuid)>,
    ValidJson(name): ValidJson<VersionName>,
) -> Result<Success<Version>> {
    memo.rename_version(&user.id, page_id, id, name).await.map(Success)
}

pub async fn remove(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, id)): Id<(Uuid, Uuid)>,
) -> Result<Success<Deleted>> {
    memo.delete_version(&user.id, page_id, id).await?;
    Ok(Success(Deleted { id }))
}

pub async fn restore(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, id)): Id<(Uuid, Uuid)>,
    ValidJson(restoration): ValidJson<Restoration>,
) -> Result<Success<Written>> {
    memo.restore_version(&user.id, page_id, id, restoration).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
    use serde_json::{Value, json};
    use sqlx::{query, query_scalar};

    use crate::{
        routes::memo::tests::{create, id, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    async fn text(server: &TestServer, page: &str) -> String {
        let markdown = read(server, &format!("/pages/{page}/markdown")).await["markdown"].clone();
        markdown.as_str().unwrap().trim_end().to_owned()
    }

    async fn change(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let answer = send(server, method, Actor::User, path, &body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    #[tokio::test]
    async fn brings_back_what_a_page_was_like() {
        let server = start("memo_versions").await;
        let page = create(&server, json!({ "title": "여행", "markdown": "여권\n\n환전\n\n- [ ] 숙소" })).await;
        let versions = format!("/pages/{page}/versions");
        let first = post(&server, &versions, json!({ "name": "처음" })).await;
        assert_eq!(
            (&first["name"], &first["reason"], &first["revision"]),
            (&json!("처음"), &json!("manual"), &json!(1))
        );
        let blocks = read(&server, &format!("/pages/{page}/blocks")).await;
        let exchange = blocks[1]["id"].as_str().unwrap().to_owned();

        change(&server, Method::DELETE, &format!("/pages/{page}/blocks/{exchange}"), json!({})).await;
        change(
            &server,
            Method::PATCH,
            &format!("/pages/{page}/markdown"),
            json!({ "append": "비행기" }),
        )
        .await;
        change(&server, Method::PATCH, &format!("/pages/{page}"), json!({ "title": "오사카 여행" })).await;
        let path = format!("{versions}/{}", first["id"].as_str().unwrap());
        assert_eq!(
            read(&server, &format!("{path}/markdown")).await["markdown"],
            "여권\n\n환전\n\n- [ ] 숙소\n"
        );
        assert!(
            read(&server, &path).await["update"]
                .as_str()
                .is_some_and(|update| update.len() > 10)
        );

        // One block comes back alone.
        post(&server, &format!("{path}/restore"), json!({ "blockId": exchange })).await;
        assert_eq!(text(&server, &page).await, "여권\n\n- [ ] 숙소\n\n비행기\n\n환전");
        assert_eq!(read(&server, &format!("/pages/{page}")).await["title"], "오사카 여행");
        let request = json!({ "id": id() });
        let restored = post(&server, &format!("{path}/restore"), request.clone()).await;
        assert_eq!(text(&server, &page).await, "여권\n\n환전\n\n- [ ] 숙소");
        assert_eq!(read(&server, &format!("/pages/{page}")).await["title"], "여행");
        assert_eq!(
            post(&server, &format!("{path}/restore"), request).await["revision"],
            restored["revision"]
        );

        // What it was before that can come back as well.
        let list = read(&server, &versions).await;
        let before = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|version| version["reason"] == "restore")
            .unwrap();
        assert_eq!(before["title"], "오사카 여행");
        change(&server, Method::PATCH, &path, json!({ "name": null })).await;
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(
            refusal(&server, Method::GET, &path, json!({})).await,
            refused(404, "MEMO_VERSION_NOT_FOUND")
        );
        let foreign = server.get(Actor::Admin, &format!("/api/memo{versions}")).await;
        assert_eq!(foreign.status, StatusCode::NOT_FOUND);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_who_has_done_what() {
        let server = start("memo_history").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "일" })).await;
        let page = create(&server, json!({ "title": "회의" })).await;
        for title in ["주간 회의", "월간 회의"] {
            change(&server, Method::PATCH, &format!("/pages/{page}"), json!({ "title": title })).await;
        }
        post(&server, &format!("/pages/{page}/move"), json!({ "parentId": folder })).await;
        for line in ["안건", "결론"] {
            post(&server, &format!("/pages/{page}/blocks"), json!({ "markdown": line })).await;
        }
        let json_headers = || HeaderMap::from_iter([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))]);
        let issue = json!({ "name": "에이전트", "permissions": ["own:memo:write"] })
            .to_string()
            .into_bytes();
        let issued = server
            .request_with(Method::POST, Actor::User, "/api/auth/token", json_headers(), issue)
            .await;
        let token = issued.body["data"]["token"].as_str().unwrap();
        let mut headers = json_headers();
        headers.insert(header::AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        let body = json!({ "markdown": "프로그램이 쓴 줄" }).to_string().into_bytes();
        let path = format!("/api/memo/pages/{page}/blocks");
        let answer = server.request_with(Method::POST, Actor::Nobody, &path, headers, body).await;
        assert!(answer.status.is_success(), "{}", answer.body);

        let history = read(&server, &format!("/pages/{page}/history")).await;
        let activities: Vec<_> = history["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["type"] == "activity")
            .collect();
        let kinds: Vec<_> = activities
            .iter()
            .map(|activity| (activity["kind"].as_str().unwrap(), activity["source"].as_str().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("edited", "token"),
                ("edited", "app"),
                ("moved", "app"),
                ("renamed", "app"),
                ("created", "app")
            ]
        );
        assert_eq!(activities[3]["details"], json!({ "from": "회의", "to": "월간 회의" }));
        assert_eq!(activities[2]["details"]["to"], json!(folder));
        assert_eq!(activities[0]["tokenName"], "에이전트");
        let first = read(&server, &format!("/pages/{page}/history?limit=1")).await;
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        assert!(first["nextCursor"].is_string());
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_an_archive_and_empties_the_trash() {
        let server = start("memo_archive").await;
        let database = &server.state.database;
        query("DELETE FROM memo_space").execute(database).await.unwrap();
        let folder = create(&server, json!({ "kind": "folder", "title": "지난 일" })).await;
        let page = create(&server, json!({ "parentId": folder, "title": "보고서", "markdown": "내용" })).await;
        let titles = async |path: &str| -> Vec<String> {
            let list = read(&server, path).await["items"].as_array().unwrap().clone();
            list.iter().map(|page| page["title"].as_str().unwrap().to_owned()).collect()
        };
        post(&server, &format!("/pages/{folder}/archive"), json!({})).await;
        assert_eq!(titles("/pages").await, [""; 0]);
        assert_eq!(titles("/pages?view=archived").await, ["지난 일"]);
        assert_eq!(titles(&format!("/pages?parentId={folder}")).await, ["보고서"]);
        assert_eq!(text(&server, &page).await, "내용");
        post(&server, &format!("/pages/{folder}/unarchive"), json!({})).await;
        assert_eq!(titles("/pages").await, ["보고서"]);

        let path = format!("/pages/{folder}");
        assert_eq!(
            refusal(&server, Method::DELETE, &path, json!({})).await,
            refused(409, "MEMO_NOT_IN_TRASH")
        );
        let trashed = post(&server, &format!("{path}/trash"), json!({})).await;
        assert!(trashed["expiresAt"].is_string());
        assert_eq!(
            refusal(&server, Method::DELETE, &format!("/pages/{page}"), json!({})).await,
            refused(409, "MEMO_NOT_IN_TRASH")
        );
        let cursor = read(&server, "/changes").await["nextCursor"].as_str().unwrap().to_owned();
        assert_eq!(change(&server, Method::DELETE, &path, json!({})).await["pageCount"], 2);
        let deleted = read(&server, &format!("/changes?cursor={cursor}")).await["deleted"].clone();
        assert_eq!(deleted.as_array().unwrap().len(), 2);
        create(&server, json!({ "id": id(), "title": "다른 것" })).await;
        assert_eq!(change(&server, Method::DELETE, "/trash", json!({})).await["pageCount"], 0);

        // The trash shows something for 30 days. After that it only takes space, until the user empties the trash.
        let old = create(&server, json!({ "title": "오래된 것" })).await;
        let before = post(&server, &format!("/pages/{old}/trash"), json!({})).await;
        assert!(before["expiresAt"].as_str() > before["trashedAt"].as_str());
        assert_eq!(titles("/pages?view=trash").await, ["오래된 것"]);
        query("UPDATE memo_page SET trashed_at = NOW(3) - INTERVAL 31 DAY WHERE id = ?")
            .bind(&old)
            .execute(database)
            .await
            .unwrap();
        assert_eq!(titles("/pages?view=trash").await, [""; 0]);
        let counts = read(&server, "/bootstrap").await["counts"].clone();
        assert_eq!((&counts["trash"], &counts["expired"]), (&json!(0), &json!(1)));
        assert_eq!(change(&server, Method::DELETE, "/trash", json!({})).await["pageCount"], 1);
        assert_eq!(read(&server, "/bootstrap").await["counts"]["expired"], 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_fewer_versions_the_older_they_are() {
        let server = start("memo_old_versions").await;
        let database = &server.state.database;
        let page = create(&server, json!({ "title": "일기", "markdown": "오늘" })).await;
        let path = format!("/pages/{page}/versions");
        // What a client keeps when the writing stops. Asking again without a change makes no other.
        let last = post(&server, &path, json!({})).await;
        assert_eq!((&last["reason"], &last["name"]), (&json!("auto"), &json!(null)));
        assert_eq!(post(&server, &path, json!({})).await["id"], last["id"]);

        query(
            "INSERT INTO memo_version (id, page_id, reason, title, state, schema_version, revision, file_ids, created_at)
             SELECT UUID(), ?, 'auto', '', '', 1, 0, '[]', DATE(NOW()) - INTERVAL days DAY + INTERVAL minutes MINUTE
             FROM (SELECT 3 AS days, 600 AS minutes UNION SELECT 3, 610 UNION SELECT 3, 690 UNION SELECT 40, 600 UNION SELECT 40, 690
                   UNION SELECT 200, 600) AS old",
        )
        .bind(&page)
        .execute(database)
        .await
        .unwrap();
        change(
            &server,
            Method::PATCH,
            &format!("/pages/{page}/markdown"),
            json!({ "append": "내일" }),
        )
        .await;
        post(&server, &path, json!({})).await;
        let ages: Vec<i64> = query_scalar(
            "SELECT DATEDIFF(NOW(), created_at) FROM memo_version WHERE page_id = ? AND revision = 0 ORDER BY created_at DESC",
        )
        .bind(&page)
        .fetch_all(database)
        .await
        .unwrap();
        assert_eq!(ages, [3, 3, 40]);
        server.stop().await;
    }

    #[tokio::test]
    async fn catches_up_with_a_page_that_a_server_left_behind() {
        let server = start("memo_behind").await;
        let database = &server.state.database;
        let page = create(&server, json!({ "title": "밀린 것", "markdown": "찾을 말" })).await;
        let is_behind = || {
            query_scalar::<_, bool>("SELECT projection_version = 0 FROM memo_document WHERE page_id = ?")
                .bind(&page)
                .fetch_one(database)
        };
        query("UPDATE memo_document SET projection_version = 0 WHERE page_id = ?")
            .bind(&page)
            .execute(database)
            .await
            .unwrap();
        assert!(is_behind().await.unwrap());
        read(&server, &format!("/pages/{page}/document")).await;
        server.settle().await;
        assert!(!is_behind().await.unwrap());
        server.stop().await;
    }
}
