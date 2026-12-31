use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{patch, post, put},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{limit_writing, live::show_presence};
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{
        Backlink, Block, BlockChanges, BlockConversion, BlockMove, ConvertedBlock, Memo, NewBlocks, NewText, NewUpdate, Receipt,
        StoredDocument, TextChanges, Written,
    },
    response::Success,
};

/// Clients that know more others than fit into an address leave this out and get everything.
const MAX_STATE_VECTOR_BYTES: usize = 4096;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct DocumentQuery {
    /// What the client has already, as Yjs writes it, in the kind of base64 that is made for addresses.
    #[garde(length(bytes, max = MAX_STATE_VECTOR_BYTES))]
    state_vector: Option<String>,
}

#[derive(Serialize)]
pub struct Markdown {
    markdown: String,
}

/// What people and programs write in a text.
pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/presence", post(show_presence))
        .route("/pages/{id}/document/updates", post(add_update))
        .route("/pages/{id}/blocks", post(insert_blocks))
        .route("/pages/{id}/blocks/move", post(move_blocks))
        .route("/pages/{id}/blocks/{blockId}", patch(change_block).delete(delete_block))
        .route("/pages/{id}/blocks/{blockId}/convert", post(convert_block))
        .route("/pages/{id}/markdown", put(replace_markdown).patch(change_markdown))
        .route_layer(from_fn_with_state(state.clone(), limit_writing))
}

pub async fn show(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidQuery(query): ValidQuery<DocumentQuery>,
) -> Result<Success<StoredDocument>> {
    memo.document(&user.id, page_id, query.state_vector.as_deref()).await.map(Success)
}

pub async fn add_update(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(update): ValidJson<NewUpdate>,
) -> Result<Success<Receipt>> {
    memo.add_update(&user.id, page_id, update).await.map(Success)
}

pub async fn blocks(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Vec<Block>>> {
    memo.blocks(&user.id, page_id).await.map(Success)
}

pub async fn insert_blocks(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewBlocks>,
) -> Result<Success<Written>> {
    memo.insert_blocks(&user.id, page_id, new).await.map(Success)
}

pub async fn change_block(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, block_id)): Id<(Uuid, String)>,
    ValidJson(changes): ValidJson<BlockChanges>,
) -> Result<Success<Written>> {
    memo.change_block(&user.id, page_id, block_id, changes).await.map(Success)
}

pub async fn delete_block(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, block_id)): Id<(Uuid, String)>,
) -> Result<Success<Written>> {
    memo.delete_block(&user.id, page_id, block_id).await.map(Success)
}

/// Makes a database of a table or a list.
pub async fn convert_block(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, block_id)): Id<(Uuid, String)>,
    ValidJson(conversion): ValidJson<BlockConversion>,
) -> Result<(StatusCode, Success<ConvertedBlock>)> {
    let converted = memo.convert_block(&user.id, page_id, block_id, conversion).await?;
    Ok((StatusCode::CREATED, Success(converted)))
}

pub async fn move_blocks(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(moved): ValidJson<BlockMove>,
) -> Result<Success<Written>> {
    memo.move_blocks(&user.id, page_id, moved).await.map(Success)
}

pub async fn replace_markdown(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewText>,
) -> Result<Success<Written>> {
    memo.replace_markdown(&user.id, page_id, new).await.map(Success)
}

pub async fn change_markdown(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(changes): ValidJson<TextChanges>,
) -> Result<Success<Written>> {
    memo.change_markdown(&user.id, page_id, changes).await.map(Success)
}

pub async fn markdown(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Markdown>> {
    let markdown = memo.markdown(&user.id, page_id).await?;
    Ok(Success(Markdown { markdown }))
}

pub async fn backlinks(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Vec<Backlink>>> {
    memo.backlinks(&user.id, page_id).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::Method;
    use base64::{
        Engine,
        prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
    };
    use serde_json::{Value, json};
    use tokio::time::sleep;
    use yrs::{
        Any, Doc, ReadTxn, Text, Transact, TransactionMut, Update, WriteTxn, Xml, XmlElementPrelim, XmlFragment, XmlFragmentRef,
        XmlTextPrelim,
        updates::{decoder::Decode, encoder::Encode},
    };

    use crate::{
        routes::memo::tests::{create, id, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    /// An editor on a device.
    struct Editor {
        doc: Doc,
        body: XmlFragmentRef,
    }

    impl Editor {
        fn new() -> Self {
            let doc = Doc::new();
            let body = doc.transact_mut().get_or_insert_xml_fragment("body");
            Self { doc, body }
        }

        /// Writes something, and returns what the hub has to know of it.
        fn write(&self, change: impl FnOnce(&mut TransactionMut<'_>, &XmlFragmentRef)) -> Value {
            let before = self.doc.transact().state_vector();
            change(&mut self.doc.transact_mut(), &self.body);
            let update = self.doc.transact().encode_state_as_update_v1(&before);
            json!({ "id": id(), "schemaVersion": 2, "update": BASE64_STANDARD.encode(update) })
        }

        fn paragraph(&self, block_id: &str, text: &str) -> Value {
            self.write(|transaction, body| {
                let paragraph = body.push_back(transaction, XmlElementPrelim::empty("paragraph"));
                paragraph.insert_attribute(transaction, "id", block_id);
                paragraph.push_back(transaction, XmlTextPrelim::new(text));
            })
        }

        /// Writes a paragraph that leads to another page.
        fn link(&self, block_id: &str, text: &str, page_id: &str) -> Value {
            self.write(|transaction, body| {
                let paragraph = body.push_back(transaction, XmlElementPrelim::empty("paragraph"));
                paragraph.insert_attribute(transaction, "id", block_id);
                let letters = paragraph.push_back(transaction, XmlTextPrelim::new(""));
                let link = Any::from_json(&json!({ "href": format!("/app/p/{page_id}") }).to_string()).unwrap();
                letters.insert_with_attributes(transaction, 0, text, [("link".into(), link)].into());
            })
        }

        /// Asks for what is missing here.
        async fn catch_up(&self, server: &TestServer, page: &str) -> u64 {
            let known = BASE64_URL_SAFE_NO_PAD.encode(self.doc.transact().state_vector().encode_v1());
            let document = read(server, &format!("/pages/{page}/document?stateVector={known}")).await;
            let update = BASE64_STANDARD.decode(document["update"].as_str().unwrap()).unwrap();
            self.doc.transact_mut().apply_update(Update::decode_v1(&update).unwrap()).unwrap();
            document["revision"].as_u64().unwrap()
        }
    }

    async fn texts(server: &TestServer, page: &str) -> Vec<String> {
        let blocks = read(server, &format!("/pages/{page}/blocks")).await;
        let blocks = blocks.as_array().unwrap().iter();
        blocks.map(|block| block["text"].as_str().unwrap().to_owned()).collect()
    }

    /// The tables follow after a pause.
    async fn wait_for_snippet(server: &TestServer, page: &str, snippet: &str) -> Value {
        for _ in 0..200 {
            let page = read(server, &format!("/pages/{page}")).await;
            if page["snippet"] == snippet {
                return page;
            }
            sleep(Duration::from_millis(25)).await;
        }
        panic!("the page never shows {snippet:?}");
    }

    #[tokio::test]
    async fn puts_together_what_two_devices_write() {
        let server = start("memo_document").await;
        let page = create(&server, json!({ "title": "장보기" })).await;
        let updates = format!("/pages/{page}/document/updates");
        let (phone, laptop) = (Editor::new(), Editor::new());
        assert_eq!(phone.catch_up(&server, &page).await, 0, "a new page is empty");

        let first = phone.paragraph("a", "우유");
        assert_eq!(post(&server, &updates, first.clone()).await["revision"], 1);
        assert_eq!(post(&server, &updates, laptop.paragraph("b", "달걀")).await["revision"], 2);
        assert_eq!(post(&server, &updates, first).await["revision"], 2, "the same again");
        assert_eq!(phone.catch_up(&server, &page).await, 2);
        assert_eq!(laptop.catch_up(&server, &page).await, 2);
        assert_eq!(phone.doc.transact().state_vector(), laptop.doc.transact().state_vector());

        let mut together = texts(&server, &page).await;
        let snippet = together.join(" ");
        together.sort();
        assert_eq!(together, ["달걀", "우유"]);
        let shown = wait_for_snippet(&server, &page, &snippet).await;
        assert_eq!(shown["documentRevision"], 2);
        // A short document is written as one piece again. Nobody notices.
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM memo_document_update")
            .fetch_one(&server.state.database)
            .await
            .unwrap();
        assert_eq!(left, 0);
        post(&server, &updates, phone.paragraph("c", "빵")).await;
        assert_eq!(texts(&server, &page).await.last().unwrap(), "빵");
        let markdown = read(&server, &format!("/pages/{page}/markdown")).await;
        assert_eq!(markdown["markdown"], format!("{}\n\n빵\n", snippet.replace(' ', "\n\n")));
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_other_devices_that_a_text_has_changed() {
        let server = start("memo_document_changes").await;
        let page = create(&server, json!({ "title": "일기" })).await;
        let cursor = read(&server, "/changes").await["nextCursor"].as_str().unwrap().to_owned();
        let receipt = post(
            &server,
            &format!("/pages/{page}/document/updates"),
            Editor::new().paragraph("a", "맑음"),
        )
        .await;
        let changed = read(&server, &format!("/changes?cursor={cursor}")).await;
        assert_eq!(changed["pages"][0]["id"], page.as_str());
        assert_eq!(changed["pages"][0]["documentRevision"], 1);
        // The beginning of the text comes later, and counts as another change.
        let shown = wait_for_snippet(&server, &page, "맑음").await;
        assert!(shown["seq"].as_u64() > receipt["seq"].as_u64());
        assert_eq!(read(&server, "/bootstrap").await["recentPages"][0]["snippet"], "맑음");
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_does_not_fit() {
        let server = start("memo_document_refusals").await;
        let page = create(&server, json!({ "title": "메모" })).await;
        let updates = format!("/pages/{page}/document/updates");
        let editor = Editor::new();
        let send = async |update: Value| refusal(&server, Method::POST, &updates, update).await;
        let with = |name: &str, value: Value| {
            let mut update = Editor::new().paragraph("a", "글");
            update[name] = value;
            update
        };
        for update in ["", "!!", "AAAA", "/////w8BAQ=="] {
            assert_eq!(
                send(with("update", json!(update))).await,
                refused(400, "MEMO_INVALID_UPDATE"),
                "{update}"
            );
        }
        assert_eq!(
            send(with("schemaVersion", json!(5))).await,
            refused(400, "VALIDATION_ERROR"),
            "the hub is older"
        );
        let first = editor.paragraph("a", "하나");
        assert_eq!(send(editor.paragraph("b", "둘")).await, refused(409, "MEMO_DOCUMENT_BEHIND"));
        post(&server, &updates, first).await;
        let query = format!("/pages/{page}/document?stateVector=");
        assert_eq!(
            refusal(&server, Method::GET, &format!("{query}_____w8"), json!({})).await,
            refused(400, "MEMO_INVALID_UPDATE")
        );

        sqlx::query("UPDATE memo_document SET schema_version = 4")
            .execute(&server.state.database)
            .await
            .unwrap();
        assert_eq!(send(editor.paragraph("c", "셋")).await, refused(409, "MEMO_CLIENT_OUTDATED"));
        assert_eq!(read(&server, &format!("/pages/{page}/document")).await["schemaVersion"], 4);

        let folder = create(&server, json!({ "kind": "folder", "title": "폴더" })).await;
        let update = || Editor::new().paragraph("a", "글");
        let send = async |page: &str| refusal(&server, Method::POST, &format!("/pages/{page}/document/updates"), update()).await;
        assert_eq!(send(&folder).await, refused(409, "MEMO_PAGE_HAS_NO_TEXT"));
        assert_eq!(send(&id()).await, refused(404, "MEMO_PAGE_NOT_FOUND"));
        assert_eq!(
            send("6f1d2c3b-0000-4000-8000-000000000003").await,
            refused(404, "MEMO_PAGE_NOT_FOUND"),
            "a page of somebody else"
        );
        let locked = create(&server, json!({ "title": "읽기만" })).await;
        refusal(&server, Method::PATCH, &format!("/pages/{locked}"), json!({ "isReadOnly": true })).await;
        assert_eq!(send(&locked).await, refused(409, "MEMO_PAGE_READ_ONLY"));
        server.stop().await;
    }

    #[tokio::test]
    async fn asks_for_a_newer_editor_only_where_it_is_needed() {
        let server = start("memo_document_versions").await;
        let page = create(&server, json!({ "title": "모임" })).await;
        let document = format!("/pages/{page}/document");
        let updates = format!("{document}/updates");
        let version = async || read(&server, &document).await["schemaVersion"].clone();
        assert_eq!(version().await, 2, "nobody has written on it");
        let editor = Editor::new();
        post(&server, &updates, editor.paragraph("a", "하나")).await;
        let blocks = format!("/pages/{page}/blocks");
        post(&server, &blocks, json!({ "id": id(), "markdown": "둘", "position": "end" })).await;
        assert_eq!(version().await, 2, "what the hub writes is nothing new");

        // An editor that knows maps.
        let mut update = editor.write(|transaction, body| {
            let map = body.push_back(transaction, XmlElementPrelim::empty("map"));
            map.insert_attribute(transaction, "id", "m");
            map.insert_attribute(transaction, "name", "오사카성");
            for (name, value) in [("latitude", 34.6873), ("longitude", 135.5262)] {
                map.insert_attribute(transaction, name, Any::from(value));
            }
        });
        update["schemaVersion"] = json!(3);
        post(&server, &updates, update).await;
        assert_eq!(version().await, 3);
        let late = refusal(&server, Method::POST, &updates, Editor::new().paragraph("b", "셋")).await;
        assert_eq!(late, refused(409, "MEMO_CLIENT_OUTDATED"));
        post(&server, &blocks, json!({ "id": id(), "markdown": "넷", "position": "end" })).await;
        assert_eq!(version().await, 3, "the hub does not take anything back");
        let text = markdown_of(&server, &page).await;
        assert!(text.contains("[오사카성](geo:34.6873,135.5262)"), "{text}");
        let found = post(&server, "/pages/query", json!({ "text": "모임" })).await;
        assert_eq!(found["items"].as_array().unwrap().len(), 1);

        // Copies need what they are made of.
        let copy = post(&server, &format!("/pages/{page}/duplicate"), json!({ "id": id() })).await;
        let copy = copy["id"].as_str().unwrap();
        assert_eq!(read(&server, &format!("/pages/{copy}/document")).await["schemaVersion"], 3);

        // An editor that knows the numbers of places.
        let mut update = editor.write(|transaction, body| {
            let map = body.push_back(transaction, XmlElementPrelim::empty("map"));
            for (name, value) in [("id", "n"), ("name", "수족관"), ("placeId", "I521E602783BA9605")] {
                map.insert_attribute(transaction, name, value);
            }
        });
        update["schemaVersion"] = json!(4);
        post(&server, &updates, update).await;
        assert_eq!(version().await, 4);
        let text = markdown_of(&server, &page).await;
        assert!(
            text.contains("[수족관](https://maps.apple.com/place?place-id=I521E602783BA9605)"),
            "{text}"
        );
        let copy = post(&server, &format!("/pages/{page}/duplicate"), json!({ "id": id() })).await;
        let copy = copy["id"].as_str().unwrap();
        assert_eq!(read(&server, &format!("/pages/{copy}/document")).await["schemaVersion"], 4);
        server.stop().await;
    }

    #[tokio::test]
    async fn counts_what_is_done_for_lists() {
        let server = start("memo_digest").await;
        let markdown = "장보기\n\n- [x] 우유\n- [ ] 빵\n- [ ] 달걀";
        let page = create(&server, json!({ "title": "할 일", "markdown": markdown })).await;
        let shown = wait_for_snippet(&server, &page, "장보기 우유 빵 달걀").await;
        let digest = json!({ "taskCount": 3, "doneCount": 1, "fileCount": 0, "imageId": null });
        assert_eq!(shown["digest"], digest);
        assert_eq!(read(&server, "/pages").await["items"][0]["digest"], digest);
        let plain = create(&server, json!({ "title": "글", "markdown": "그냥 글" })).await;
        assert_eq!(wait_for_snippet(&server, &plain, "그냥 글").await["digest"], Value::Null);
        server.stop().await;
    }

    #[tokio::test]
    async fn finds_the_pages_that_lead_to_another() {
        let server = start("memo_backlinks").await;
        let target = create(&server, json!({ "title": "여행" })).await;
        let page = create(&server, json!({ "title": "할 일" })).await;
        let updates = format!("/pages/{page}/document/updates");
        let editor = Editor::new();
        post(&server, &updates, editor.link("a", "준비할 것", &target)).await;
        wait_for_snippet(&server, &page, "준비할 것").await;
        let backlinks = format!("/pages/{target}/backlinks");
        let expected = json!([{ "pageId": page, "title": "할 일", "icon": null, "blockId": "a", "text": "준비할 것" }]);
        assert_eq!(read(&server, &backlinks).await, expected);

        post(&server, &format!("/pages/{page}/trash"), json!({})).await;
        assert_eq!(read(&server, &backlinks).await, json!([]));
        post(&server, &format!("/pages/{page}/restore"), json!({})).await;
        assert_eq!(read(&server, &backlinks).await, expected);
        let without = editor.write(|transaction, body| body.remove_range(transaction, 0, 1));
        post(&server, &updates, without).await;
        wait_for_snippet(&server, &page, "").await;
        assert_eq!(read(&server, &backlinks).await, json!([]));
        server.stop().await;
    }

    async fn change(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let answer = send(server, method, Actor::User, path, &body).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    async fn markdown_of(server: &TestServer, page: &str) -> String {
        let answer = read(server, &format!("/pages/{page}/markdown")).await;
        answer["markdown"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn lets_programs_write() {
        let server = start("memo_writing").await;
        let page = create(&server, json!({ "title": "장보기", "markdown": "- [ ] 우유\n- [ ] 달걀" })).await;
        assert_eq!(markdown_of(&server, &page).await, "- [ ] 우유\n- [ ] 달걀\n");
        let path = format!("/pages/{page}/markdown");
        let blocks = format!("/pages/{page}/blocks");

        let request = json!({ "id": id(), "append": "- [ ] 빵" });
        let written = change(&server, Method::PATCH, &path, request.clone()).await;
        assert_eq!(
            (&written["revision"], written["blockIds"].as_array().unwrap().len()),
            (&json!(2), 1)
        );
        assert_eq!(change(&server, Method::PATCH, &path, request).await, written, "the same again");
        let bread = written["blockIds"][0].as_str().unwrap();
        change(
            &server,
            Method::PATCH,
            &format!("{blocks}/{bread}"),
            json!({ "isChecked": true, "text": "식빵" }),
        )
        .await;
        let replace = |find: &str, with: &str| json!({ "replace": { "find": find, "with": with } });
        change(&server, Method::PATCH, &path, replace("달걀", "**달걀** 10개")).await;
        change(&server, Method::POST, &blocks, json!({ "markdown": "# 마트", "position": "start" })).await;
        change(
            &server,
            Method::POST,
            &blocks,
            json!({ "markdown": "- [ ] 버터", "position": { "after": bread } }),
        )
        .await;
        let expected = "# 마트\n\n- [ ] 우유\n- [ ] **달걀** 10개\n- [x] 식빵\n- [ ] 버터\n";
        assert_eq!(markdown_of(&server, &page).await, expected);
        change(&server, Method::DELETE, &format!("{blocks}/{bread}"), json!({})).await;
        let seen = change(
            &server,
            Method::PUT,
            &path,
            json!({ "markdown": expected.replace("- [x] 식빵\n", "") }),
        )
        .await;
        assert_eq!(seen["revision"], 7, "nothing has changed");
        let old = json!({ "markdown": "다른 글", "revision": 6 });
        assert_eq!(refusal(&server, Method::PUT, &path, old).await, refused(409, "MEMO_CONFLICT"));

        for (body, status, code) in [
            (replace("없는 글", ""), 404, "MEMO_TEXT_NOT_FOUND"),
            (replace("- [ ]", "- [x]"), 409, "MEMO_TEXT_AMBIGUOUS"),
            (json!({}), 400, "VALIDATION_ERROR"),
            (
                json!({ "append": "a", "replace": { "find": "a", "with": "b" } }),
                400,
                "VALIDATION_ERROR",
            ),
        ] {
            assert_eq!(refusal(&server, Method::PATCH, &path, body).await, refused(status, code));
        }
        let missing = refused(404, "MEMO_BLOCK_NOT_FOUND");
        assert_eq!(
            refusal(&server, Method::DELETE, &format!("{blocks}/{bread}"), json!({})).await,
            missing
        );
        let folder = json!({ "kind": "folder", "markdown": "글" });
        assert_eq!(
            refusal(&server, Method::POST, "/pages", folder).await,
            refused(409, "MEMO_PAGE_HAS_NO_TEXT")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn moves_blocks_to_another_page() {
        let server = start("memo_block_move").await;
        let from = create(&server, json!({ "markdown": "하나\n\n둘\n\n셋" })).await;
        let to = create(&server, json!({ "markdown": "넷" })).await;
        let blocks = read(&server, &format!("/pages/{from}/blocks")).await;
        let ids = json!([blocks[0]["id"], blocks[2]["id"]]);
        let path = format!("/pages/{from}/blocks/move");
        let request = json!({ "id": id(), "blockIds": ids, "pageId": to, "position": "start" });
        let written = change(&server, Method::POST, &path, request.clone()).await;
        assert_eq!(change(&server, Method::POST, &path, request).await, written);
        assert_eq!(markdown_of(&server, &from).await, "둘\n");
        assert_eq!(markdown_of(&server, &to).await, "하나\n\n셋\n\n넷\n");
        assert_eq!(read(&server, &format!("/pages/{to}/blocks")).await[0]["id"], blocks[0]["id"]);

        // Nothing is taken away when it cannot go anywhere.
        let locked = create(&server, json!({ "title": "읽기만" })).await;
        refusal(&server, Method::PATCH, &format!("/pages/{locked}"), json!({ "isReadOnly": true })).await;
        let request = json!({ "blockIds": [blocks[1]["id"]], "pageId": locked });
        assert_eq!(
            refusal(&server, Method::POST, &path, request).await,
            refused(409, "MEMO_PAGE_READ_ONLY")
        );
        assert_eq!(markdown_of(&server, &from).await, "둘\n");
        change(
            &server,
            Method::POST,
            &path,
            json!({ "blockIds": [blocks[1]["id"]], "position": "start" }),
        )
        .await;
        server.stop().await;
    }

    #[tokio::test]
    async fn copies_pages_with_what_is_below() {
        let server = start("memo_duplicate").await;
        let top = create(&server, json!({ "title": "여행" })).await;
        let below = create(&server, json!({ "title": "짐", "parentId": top, "markdown": "- [x] 여권" })).await;
        let other = create(&server, json!({ "title": "다른 메모" })).await;
        let links = format!("[짐](/app/p/{below}) 과 [다른 메모](/app/p/{other}) 와 [목록](/app/p/{below})");
        change(
            &server,
            Method::PUT,
            &format!("/pages/{top}/markdown"),
            json!({ "markdown": links }),
        )
        .await;

        let request = json!({ "id": id() });
        let path = format!("/pages/{top}/duplicate");
        let copy = post(&server, &path, request.clone()).await;
        assert_eq!((&copy["id"], &copy["title"]), (&request["id"], &json!("여행")));
        post(&server, &path, request.clone()).await;
        let copy = copy["id"].as_str().unwrap();
        let children = read(&server, &format!("/pages?parentId={copy}")).await;
        assert_eq!(children["items"].as_array().unwrap().len(), 1, "{children}");
        let copied = children["items"][0]["id"].as_str().unwrap();
        assert_ne!(copied, below);
        assert_eq!(markdown_of(&server, copied).await, "- [x] 여권\n");
        let expected = format!("[짐](/app/p/{copied}) 과 [다른 메모](/app/p/{other}) 와 [목록](/app/p/{copied})\n");
        assert_eq!(markdown_of(&server, copy).await, expected);
        server.stop().await;
    }

    #[tokio::test]
    async fn makes_databases_of_tables_and_lists() {
        let server = start("memo_convert").await;
        let table = "앞\n\n| 책 | 값 | |\n| --- | --- | --- |\n| 하나 | 12,000 | |\n| 둘 | | 좋음 |\n\n- [x] 우유\n  - 두 개\n- [ ] 빵";
        let page = create(&server, json!({ "title": "정리", "markdown": table })).await;
        let blocks = read(&server, &format!("/pages/{page}/blocks")).await;
        let of = |kind: &str| {
            blocks.as_array().unwrap().iter().find(|block| block["type"] == kind).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let path = format!("/pages/{page}/blocks/{}/convert", of("table"));
        let conversion = json!({ "id": id(), "kind": "database", "title": "책장" });
        let converted = post(&server, &path, conversion.clone()).await;
        assert_eq!(
            (&converted["page"]["id"], &converted["page"]["parentId"]),
            (&conversion["id"], &json!(page))
        );
        // The same request again finds what is there.
        assert_eq!(post(&server, &path, conversion).await["blockIds"], converted["blockIds"]);

        let database = read(&server, &format!("/databases/{}", converted["page"]["id"].as_str().unwrap())).await;
        let properties = &database["sources"][0]["properties"];
        let names: Vec<_> = properties
            .as_array()
            .unwrap()
            .iter()
            .map(|property| property["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["책", "값", "열 3"]);
        let query = format!("/sources/{}/query", database["sources"][0]["id"].as_str().unwrap());
        let rows = post(&server, &query, json!({})).await["items"].clone();
        let price = properties[1]["id"].as_str().unwrap();
        assert_eq!(
            (&rows[0]["title"], &rows[0]["values"]),
            (&json!("하나"), &json!({ price: { "text": "12,000" } }))
        );
        assert_eq!(rows[1]["title"], "둘");

        // A block that shows the rows stands where the table was, and a copy of the page shows a copy of them.
        let after = read(&server, &format!("/pages/{page}/blocks")).await;
        assert_eq!(
            (&after[1]["type"], &after[1]["id"]),
            (&json!("childPage"), &converted["blockIds"][0])
        );
        assert_eq!(after[0]["id"], blocks[0]["id"], "the others keep their names");
        let views = |changes: &Value, page: &str| {
            let views = changes["views"].as_array().unwrap().iter();
            views.filter(|view| view["pageId"] == json!(page)).cloned().collect::<Vec<_>>()
        };
        let changes = read(&server, "/changes").await;
        assert_eq!(views(&changes, &page)[0]["blockId"], converted["blockIds"][0]);
        let copy = post(&server, &format!("/pages/{page}/duplicate"), json!({})).await;
        let copied = views(&read(&server, "/changes").await, copy["id"].as_str().unwrap());
        assert_eq!((copied.len(), &copied[0]["blockId"]), (1, &converted["blockIds"][0]));
        assert_ne!(copied[0]["sourceId"], database["sources"][0]["id"]);

        let path = format!("/pages/{page}/blocks/{}/convert", of("taskItem"));
        let list = post(&server, &path, json!({ "kind": "database" })).await;
        let list = read(&server, &format!("/databases/{}", list["page"]["id"].as_str().unwrap())).await;
        let query = format!("/sources/{}/query", list["sources"][0]["id"].as_str().unwrap());
        let rows = post(&server, &query, json!({})).await["items"].clone();
        let done = list["sources"][0]["properties"][1]["id"].as_str().unwrap();
        assert_eq!(
            (&rows[0]["title"], &rows[0]["values"][done]),
            (&json!("우유"), &json!({ "checkbox": true }))
        );
        let milk = read(&server, &format!("/pages/{}/markdown", rows[0]["id"].as_str().unwrap())).await;
        assert_eq!(milk["markdown"].as_str().unwrap().trim(), "- 두 개");

        let path = format!("/pages/{page}/blocks/{}/convert", of("paragraph"));
        assert_eq!(
            refusal(&server, Method::POST, &path, json!({ "kind": "database" })).await,
            refused(404, "MEMO_BLOCK_NOT_FOUND")
        );
        server.stop().await;
    }
}
