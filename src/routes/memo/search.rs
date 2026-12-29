use axum::{extract::State, http::StatusCode};
use garde::Validate;
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{
        DeletedTags, Findings, Memo, NewQuickNote, Page, QuickNote, Search, Settings, SettingsChanges, Tag, TagChanges, TagDeletion,
        TextSearch,
    },
    response::Success,
};

#[derive(Deserialize, Validate)]
pub struct Address {
    #[garde(length(bytes, min = 1, max = 2048))]
    url: String,
}

pub async fn search(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(search): ValidQuery<TextSearch>,
) -> Result<Success<Findings>> {
    memo.search(&user.id, search.into()).await.map(Success)
}

pub async fn query(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(search): ValidJson<Search>,
) -> Result<Success<Findings>> {
    memo.search(&user.id, search).await.map(Success)
}

pub async fn tags(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Vec<Tag>>> {
    memo.tags(&user.id).await.map(Success)
}

pub async fn change_tag(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<TagChanges>,
) -> Result<Success<Tag>> {
    memo.change_tag(&user.id, id, changes).await.map(Success)
}

pub async fn delete_tags(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(deletion): ValidJson<TagDeletion>,
) -> Result<Success<DeletedTags>> {
    memo.delete_tags(&user.id, deletion).await.map(Success)
}

pub async fn settings(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Settings>> {
    memo.settings(&user.id).await.map(Success)
}

pub async fn change_settings(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(changes): ValidJson<SettingsChanges>,
) -> Result<Success<Settings>> {
    memo.change_settings(&user.id, changes).await.map(Success)
}

pub async fn write_quick_note(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(note): ValidJson<NewQuickNote>,
) -> Result<(StatusCode, Success<QuickNote>)> {
    let note = memo.write_quick_note(&user.id, note).await?;
    Ok((StatusCode::CREATED, Success(note)))
}

pub async fn quick_notes(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(address): ValidQuery<Address>,
) -> Result<Success<Vec<Page>>> {
    memo.quick_notes_about(&user.id, &address.url).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::Method;
    use serde_json::{Value, json};
    use tokio::time::sleep;

    use crate::{
        routes::memo::tests::{create, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    const ATTEMPTS: usize = 50;

    fn titles(found: &Value) -> Vec<&str> {
        let items = found["items"].as_array().unwrap().iter();
        items.map(|page| page["title"].as_str().unwrap()).collect()
    }

    async fn find(server: &TestServer, conditions: Value) -> Vec<String> {
        let mut found: Vec<_> = titles(&post(server, "/pages/query", json!({ "filter": { "conditions": conditions } })).await)
            .into_iter()
            .map(str::to_owned)
            .collect();
        found.sort();
        found
    }

    async fn change(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
        let answer = send(server, method, Actor::User, path, &body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body["data"].clone()
    }

    /// Creates a page with a text, and waits until the hub has read it.
    async fn write(server: &TestServer, title: &str, markdown: &str, more: Value) -> String {
        let mut page = more;
        page["title"] = json!(title);
        page["markdown"] = json!(markdown);
        let id = create(server, page).await;
        wait_until(server, &id, |page| page["snippet"] != "" && !page["snippet"].is_null()).await;
        id
    }

    async fn wait_until(server: &TestServer, id: &str, is_done: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..ATTEMPTS {
            let page = read(server, &format!("/pages/{id}")).await;
            if is_done(&page) {
                return page;
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("the page stays as it was: {}", read(server, &format!("/pages/{id}")).await);
    }

    #[tokio::test]
    async fn finds_pages_by_words_and_conditions() {
        let server = start("memo_search").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let below = create(&server, json!({ "kind": "folder", "parentId": folder, "title": "일본" })).await;
        let osaka = write(
            &server,
            "오사카",
            "- [ ] 여권 챙기기\n\n숙소는 난바역 근처. Plan B 는 교토 #여행 #일본/오사카",
            json!({ "parentId": below }),
        )
        .await;
        write(&server, "장보기", "- [x] 우유\n- [x] 버터 100%\n\n#집", json!({})).await;
        write(
            &server,
            "난바 맛집",
            &format!("[오사카](/app/p/{osaka}) 에서 갈 곳 #여행"),
            json!({}),
        )
        .await;
        let trash = write(&server, "난바 옛날 메모", "버릴 것", json!({})).await;
        post(&server, &format!("/pages/{trash}/trash"), json!({})).await;

        // Those whose title fits come first.
        let found = read(&server, "/search?q=%EB%82%9C%EB%B0%94").await;
        assert_eq!(titles(&found), ["난바 맛집", "오사카"]);
        assert!(found["items"][1]["excerpt"].as_str().unwrap().contains("난바역 근처"));
        for (words, expected) in [("plan", 1), ("근처 숙소", 1), ("숙소 우유", 0), ("100%", 1), ("역", 1), ("%", 1)] {
            let found = post(&server, "/pages/query", json!({ "text": words })).await;
            assert_eq!(titles(&found).len(), expected, "{words}");
        }

        for (condition, expected) in [
            (
                json!({ "field": "tag", "operator": "any_of", "value": ["여행"] }),
                vec!["난바 맛집", "오사카"],
            ),
            (
                json!({ "field": "tag", "operator": "all_of", "value": ["여행", "일본/오사카"] }),
                vec!["오사카"],
            ),
            (json!({ "field": "tag", "operator": "none_of", "value": ["여행"] }), vec!["장보기"]),
            (json!({ "field": "tag", "operator": "empty" }), vec![]),
            (
                json!({ "field": "checklist", "operator": "is", "value": "unchecked" }),
                vec!["오사카"],
            ),
            (
                json!({ "field": "checklist", "operator": "is", "value": "checked" }),
                vec!["장보기"],
            ),
            (
                json!({ "field": "folder", "operator": "any_of", "value": [folder] }),
                vec!["오사카"],
            ),
            (
                json!({ "field": "linksTo", "operator": "any_of", "value": [osaka] }),
                vec!["난바 맛집"],
            ),
            (json!({ "field": "attachment", "operator": "not_empty" }), vec![]),
            (
                json!({ "field": "title", "operator": "starts_with", "value": "난바" }),
                vec!["난바 맛집"],
            ),
            (
                json!({ "field": "text", "operator": "not_contains", "value": "버터" }),
                vec!["난바 맛집", "오사카"],
            ),
            (json!({ "field": "favorite", "operator": "is", "value": true }), vec![]),
            (json!({ "field": "quickNote", "operator": "is", "value": true }), vec![]),
            (
                json!({ "field": "editedAt", "operator": "within", "value": { "this": "day" } }),
                vec!["난바 맛집", "오사카", "장보기"],
            ),
            (json!({ "field": "createdAt", "operator": "before", "value": "2020-01-01" }), vec![]),
            (
                json!({ "match": "any", "conditions": [
                    { "field": "tag", "operator": "any_of", "value": ["집"] },
                    { "field": "pinned", "operator": "is", "value": true },
                    { "field": "linksTo", "operator": "not_empty" }
                ] }),
                vec!["난바 맛집", "장보기"],
            ),
        ] {
            assert_eq!(find(&server, json!([condition])).await, expected, "{condition}");
        }

        let sorts = json!([{ "field": "title", "direction": "asc" }]);
        let first = post(&server, "/pages/query", json!({ "sorts": sorts, "limit": 2 })).await;
        assert_eq!(titles(&first), ["난바 맛집", "오사카"]);
        let rest = json!({ "sorts": sorts, "limit": 2, "cursor": first["nextCursor"] });
        let rest = post(&server, "/pages/query", rest).await;
        assert_eq!((titles(&rest), &rest["nextCursor"]), (vec!["장보기"], &Value::Null));
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_smart_folders_and_tags_together() {
        let server = start("memo_tags").await;
        let trip = write(&server, "오사카", "여권 #여행 준비", json!({})).await;
        write(&server, "예산", "환전 #계획", json!({})).await;
        let filter = |names: &[&str]| json!({ "conditions": [{ "field": "tag", "operator": "any_of", "value": names }] });
        let smart = create(
            &server,
            json!({ "kind": "smart_folder", "title": "여행", "filter": filter(&["여행"]) }),
        )
        .await;
        let both = create(
            &server,
            json!({ "kind": "smart_folder", "title": "모두", "filter": filter(&["여행", "계획"]) }),
        )
        .await;
        assert_eq!(titles(&read(&server, &format!("/pages?parentId={smart}")).await), ["오사카"]);
        assert_eq!(titles(&read(&server, &format!("/pages?parentId={both}")).await).len(), 2);
        let inside = json!({ "parentId": smart, "title": "안" });
        assert_eq!(
            refusal(&server, Method::POST, "/pages", inside).await,
            refused(409, "MEMO_SMART_FOLDER_IS_NO_PLACE")
        );
        for page in [json!({ "kind": "smart_folder" }), json!({ "filter": filter(&["여행"]) })] {
            assert_eq!(
                refusal(&server, Method::POST, "/pages", page).await,
                refused(409, "MEMO_NO_SMART_FOLDER")
            );
        }

        let tags = read(&server, "/tags").await;
        assert_eq!((&tags[0]["name"], &tags[1]["name"]), (&json!("계획"), &json!("여행")));
        let id = tags[1]["id"].as_str().unwrap();
        let cursor = read(&server, "/changes").await["nextCursor"].as_str().unwrap().to_owned();
        let changed = change(
            &server,
            Method::PATCH,
            &format!("/tags/{id}"),
            json!({ "name": "일본", "color": "blue" }),
        )
        .await;
        assert_eq!((&changed["name"], &changed["color"]), (&json!("일본"), &json!("blue")));
        let markdown = read(&server, &format!("/pages/{trip}/markdown")).await["markdown"].clone();
        assert_eq!(markdown, "여권 #일본 준비\n");
        assert_eq!(titles(&read(&server, &format!("/pages?parentId={smart}")).await), ["오사카"]);
        let changes = read(&server, &format!("/changes?cursor={cursor}")).await;
        assert!(
            changes["tags"]
                .as_array()
                .is_some_and(|tags| tags.iter().any(|tag| tag["name"] == "일본"))
        );

        // The name of another tag puts them together, and the color stays with the one that is left.
        change(&server, Method::PATCH, &format!("/tags/{id}"), json!({ "name": "계획" })).await;
        wait_until(&server, &trip, |page| page["tags"] == json!(["계획"])).await;
        let tags = read(&server, "/tags").await;
        assert_eq!((tags.as_array().unwrap().len(), &tags[0]["pageCount"]), (1, &json!(2)));

        let deletion = json!({ "ids": [tags[0]["id"]], "isTrial": true });
        let trial = post(&server, "/tags/delete", deletion).await;
        assert_eq!(
            (&trial["pageCount"], trial["smartFolders"].as_array().unwrap().len()),
            (&json!(2), 2)
        );
        post(&server, "/tags/delete", json!({ "ids": [tags[0]["id"]] })).await;
        assert_eq!(read(&server, "/tags").await, json!([]));
        assert_eq!(read(&server, &format!("/pages/{trip}/markdown")).await["markdown"], "여권  준비\n");
        assert_eq!(titles(&read(&server, "/pages?view=trash").await).len(), 2);
        server.stop().await;
    }

    #[tokio::test]
    async fn turns_a_folder_into_a_smart_one() {
        let server = start("memo_convert").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "요리" })).await;
        let page = write(&server, "카레", "양파", json!({ "parentId": folder })).await;
        let below = create(&server, json!({ "kind": "folder", "parentId": folder, "title": "국" })).await;
        let path = format!("/pages/{folder}/convert");
        assert_eq!(
            refusal(&server, Method::POST, &path, json!({ "tag": "요리" })).await,
            refused(409, "MEMO_FOLDER_HAS_FOLDERS")
        );
        assert_eq!(refusal(&server, Method::POST, &path, json!({ "tag": "두 말" })).await.0, 400);
        post(&server, &format!("/pages/{below}/move"), json!({ "parentId": null })).await;
        let smart = post(&server, &path, json!({ "tag": "요리" })).await;
        assert_eq!(smart["kind"], "smart_folder");
        let page = wait_until(&server, &page, |page| page["tags"] == json!(["요리"])).await;
        assert_eq!(page["path"][0]["title"], "메모");
        assert_eq!(titles(&read(&server, &format!("/pages?parentId={folder}")).await), ["카레"]);
        server.stop().await;
    }

    #[tokio::test]
    async fn remembers_what_a_user_does() {
        let server = start("memo_state").await;
        let page = write(&server, "회의", "안건", json!({})).await;
        let state = format!("/pages/{page}/state");
        let favorite = change(&server, Method::PUT, &state, json!({ "favoritePosition": "a0", "isVisited": true })).await;
        assert_eq!(favorite["favoritePosition"], "a0");
        assert_eq!(titles(&read(&server, "/pages?view=favorite").await), ["회의"]);
        assert_eq!(titles(&read(&server, "/pages?view=recent").await), ["회의"]);
        change(&server, Method::PUT, &state, json!({ "favoritePosition": null })).await;
        assert_eq!(titles(&read(&server, "/pages?view=favorite").await), [""; 0]);

        let look = json!({ "cover": { "type": "color", "color": "green" }, "style": { "font": "serif", "isWide": true } });
        let changed = change(&server, Method::PATCH, &format!("/pages/{page}"), look.clone()).await;
        assert_eq!((&changed["cover"], &changed["style"]), (&look["cover"], &look["style"]));

        assert_eq!(read(&server, "/settings").await["firstLine"], "title");
        change(
            &server,
            Method::PATCH,
            "/settings",
            json!({ "firstLine": "body", "continuesQuickNote": true }),
        )
        .await;
        assert_eq!(read(&server, "/bootstrap").await["settings"]["firstLine"], "body");
        assert!(read(&server, "/changes").await["settings"].is_object());

        let link = json!({ "url": "https://example.com/a_b?c=1", "title": "좋은 글", "text": "나중에 읽기" });
        let first = post(&server, "/quick-notes", link).await;
        assert_eq!(first["isNew"], true);
        let id = first["page"]["id"].as_str().unwrap();
        let next = post(&server, "/quick-notes", json!({ "text": "둘째 줄" })).await;
        assert_eq!((&next["isNew"], &next["page"]["id"]), (&json!(false), &json!(id)));
        let markdown = read(&server, &format!("/pages/{id}/markdown")).await["markdown"].clone();
        assert_eq!(markdown, "[좋은 글](https://example.com/a_b?c=1)\n\n나중에 읽기\n\n둘째 줄\n");
        wait_until(&server, id, |page| {
            page["snippet"].as_str().is_some_and(|text| text.contains("둘째"))
        })
        .await;
        let found = read(&server, "/quick-notes/lookup?url=https://example.com/a_b?c=1").await;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(refusal(&server, Method::POST, "/quick-notes", json!({ "text": " " })).await.0, 400);
        server.stop().await;
    }
}
