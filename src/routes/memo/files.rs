use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{File, FileChanges, FileDetail, FileList, FileQuery, LinkPreview, Memo, NewFile, PreparedFile},
    response::Success,
};

#[derive(Serialize)]
pub struct Deleted {
    id: Uuid,
}

#[derive(Deserialize, Validate)]
pub struct Link {
    #[garde(length(bytes, min = 1, max = 2048))]
    url: String,
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<FileQuery>,
) -> Result<Success<FileList>> {
    memo.files(&user.id, query).await.map(Success)
}

pub async fn show(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<FileDetail>> {
    memo.file(&user.id, id).await.map(Success)
}

pub async fn prepare(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewFile>,
) -> Result<(StatusCode, Success<PreparedFile>)> {
    let prepared = memo.prepare_file(&user.id, new).await?;
    Ok((StatusCode::CREATED, Success(prepared)))
}

pub async fn update(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<FileChanges>,
) -> Result<Success<File>> {
    memo.change_file(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Deleted>> {
    memo.delete_file(&user.id, id).await?;
    Ok(Success(Deleted { id }))
}

pub async fn preview_link(
    CurrentUser(_): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(link): ValidQuery<Link>,
) -> Result<Success<LinkPreview>> {
    memo.preview_link(&link.url).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::Method;
    use serde_json::{Value, json};
    use sqlx::query;
    use tokio::time::sleep;

    use crate::{
        routes::memo::tests::{create, id, post, read, refusal, refused, start},
        testing::{Actor, TestServer},
    };

    const ATTEMPTS: usize = 50;

    fn new_file(content: char, name: &str) -> Value {
        json!({ "id": id(), "name": name, "mimeType": "image/png", "sizeBytes": 3, "fileHash": content.to_string().repeat(64) })
    }

    async fn ids(server: &TestServer, query: &str) -> Vec<String> {
        let list = read(server, &format!("/files?{query}")).await;
        let ids = list["items"].as_array().unwrap().iter();
        ids.map(|file| file["id"].as_str().unwrap().to_owned()).collect()
    }

    /// What a text has is only known a moment after it was written.
    async fn wait_for_ids(server: &TestServer, query: &str, expected: &[&str]) {
        for _ in 0..ATTEMPTS {
            if ids(server, query).await == expected {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(ids(server, query).await, expected, "{query}");
    }

    #[tokio::test]
    async fn knows_which_pages_show_a_file() {
        let server = start("memo_files").await;
        let database = &server.state.database;
        let picture = post(&server, "/files/prepare", new_file('a', "숙소.png")).await;
        let (picture_id, asset_id) = (
            picture["file"]["id"].as_str().unwrap(),
            picture["upload"]["assetId"].as_i64().unwrap(),
        );
        assert_eq!(
            (&picture["file"]["kind"], &picture["file"]["status"]),
            (&json!("image"), &json!("preparing"))
        );
        assert_eq!(read(&server, &format!("/files/{picture_id}")).await["url"], Value::Null);
        query("UPDATE cloud_assets SET upload_status = 'ready', storage_tiers = 'L1', upload_token = NULL WHERE id = ?")
            .bind(asset_id)
            .execute(database)
            .await
            .unwrap();

        // The same content is not sent again.
        let mut drawing = new_file('a', "그림.png");
        drawing["kind"] = json!("drawing");
        let drawing = post(&server, "/files/prepare", drawing).await;
        assert_eq!((&drawing["upload"], &drawing["file"]["status"]), (&Value::Null, &json!("ready")));
        let drawing_id = drawing["file"]["id"].as_str().unwrap();
        let detail = read(&server, &format!("/files/{drawing_id}")).await;
        assert!(detail["url"].as_str().is_some_and(|url| !url.is_empty()));

        // Files belong to texts, and those of memos are not in the drive.
        assert_eq!(ids(&server, "").await, [""; 0]);
        let late = new_file('d', "늦은 그림.png");
        let trip = create(&server, json!({ "title": "여행" })).await;
        let markdown = format!(
            "![숙소](/app/f/{picture_id})\n\n![](/app/f/{})\n\n![](/app/f/{drawing_id})",
            late["id"].as_str().unwrap()
        );
        post(&server, &format!("/pages/{trip}/blocks"), json!({ "markdown": markdown })).await;
        wait_for_ids(&server, &format!("pageId={trip}&kind=image"), &[picture_id]).await;
        let digest = json!({ "taskCount": 0, "doneCount": 0, "fileCount": 3, "imageId": picture_id });
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["digest"], digest);
        // Another device was offline when it has put this into the text.
        let late = post(&server, "/files/prepare", late).await["file"].clone();
        assert_eq!(late["pageIds"], json!([trip]));
        assert_eq!(
            refusal(
                &server,
                Method::DELETE,
                &format!("/files/{}", late["id"].as_str().unwrap()),
                json!({})
            )
            .await
            .0,
            200
        );
        assert_eq!(ids(&server, "limit=1").await.len(), 1);
        assert_eq!(ids(&server, "").await.len(), 2);
        assert_eq!(read(&server, &format!("/files/{picture_id}")).await["pageIds"], json!([trip]));
        let assets = server.get(Actor::User, "/api/drive/assets").await;
        assert!(!assets.body.to_string().contains("숙소.png"), "{}", assets.body);

        let changes = json!({ "name": "호텔.png", "text": "환영합니다", "transcript": [{ "startMs": 0, "endMs": 900, "text": "네" }] });
        let path = format!("/files/{picture_id}");
        assert_eq!(refusal(&server, Method::PATCH, &path, changes).await, (200, String::new()));
        let detail = read(&server, &path).await;
        assert_eq!(
            (&detail["name"], &detail["text"], &detail["hasText"]),
            (&json!("호텔.png"), &json!("환영합니다"), &json!(true))
        );

        // The content stays as long as something has it.
        let left = async || {
            let count = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM cloud_assets WHERE id = ?").bind(asset_id);
            count.fetch_one(database).await.unwrap()
        };
        assert_eq!(refusal(&server, Method::DELETE, &path, json!({})).await, (200, String::new()));
        assert_eq!(left().await, 1);
        assert_eq!(
            refusal(&server, Method::DELETE, &path, json!({})).await,
            refused(404, "MEMO_FILE_NOT_FOUND")
        );
        post(&server, &format!("/pages/{trip}/trash"), json!({})).await;
        assert_eq!(ids(&server, "").await, [""; 0]);
        let path = format!("/files/{drawing_id}");
        assert_eq!(refusal(&server, Method::DELETE, &path, json!({})).await, (200, String::new()));
        assert_eq!(left().await, 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn gives_back_the_space_of_files_that_nothing_needs() {
        let server = start("memo_file_space").await;
        let database = &server.state.database;
        let prepare = async |content: char| {
            let file = post(&server, "/files/prepare", new_file(content, "a.png")).await;
            (
                file["file"]["id"].as_str().unwrap().to_owned(),
                file["upload"]["assetId"].as_i64().unwrap(),
            )
        };
        let is_left = async |(id, asset_id): &(String, i64)| -> (bool, bool) {
            let is_known = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM memo_file WHERE id = ?)").bind(id);
            let is_stored = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cloud_assets WHERE id = ? AND upload_status <> 'deleted' AND size_bytes > 0)",
            )
            .bind(asset_id);
            (
                is_known.fetch_one(database).await.unwrap(),
                is_stored.fetch_one(database).await.unwrap(),
            )
        };
        let (gone, shared, unused) = (prepare('1').await, prepare('2').await, prepare('3').await);
        let old = create(&server, json!({ "title": "지울 것" })).await;
        let kept = create(&server, json!({ "title": "남을 것" })).await;
        for (page, files) in [(&old, vec![&gone.0, &shared.0]), (&kept, vec![&shared.0])] {
            let lines: Vec<_> = files.iter().map(|id| format!("![](/app/f/{id})")).collect();
            post(&server, &format!("/pages/{page}/blocks"), json!({ "markdown": lines.join("\n\n") })).await;
        }
        wait_for_ids(&server, &format!("pageId={kept}"), &[&shared.0]).await;
        for _ in 0..ATTEMPTS {
            if ids(&server, &format!("pageId={old}")).await.len() == 2 {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }

        // In the trash they still take space. Emptying it gives that back at once.
        post(&server, &format!("/pages/{old}/trash"), json!({})).await;
        assert_eq!(is_left(&gone).await, (true, true));
        assert_eq!(refusal(&server, Method::DELETE, "/trash", json!({})).await.0, 200);
        let wait_until_gone = async |file: &(String, i64)| {
            for _ in 0..ATTEMPTS {
                if is_left(file).await == (false, false) {
                    return;
                }
                sleep(Duration::from_millis(100)).await;
            }
            panic!("{file:?} is left");
        };
        wait_until_gone(&gone).await;
        assert_eq!(is_left(&shared).await, (true, true));

        // What was in no text for long makes room when the user sends something else.
        assert_eq!(is_left(&unused).await, (true, true));
        query("UPDATE memo_file SET detached_at = NOW(3) - INTERVAL 31 DAY WHERE id = ?")
            .bind(&unused.0)
            .execute(database)
            .await
            .unwrap();
        prepare('4').await;
        wait_until_gone(&unused).await;
        assert_eq!(is_left(&shared).await, (true, true));
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_files_that_nobody_may_send() {
        let server = start("memo_file_mistakes").await;
        let invalid = refused(400, "VALIDATION_ERROR");
        for (name, value) in [
            ("fileHash", json!("abc")),
            ("sizeBytes", json!(0)),
            ("kind", json!("nothing")),
            ("name", json!("")),
        ] {
            let mut file = new_file('b', "a.png");
            file[name] = value;
            assert_eq!(refusal(&server, Method::POST, "/files/prepare", file).await, invalid, "{name}");
        }
        let file = post(&server, "/files/prepare", new_file('b', "a.png")).await["file"]["id"].clone();
        let path = format!("/api/memo/files/{}", file.as_str().unwrap());
        assert_eq!(server.get(Actor::Admin, &path).await.status, 404);
        let mut taken = new_file('c', "b.png");
        taken["id"] = file;
        let answer = crate::routes::memo::tests::send(&server, Method::POST, Actor::Admin, "/files/prepare", &taken).await;
        assert_eq!(
            (answer.status.as_u16(), &answer.body["error"]["code"]),
            (409, &json!("MEMO_ID_TAKEN"))
        );
        for address in ["http://127.0.0.1/a", "https://localhost/", "ftp://example.com/a", "nothing"] {
            let preview = read(&server, &format!("/link-preview?url={address}")).await;
            assert_eq!(preview["title"], Value::Null, "{address}");
        }
        server.stop().await;
    }
}
