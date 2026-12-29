//! Publishing pages, and what visitors get of them. Visitors need no account.

use axum::{
    extract::{Path, State},
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, LOCATION},
    },
    response::{IntoResponse, Response},
};
use uuid::Uuid;

use crate::{
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    fingerprint::{etag, fingerprint, is_unchanged},
    memo::{ListedSite, Memo, NewPublication, Publication, PublishedPage, SlugCheck, SlugQuery, TakenPages},
    response::Success,
    routes::memo::pages::NewCopy,
};

/// Clients ask every time, so that a page is closed as soon as its owner wants it to be.
const ASK_AGAIN: &str = "private, no-cache";
/// What search engines must not show.
const HIDDEN: (&str, &str) = ("x-robots-tag", "noindex");

pub async fn list(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Vec<PublishedPage>>> {
    memo.publications(&user.id).await.map(Success)
}

pub async fn check_slug(_: CurrentUser, State(memo): State<Memo>, ValidQuery(query): ValidQuery<SlugQuery>) -> Result<Success<SlugCheck>> {
    memo.check_slug(&query).await.map(Success)
}

pub async fn publish(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewPublication>,
) -> Result<Success<Publication>> {
    memo.publish(&user.id, page_id, new).await.map(Success)
}

pub async fn unpublish(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<StatusCode> {
    memo.unpublish(&user.id, page_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn sites(State(memo): State<Memo>) -> Result<Success<Vec<ListedSite>>> {
    memo.listed_sites().await.map(Success)
}

pub async fn show_site(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Path(slug): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    show(&memo, &slug, None, user.is_some(), &headers).await
}

pub async fn show_page(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Path((slug, page_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    show(&memo, &slug, Some(named(&page_id)?), user.is_some(), &headers).await
}

/// Names that are none lead to nothing, as for everybody who opens an address with a mistake in it.
fn named(id: &str) -> Result<Uuid> {
    id.parse().map_err(|_| AppError::MemoPageNotFound)
}

async fn show(memo: &Memo, slug: &str, page_id: Option<Uuid>, is_signed_in: bool, headers: &HeaderMap) -> Result<Response> {
    let page = memo.public_page(slug, page_id, is_signed_in).await?;
    let is_indexed = page.is_indexed();
    let page = serde_json::to_value(page).map_err(|error| AppError::InternalError(error.into()))?;
    let fingerprint = fingerprint(page.to_string());
    let always = [etag(&fingerprint), (CACHE_CONTROL, ASK_AGAIN.parse().expect("a valid header"))];
    let robots = (!is_indexed).then_some([HIDDEN]);
    if is_unchanged(headers, &fingerprint) {
        return Ok((StatusCode::NOT_MODIFIED, always, robots, ()).into_response());
    }
    Ok((always, robots, Success(page)).into_response())
}

/// Leads to the content of a file. The address there works for a few minutes, so pages have this one instead.
pub async fn show_file(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Path((slug, file_id)): Path<(String, String)>,
) -> Result<Response> {
    let file_id = file_id.parse().map_err(|_| AppError::MemoFileNotFound)?;
    let address = memo.public_file(&slug, file_id, user.is_some()).await?;
    let headers = [(LOCATION, address), (CACHE_CONTROL, "private, max-age=60".to_owned())];
    Ok((StatusCode::FOUND, headers, [HIDDEN]).into_response())
}

/// Copies a publication to the memos of somebody who is signed in.
pub async fn take(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Path(slug): Path<String>,
    ValidJson(copy): ValidJson<NewCopy>,
) -> Result<(StatusCode, Success<TakenPages>)> {
    let taken = memo.take(&user.id, &slug, copy.id).await?;
    Ok((StatusCode::CREATED, Success(taken)))
}

#[cfg(test)]
mod tests {
    use axum::http::{
        HeaderMap, Method, StatusCode,
        header::{ETAG, IF_NONE_MATCH},
    };
    use serde_json::{Value, json};

    use crate::{
        routes::memo::tests::{create, id, post, read, refusal, refused, send, start},
        testing::{Actor, TestServer},
    };

    async fn publish(server: &TestServer, page: &str, settings: Value) -> Value {
        let answer = send(server, Method::PUT, Actor::User, &format!("/pages/{page}/publication"), &settings).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["data"].clone()
    }

    async fn visit(server: &TestServer, actor: Actor, path: &str) -> (u16, Value) {
        let answer = server.get(actor, &format!("/api/memo/public/{path}")).await;
        let body = if answer.status == StatusCode::OK {
            answer.body["data"].clone()
        } else {
            answer.body["error"]["code"].clone()
        };
        (answer.status.as_u16(), body)
    }

    #[tokio::test]
    async fn shows_a_page_to_everybody() {
        let server = start("memo_public").await;
        let secret = create(&server, json!({ "title": "비밀 이름", "markdown": "비밀 글" })).await;
        let trip = create(&server, json!({ "title": "Osaka 여행" })).await;
        let hotels = create(&server, json!({ "parentId": trip, "title": "숙소", "markdown": "난바역 근처" })).await;
        let markdown = format!("[숙소](/app/p/{hotels}) 와 [다른 것](/app/p/{secret}) #여행");
        post(&server, &format!("/pages/{trip}/blocks"), json!({ "markdown": markdown })).await;
        let site = publish(&server, &trip, json!({})).await;
        let slug = site["slug"].as_str().unwrap();
        assert!(slug.starts_with("osaka-"));
        assert_eq!((&site["includesChildren"], &site["isIndexed"]), (&json!(true), &json!(false)));
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["isPublished"], true);

        let (status, page) = visit(&server, Actor::Nobody, slug).await;
        assert_eq!((status, &page["title"]), (200, &json!("Osaka 여행")));
        assert_eq!(page["children"], json!([{ "id": hotels, "title": "숙소", "icon": null }]));
        let text = page.to_string();
        assert!(
            text.contains(&hotels) && !text.contains(&secret) && !text.contains("비밀"),
            "{text}"
        );
        let (_, below) = visit(&server, Actor::Nobody, &format!("{slug}/pages/{hotels}")).await;
        assert_eq!(below["path"], json!([{ "id": trip, "title": "Osaka 여행", "icon": null }]));
        assert_eq!(below["content"][0]["content"][0]["text"], "난바역 근처");
        for path in [
            format!("{slug}/pages/{secret}"),
            "nothing-here".to_owned(),
            format!("{slug}/pages/1"),
        ] {
            assert_eq!(
                visit(&server, Actor::Nobody, &path).await,
                (404, json!("MEMO_PAGE_NOT_FOUND")),
                "{path}"
            );
        }

        // Clients ask again and again, and get the page only when it is another one.
        let path = format!("/api/memo/public/{slug}");
        let first = server.get(Actor::Nobody, &path).await;
        assert_eq!(first.headers["x-robots-tag"], "noindex");
        let known = HeaderMap::from_iter([(IF_NONE_MATCH, first.headers[ETAG].clone())]);
        let again = server
            .request_with(Method::GET, Actor::Nobody, &path, known.clone(), Vec::new())
            .await;
        assert_eq!(again.status, StatusCode::NOT_MODIFIED);
        post(&server, &format!("/pages/{trip}/blocks"), json!({ "markdown": "비행기" })).await;
        let changed = server.request_with(Method::GET, Actor::Nobody, &path, known, Vec::new()).await;
        assert_eq!(changed.status, StatusCode::OK);

        post(&server, &format!("/pages/{hotels}/trash"), json!({})).await;
        assert_eq!(visit(&server, Actor::Nobody, &format!("{slug}/pages/{hotels}")).await.0, 404);
        let closed = send(
            &server,
            Method::DELETE,
            Actor::User,
            &format!("/pages/{trip}/publication"),
            &json!({}),
        )
        .await;
        assert_eq!(closed.status, StatusCode::NO_CONTENT);
        assert_eq!(visit(&server, Actor::Nobody, slug).await.0, 404);
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["publication"], Value::Null);
        server.stop().await;
    }

    #[tokio::test]
    async fn publishes_only_as_the_user_wants() {
        let server = start("memo_publications").await;
        let page = create(&server, json!({ "title": "공지", "markdown": "글" })).await;
        let below = create(&server, json!({ "parentId": page, "title": "아래" })).await;
        let settings = json!({ "slug": "notice", "audience": "signed_in", "includesChildren": false, "isIndexed": true });
        publish(&server, &page, settings).await;
        assert_eq!(visit(&server, Actor::Nobody, "notice").await, (401, json!("UNAUTHORIZED")));
        assert_eq!(visit(&server, Actor::Admin, "notice").await.0, 200);
        assert_eq!(visit(&server, Actor::Admin, &format!("notice/pages/{below}")).await.0, 404);
        assert_eq!(read(&server, "/public").await, json!([]), "search engines have no account");

        // The address stays when only something else changes.
        let changed = publish(&server, &page, json!({ "isIndexed": true, "title": "우리 공지" })).await;
        assert_eq!((&changed["slug"], &changed["audience"]), (&json!("notice"), &json!("anyone")));
        assert_eq!(read(&server, "/public").await[0]["slug"], "notice");
        assert_eq!(visit(&server, Actor::Nobody, "notice").await.1["site"]["title"], "우리 공지");

        let path = format!("/pages/{below}/publication");
        for (settings, expected) in [
            (json!({ "slug": "notice" }), refused(409, "MEMO_SLUG_TAKEN")),
            (json!({ "slug": "Notice" }), refused(400, "VALIDATION_ERROR")),
            (json!({ "slug": "admin" }), refused(400, "VALIDATION_ERROR")),
            (json!({ "imageFileId": id() }), refused(404, "MEMO_FILE_NOT_FOUND")),
        ] {
            assert_eq!(refusal(&server, Method::PUT, &path, settings).await, expected);
        }
        for (slug, is_available) in [("notice", false), ("notice-2", true), ("admin", false)] {
            let check = read(&server, &format!("/publications/slug-check?slug={slug}")).await;
            assert_eq!(check["isAvailable"], is_available, "{slug}");
        }
        let folder = read(&server, "/bootstrap").await["folders"][0]["id"].as_str().unwrap().to_owned();
        let system = format!("/pages/{folder}/publication");
        assert_eq!(
            refusal(&server, Method::PUT, &system, json!({})).await,
            refused(409, "MEMO_CANNOT_PUBLISH")
        );

        publish(&server, &page, json!({ "expiresAt": "2026-01-01T00:00:00Z" })).await;
        assert_eq!(visit(&server, Actor::Nobody, "notice").await.0, 404);
        let list = read(&server, "/publications").await;
        assert_eq!((list.as_array().unwrap().len(), &list[0]["pageTitle"]), (1, &json!("공지")));
        post(&server, &format!("/pages/{page}/trash"), json!({})).await;
        assert_eq!(
            refusal(&server, Method::PUT, &format!("/pages/{page}/publication"), json!({})).await,
            refused(409, "MEMO_PAGE_IN_TRASH")
        );
        post(&server, &format!("/pages/{page}/restore"), json!({})).await;
        assert_eq!(read(&server, "/publications").await, json!([]), "the user decides again");
        server.stop().await;
    }

    #[tokio::test]
    async fn lets_others_copy_what_they_see() {
        let server = start("memo_take").await;
        let secret = create(&server, json!({ "title": "비밀" })).await;
        let page = create(&server, json!({ "title": "레시피" })).await;
        let below = create(&server, json!({ "parentId": page, "title": "김치", "markdown": "배추" })).await;
        let markdown = format!("[김치](/app/p/{below}) [비밀](/app/p/{secret})\n\n![사진](/app/f/{})", id());
        post(&server, &format!("/pages/{page}/blocks"), json!({ "markdown": markdown })).await;
        publish(&server, &page, json!({ "slug": "recipes" })).await;
        let copy = json!({ "id": id() });
        let path = "/public/recipes/duplicate";
        let refusal = send(&server, Method::POST, Actor::Admin, path, &copy).await;
        assert_eq!(refusal.body["error"]["code"], "MEMO_CANNOT_COPY");
        assert_eq!(
            send(&server, Method::POST, Actor::Nobody, path, &copy).await.status,
            StatusCode::UNAUTHORIZED
        );

        publish(&server, &page, json!({ "allowsDuplicate": true })).await;
        let taken = send(&server, Method::POST, Actor::Admin, path, &copy).await.body["data"].clone();
        assert_eq!((&taken["pageCount"], &taken["missingFileCount"]), (&json!(2), &json!(1)));
        assert_eq!((&taken["page"]["id"], &taken["page"]["isPublished"]), (&copy["id"], &json!(false)));
        let copied = server
            .get(Actor::Admin, &format!("/api/memo/pages/{}/markdown", copy["id"].as_str().unwrap()))
            .await;
        let markdown = copied.body["data"]["markdown"].as_str().unwrap().to_owned();
        assert!(
            markdown.contains("김치") && !markdown.contains(&below) && !markdown.contains(&secret),
            "{markdown}"
        );
        send(&server, Method::POST, Actor::Admin, path, &copy).await;
        let pages = server.get(Actor::Admin, "/api/memo/pages").await.body["data"]["items"].clone();
        let copies = pages.as_array().unwrap().iter().filter(|page| page["title"] == "레시피");
        assert_eq!(copies.count(), 1);
        server.stop().await;
    }
}
