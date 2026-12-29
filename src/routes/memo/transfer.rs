//! Many pages at once, for what comes from other applications and for archives.

use axum::{
    Router,
    extract::{DefaultBodyLimit, State},
    middleware::from_fn_with_state,
    routing::post,
};

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, ValidJson},
    memo::{ExportSelection, Exported, Imported, Memo, NewImport},
    response::Success,
};

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/pages/import", post(import))
        .route("/pages/export", post(export))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(from_fn_with_state(state.clone(), limit))
}

async fn import(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewImport>,
) -> Result<Success<Imported>> {
    memo.import(&user.id, new).await.map(Success)
}

async fn export(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(selection): ValidJson<ExportSelection>,
) -> Result<Success<Exported>> {
    memo.export(&user.id, &selection).await.map(Success)
}

#[cfg(test)]
mod tests {
    use axum::http::Method;
    use serde_json::json;

    use crate::routes::memo::tests::{create, id, post, read, refusal, start};

    #[tokio::test]
    async fn takes_and_gives_many_pages() {
        let server = start("memo_transfer").await;
        let (folder, first, second, lost) = (id(), id(), id(), id());
        let made = "2020-03-01T09:00:00.000Z";
        let pages = json!({ "pages": [
            { "id": folder, "kind": "folder", "title": "가져온 메모", "parentId": null },
            { "id": first, "parentId": folder, "title": "여행", "markdown": format!("[준비물](/app/p/{second}) 을 챙긴다"), "createdAt": made },
            { "id": second, "parentId": folder, "title": "짐", "markdown": "- [ ] 여권", "createdAt": made, "updatedAt": "2021-03-01T09:00:00.000Z" },
            { "id": lost, "parentId": id(), "title": "갈 곳이 없다" },
        ] });
        let imported = post(&server, "/pages/import", pages.clone()).await;
        let statuses: Vec<_> = imported["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["status"].clone())
            .collect();
        assert_eq!(json!(statuses), json!(["created", "created", "created", "rejected"]));
        assert_eq!(imported["results"][3]["error"]["code"], "MEMO_PAGE_NOT_FOUND");
        let page = read(&server, &format!("/pages/{first}")).await;
        assert_eq!((&page["createdAt"], &page["updatedAt"]), (&json!(made), &json!(made)));
        assert_eq!(
            read(&server, &format!("/pages/{second}")).await["updatedAt"],
            "2021-03-01T09:00:00.000Z"
        );

        // Sending it again makes nothing twice.
        let again = post(&server, "/pages/import", pages).await;
        assert_eq!(again["results"][1]["status"], "created");
        assert_eq!(
            read(&server, &format!("/pages?parentId={folder}")).await["items"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        let gone = id();
        let exported = post(&server, "/pages/export", json!({ "ids": [second, folder, first, gone] })).await;
        let items = exported["items"].as_array().unwrap();
        assert_eq!(items[0]["markdown"], "- [ ] 여권\n");
        assert_eq!((&items[1]["page"]["kind"], &items[1]["markdown"]), (&json!("folder"), &json!(null)));
        // The mention shows the title that the page has.
        let text = items[2]["markdown"].as_str().unwrap();
        assert!(text.contains(&format!("(/app/p/{second})")), "{text}");
        assert_eq!((&exported["missingIds"], &exported["remainingIds"]), (&json!([gone]), &json!([])));
        server.stop().await;
    }

    #[tokio::test]
    async fn gives_as_much_as_fits() {
        let server = start("memo_export").await;
        let mut ids = Vec::new();
        for _ in 0..6 {
            ids.push(create(&server, json!({ "title": "긴 글", "markdown": "가나다라 ".repeat(70_000) })).await);
        }
        let exported = post(&server, "/pages/export", json!({ "ids": ids })).await;
        let count = exported["items"].as_array().unwrap().len();
        assert!(count < 6, "{count}");
        assert_eq!(exported["remainingIds"], json!(ids[count..]));
        let none = refusal(&server, Method::POST, "/pages/export", json!({ "ids": [] })).await;
        assert_eq!(none.0, 400);
        let many: Vec<_> = (0..101).map(|_| json!({ "title": "많다" })).collect();
        assert_eq!(
            refusal(&server, Method::POST, "/pages/import", json!({ "pages": many })).await.0,
            400
        );
        server.stop().await;
    }
}
