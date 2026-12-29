use axum::extract::State;
use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{Backlink, Block, Memo, NewUpdate, Receipt, StoredDocument},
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
        routes::memo::tests::{create, id, post, read, refusal, refused, start},
        testing::TestServer,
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
            json!({ "id": id(), "schemaVersion": 1, "update": BASE64_STANDARD.encode(update) })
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
            send(with("schemaVersion", json!(2))).await,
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

        sqlx::query("UPDATE memo_document SET schema_version = 2")
            .execute(&server.state.database)
            .await
            .unwrap();
        assert_eq!(send(editor.paragraph("c", "셋")).await, refused(409, "MEMO_CLIENT_OUTDATED"));
        assert_eq!(read(&server, &format!("/pages/{page}/document")).await["schemaVersion"], 2);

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
}
