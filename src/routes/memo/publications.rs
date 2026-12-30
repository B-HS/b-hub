//! Publishing pages, and what visitors get of them. Visitors need no account.

use axum::{
    Router,
    extract::{Path, State},
    http::{
        HeaderMap, StatusCode,
        header::{CACHE_CONTROL, LOCATION},
    },
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use uuid::Uuid;

use super::limit_visitors;
use crate::{
    AppState,
    error::{AppError, Result},
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    fingerprint::{etag, fingerprint, is_unchanged},
    memo::{
        ListedSite, Memo, NewPublication, Opening, PublicRow, Publication, PublishedPage, RowsFound, SlugCheck, SlugQuery, TakenPages,
        ViewCounts, ViewQuery, VisitorQuery,
    },
    response::Success,
    routes::memo::pages::NewCopy,
};

/// Clients ask every time, so that a page is closed as soon as its owner wants it to be.
const ASK_AGAIN: &str = "private, no-cache";
/// What search engines must not show.
const HIDDEN: (&str, &str) = ("x-robots-tag", "noindex");

/// Pages that are published. Nobody has to sign in for them.
pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/public", get(sites))
        .route("/public/{slug}", get(show_site))
        .route("/public/{slug}/pages/{id}", get(show_page))
        .route("/public/{slug}/files/{fileId}", get(show_file))
        .route("/public/{slug}/query/{viewId}", post(find_rows))
        .route("/public/{slug}/views", post(count_view))
        .route_layer(from_fn_with_state(state.clone(), limit_visitors))
}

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

/// How often a page was opened, for its owner.
pub async fn view_counts(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidQuery(query): ValidQuery<ViewQuery>,
) -> Result<Success<ViewCounts>> {
    memo.view_counts(&user.id, page_id, &query).await.map(Success)
}

async fn sites(State(memo): State<Memo>) -> Result<Success<Vec<ListedSite>>> {
    memo.listed_sites().await.map(Success)
}

async fn show_site(user: Option<CurrentUser>, State(memo): State<Memo>, Path(slug): Path<String>, headers: HeaderMap) -> Result<Response> {
    show(&memo, &slug, None, user.is_some(), &headers).await
}

async fn show_page(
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

/// Browsers say that somebody has opened a page, because servers and search engines read it as well. Nobody learns here whether there is
/// such a page.
async fn count_view(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Path(slug): Path<String>,
    ValidJson(view): ValidJson<Opening>,
) -> StatusCode {
    memo.count_view(slug, &view, user.map(|CurrentUser(user)| user.id));
    StatusCode::ACCEPTED
}

/// Finds rows as a view of a published database has them.
async fn find_rows(
    user: Option<CurrentUser>,
    State(memo): State<Memo>,
    Path((slug, view_id)): Path<(String, String)>,
    ValidJson(query): ValidJson<VisitorQuery>,
) -> Result<([(&'static str, &'static str); 1], Success<RowsFound<PublicRow>>)> {
    let view_id = view_id.parse().map_err(|_| AppError::MemoViewNotFound)?;
    let rows = memo.public_rows(&slug, view_id, user.is_some(), query).await?;
    Ok(([HIDDEN], Success(rows)))
}

/// Leads to the content of a file. The address there works for a few minutes, so pages have this one instead.
async fn show_file(user: Option<CurrentUser>, State(memo): State<Memo>, Path((slug, file_id)): Path<(String, String)>) -> Result<Response> {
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
    use image::ImageFormat;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, change, name},
            tests::{create, icon_of, id, post, read, refusal, refused, send, start},
        },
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
        let icon = json!({ "type": "picture", "data": icon_of(32, ImageFormat::Png) });
        let hotels = json!({ "parentId": trip, "title": "숙소", "markdown": "난바역 근처", "icon": icon });
        let hotels = create(&server, hotels).await;
        let markdown = format!("[숙소](/app/p/{hotels}) 와 [다른 것](/app/p/{secret}) #여행");
        post(&server, &format!("/pages/{trip}/blocks"), json!({ "markdown": markdown })).await;
        let site = publish(&server, &trip, json!({})).await;
        let slug = site["slug"].as_str().unwrap();
        assert!(slug.starts_with("osaka-"));
        assert_eq!((&site["includesChildren"], &site["isIndexed"]), (&json!(true), &json!(false)));
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["isPublished"], true);

        let (status, page) = visit(&server, Actor::Nobody, slug).await;
        assert_eq!((status, &page["title"]), (200, &json!("Osaka 여행")));
        assert_eq!(page["children"], json!([{ "id": hotels, "title": "숙소", "icon": icon }]));
        let text = page.to_string();
        assert!(
            text.contains(&hotels) && !text.contains(&secret) && !text.contains("비밀"),
            "{text}"
        );
        let (_, below) = visit(&server, Actor::Nobody, &format!("{slug}/pages/{hotels}")).await;
        assert_eq!(below["path"], json!([{ "id": trip, "title": "Osaka 여행", "icon": null }]));
        assert_eq!(below["icon"], icon);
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
    async fn counts_how_often_a_page_is_opened() {
        let server = start("memo_views").await;
        let trip = create(&server, json!({ "title": "여행" })).await;
        let hotel = create(&server, json!({ "parentId": trip, "title": "숙소" })).await;
        let secret = create(&server, json!({ "title": "비밀" })).await;
        publish(&server, &trip, json!({ "slug": "trip" })).await;
        let open = async |actor: Actor, slug: &str, page: Value| {
            let answer = send(&server, Method::POST, actor, &format!("/public/{slug}/views"), &page).await;
            assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
        };
        open(Actor::Nobody, "trip", json!({})).await;
        open(Actor::Nobody, "trip", json!({ "pageId": trip })).await;
        open(Actor::Admin, "trip", json!({ "pageId": hotel })).await;
        for (actor, slug, page) in [
            (Actor::User, "trip", json!({})),
            (Actor::Nobody, "trip", json!({ "pageId": secret })),
            (Actor::Nobody, "nothing-here", json!({})),
        ] {
            open(actor, slug, page).await;
        }
        server.state.memo.write_views().await;
        open(Actor::Nobody, "trip", json!({})).await;
        server.state.memo.write_views().await;
        let views = async |page: &str| read(&server, &format!("/pages/{page}/views?days=7")).await;
        let counted = views(&trip).await;
        assert_eq!(
            (&counted["total"], &counted["days"][0]["count"]),
            (&json!(3), &json!(3)),
            "{counted}"
        );
        assert!(counted["days"][0]["date"].is_string());
        assert_eq!(views(&hotel).await["total"], 1);
        assert_eq!(views(&secret).await, json!({ "total": 0, "days": [] }));
        let path = format!("/pages/{trip}/views");
        let other = send(&server, Method::GET, Actor::Admin, &path, &json!({})).await;
        assert_eq!(other.status, StatusCode::NOT_FOUND);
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

    /// What somebody packs for a trip, published as the first view shows it.
    struct Packing {
        trip: String,
        database: String,
        view: String,
        kind: Value,
        cost: Value,
        who: Value,
        rows: Vec<String>,
        below: String,
        user: String,
    }

    async fn pack(server: &TestServer) -> Packing {
        let trip = create(server, json!({ "title": "여행" })).await;
        let database = create(server, json!({ "kind": "database", "parentId": trip, "title": "준비물" })).await;
        let source = read(server, &format!("/databases/{database}")).await["sources"][0]["id"].clone();
        let source = source.as_str().unwrap();
        let kind = json!({ "name": "종류", "type": "select", "options": [{ "name": "옷" }, { "name": "약" }] });
        let kind = add(server, source, kind).await;
        let cost = add(server, source, json!({ "name": "몰래 산 값", "type": "number" })).await;
        let who = add(server, source, json!({ "name": "누가", "type": "person" })).await;
        let done = add(server, source, json!({ "name": "챙김", "type": "checkbox" })).await;
        let user = sqlx::query!(
            "SELECT user_id FROM memo_space WHERE id = (SELECT space_id FROM memo_page WHERE id = ?)",
            trip
        );
        let user = user.fetch_one(&server.state.database).await.unwrap().user_id;
        let mut rows = Vec::new();
        for (title, option, price, is_done) in [("양말", 0, 3000.0, false), ("감기약", 1, 9000.0, false), ("모자", 0, 20000.0, true)]
        {
            let values = json!({
                name(&kind): { "select": kind["options"][option]["id"] }, name(&cost): { "number": price },
                name(&who): { "person": [user] }, name(&done): { "checkbox": is_done },
            });
            rows.push(
                create(
                    server,
                    json!({ "sourceId": source, "title": title, "values": values, "markdown": "글" }),
                )
                .await,
            );
        }
        let below = create(server, json!({ "parentId": rows[0], "title": "양말 가게" })).await;
        let left = json!({ "conditions": [{ "propertyId": done["id"], "operator": "is", "value": false }] });
        let shown = |property: &Value, is_visible: bool| json!({ "propertyId": property["id"], "isVisible": is_visible });
        let config = json!({
            "filter": left, "sorts": [{ "propertyId": cost["id"], "direction": "desc" }], "group": { "propertyId": kind["id"] },
            "properties": [shown(&who, true), shown(&cost, false)],
            "calculations": [{ "propertyId": cost["id"], "function": "sum" }],
        });
        let first = read(server, &format!("/databases/{database}")).await["views"][0].clone();
        change(
            server,
            Method::PATCH,
            &format!("/views/{}", name(&first)),
            json!({ "config": config }),
        )
        .await;
        publish(server, &trip, json!({ "slug": "trip" })).await;
        Packing {
            view: name(&first).to_owned(),
            trip,
            database,
            kind,
            cost,
            who,
            rows,
            below,
            user,
        }
    }

    async fn find(server: &TestServer, view: &str, query: Value) -> Value {
        let path = format!("/public/trip/query/{view}");
        send(server, Method::POST, Actor::Nobody, &path, &query).await.body
    }

    #[tokio::test]
    async fn shows_databases_as_their_views_do() {
        let server = start("memo_public_database").await;
        let Packing {
            database,
            view,
            kind,
            cost,
            who,
            user,
            ..
        } = pack(&server).await;
        let (_, site) = visit(&server, Actor::Nobody, "trip").await;
        assert_eq!(site["children"][0]["title"], "준비물");
        let (status, page) = visit(&server, Actor::Nobody, &format!("trip/pages/{database}")).await;
        assert_eq!((status, &page["kind"], &page["children"]), (200, &json!("database"), &json!([])));
        let shown = &page["views"][0];
        assert_eq!((shown["config"].get("filter"), shown["config"].get("calculations")), (None, None));
        let properties = page["sources"][0]["properties"].as_array().unwrap().iter();
        assert_eq!(
            properties.map(|property| &property["name"]).collect::<Vec<_>>(),
            ["이름", "종류", "누가"]
        );
        let everything = page.to_string();
        assert!(!everything.contains("몰래") && !everything.contains(&user), "{everything}");

        let found = find(&server, &view, json!({})).await["data"].clone();
        let titles = |group: &Value| {
            group["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["title"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (titles(&found["groups"][0]), titles(&found["groups"][1])),
            (vec![json!("양말")], vec![json!("감기약")])
        );
        let row = &found["groups"][0]["items"][0];
        assert_eq!(row["values"].as_object().unwrap().len(), 2, "{row}");
        assert_ne!(row["values"][name(&who)]["person"][0], json!(user), "only the name");
        assert_eq!((row.get("createdAt"), row.get("itemNumber")), (None, None));
        let medicine = json!({ "propertyId": kind["id"], "operator": "any_of", "value": [kind["options"][1]["id"]] });
        let found = find(&server, &view, json!({ "filter": { "conditions": [medicine] } })).await["data"].clone();
        assert_eq!((&found["count"], titles(&found["groups"][0])), (&json!(1), vec![json!("감기약")]));
        // Nobody finds out what is hidden by asking for it.
        for query in [
            json!({ "filter": { "conditions": [{ "propertyId": cost["id"], "operator": ">", "value": 5000 }] } }),
            json!({ "filter": { "conditions": [{ "field": "text", "operator": "contains", "value": "글" }] } }),
            json!({ "sorts": [{ "propertyId": cost["id"] }] }),
        ] {
            assert_eq!(find(&server, &view, query).await["error"]["code"], "MEMO_FILTER_INVALID");
        }
        assert_eq!(find(&server, &id(), json!({})).await["error"]["code"], "MEMO_VIEW_NOT_FOUND");
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_dashboards_with_what_they_filter_by() {
        let server = start("memo_public_dashboard").await;
        let Packing { database, kind, .. } = pack(&server).await;
        let source = read(&server, &format!("/databases/{database}")).await["sources"][0]["id"].clone();
        let dashboard = post(&server, "/views", json!({ "pageId": database, "type": "dashboard" })).await;
        let grouped = json!({ "group": { "propertyId": kind["id"] } });
        let widget = json!({
            "pageId": database, "sourceId": source, "type": "chart", "blockId": dashboard["id"], "config": grouped,
        });
        let widget = post(&server, "/views", widget).await;
        let clothes = json!({ "propertyId": kind["id"], "operator": "any_of", "value": [kind["options"][0]["id"]] });
        let config = json!({ "dashboard": {
            "rows": [{ "widgets": [{ "viewId": widget["id"], "width": 12 }] }],
            "filters": [{ "sourceId": source, "filter": { "conditions": [clothes] } }],
        } });
        change(
            &server,
            Method::PATCH,
            &format!("/views/{}", name(&dashboard)),
            json!({ "config": config }),
        )
        .await;

        let (_, page) = visit(&server, Actor::Nobody, &format!("trip/pages/{database}")).await;
        let views = page["views"].as_array().unwrap();
        let shown = views.iter().find(|view| view["type"] == "dashboard").unwrap();
        assert_eq!(
            shown["config"]["dashboard"]["rows"],
            json!([
                { "height": "medium", "widgets": [{ "viewId": widget["id"], "width": 12 }] },
            ])
        );
        assert_eq!(shown["config"]["dashboard"].get("filters"), None);
        // Visitors cannot send the condition, so the hub keeps to it.
        let found = find(&server, name(&widget), json!({ "limit": 0 })).await["data"].clone();
        assert_eq!(
            (&found["count"], found["groups"].as_array().unwrap().len()),
            (&json!(2), 1),
            "{found}"
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn publishes_rows_with_their_database() {
        let server = start("memo_public_rows").await;
        let Packing {
            trip,
            database,
            view,
            rows,
            below,
            ..
        } = pack(&server).await;
        let found = find(&server, &view, json!({})).await;

        // Rows are pages of the publication, and so is what is below them.
        let (_, sock) = visit(&server, Actor::Nobody, &format!("trip/pages/{}", rows[0])).await;
        assert_eq!(
            (&sock["row"]["values"], sock["path"].as_array().unwrap().len()),
            (&found["data"]["groups"][0]["items"][0]["values"], 2)
        );
        assert_eq!(sock["children"][0]["id"], json!(below));
        assert_eq!(visit(&server, Actor::Nobody, &format!("trip/pages/{below}")).await.0, 200);

        // Somebody else's database is not in the publication, even if a view of it is on the page.
        let secret = create(&server, json!({ "kind": "database", "title": "비밀" })).await;
        let secret = read(&server, &format!("/databases/{secret}")).await["sources"][0]["id"].clone();
        let linked = json!({ "pageId": trip, "sourceId": secret, "blockId": "block", "type": "table" });
        let linked = post(&server, "/views", linked).await;
        assert_eq!(visit(&server, Actor::Nobody, "trip").await.1.get("views"), None);
        assert_eq!(
            find(&server, name(&linked), json!({})).await["error"]["code"],
            "MEMO_VIEW_NOT_FOUND"
        );

        publish(
            &server,
            &database,
            json!({ "slug": "list", "includesChildren": false, "allowsDuplicate": true }),
        )
        .await;
        assert_eq!(visit(&server, Actor::Nobody, "list").await.1["views"].as_array().unwrap().len(), 1);
        assert_eq!(visit(&server, Actor::Nobody, &format!("list/pages/{}", rows[0])).await.0, 404);
        let taken = send(
            &server,
            Method::POST,
            Actor::Admin,
            "/public/list/duplicate",
            &json!({ "id": id() }),
        )
        .await;
        assert_eq!(taken.body["error"]["code"], "MEMO_CANNOT_COPY");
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
