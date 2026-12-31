//! Who else may see and change a page.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, post, put},
};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson},
    memo::{
        Acceptance, Accepted, Access, Decision, Inheritance, InviteWithToken, Memo, NewAccessRequest, NewInvite, ReceivedInvite, RoleChange,
    },
    response::Success,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let changing = Router::new()
        .route("/pages/{id}/access/{userId}", put(change_role).delete(remove_member))
        .route("/pages/{id}/inheritance", put(set_inheritance))
        .route("/pages/{id}/invites", post(invite))
        .route("/pages/{id}/access-requests", post(request_access))
        .route("/access-requests/{id}", post(answer_request))
        .route("/invites/accept", post(accept_invite))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/pages/{id}/access", get(access))
        .route("/invites", get(received_invites))
        .route("/invites/{id}", delete(delete_invite))
        .merge(changing)
}

async fn access(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<Success<Access>> {
    memo.access(&user.id, page_id).await.map(Success)
}

async fn change_role(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, member_id)): Id<(Uuid, String)>,
    ValidJson(change): ValidJson<RoleChange>,
) -> Result<Success<Access>> {
    memo.change_role(&user.id, page_id, &member_id, change).await.map(Success)
}

async fn remove_member(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id((page_id, member_id)): Id<(Uuid, String)>,
) -> Result<StatusCode> {
    memo.remove_member(&user.id, page_id, &member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_inheritance(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(wanted): ValidJson<Inheritance>,
) -> Result<Success<Access>> {
    memo.set_inheritance(&user.id, page_id, wanted).await.map(Success)
}

async fn invite(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewInvite>,
) -> Result<(StatusCode, Success<InviteWithToken>)> {
    let invite = memo.invite(&user, page_id, new).await?;
    Ok((StatusCode::CREATED, Success(invite)))
}

async fn received_invites(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Vec<ReceivedInvite>>> {
    memo.received_invites(&user).await.map(Success)
}

async fn accept_invite(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(acceptance): ValidJson<Acceptance>,
) -> Result<Success<Accepted>> {
    memo.accept_invite(&user, acceptance).await.map(Success)
}

async fn delete_invite(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.delete_invite(&user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn request_access(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(new): ValidJson<NewAccessRequest>,
) -> Result<StatusCode> {
    memo.request_access(&user, page_id, new).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn answer_request(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(decision): ValidJson<Decision>,
) -> Result<StatusCode> {
    memo.answer_request(&user.id, id, decision).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
pub(super) mod tests {
    use axum::http::Method;
    use serde_json::{Value, json};

    use crate::{
        routes::memo::{
            databases::tests::{add, create_database},
            tests::{become_a, create, id, origin, post, read, refusal, refused, send, start},
        },
        testing::{Actor, TestServer},
    };

    pub const GUEST: &str = "compare-user-admin";
    const GUEST_EMAIL: &str = "Admin@example.test";

    /// Does something as the guest.
    pub async fn guest(server: &TestServer, method: Method, path: &str, body: Value) -> (u16, Value) {
        let answer = send(server, method, Actor::Admin, path, &body).await;
        let data = answer.body.get("data").or_else(|| answer.body.pointer("/error/code"));
        (answer.status.as_u16(), data.cloned().unwrap_or_default())
    }

    pub async fn see(server: &TestServer, path: &str) -> Value {
        let (status, data) = guest(server, Method::GET, path, json!({})).await;
        assert_eq!(status, 200, "{path}: {data}");
        data
    }

    pub async fn let_in(server: &TestServer, page: &str, role: &str) {
        let invite = post(
            server,
            &format!("/pages/{page}/invites"),
            json!({ "email": GUEST_EMAIL, "role": role }),
        )
        .await;
        let accepted = guest(server, Method::POST, "/invites/accept", json!({ "id": invite["id"] })).await;
        assert_eq!(accepted, (200, json!({ "pageId": page, "role": role })));
    }

    fn titles(pages: &Value) -> Vec<&str> {
        let pages = pages.as_array().unwrap().iter();
        pages.map(|page| page["title"].as_str().unwrap()).collect()
    }

    fn missing() -> (u16, Value) {
        (404, json!("MEMO_PAGE_NOT_FOUND"))
    }

    #[tokio::test]
    async fn lets_somebody_in_who_was_invited() {
        let server = start("memo_share").await;
        let top = create(&server, json!({ "kind": "folder", "title": "모두" })).await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행", "parentId": top })).await;
        let trip = create(&server, json!({ "title": "오사카", "parentId": folder, "markdown": "우유" })).await;
        let secret = create(&server, json!({ "title": "비밀", "parentId": top })).await;
        create(
            &server,
            json!({ "kind": "smart_folder", "title": "모두 보기", "parentId": folder, "filter": { "conditions": [] } }),
        )
        .await;

        let request = json!({ "email": GUEST_EMAIL, "role": "viewer" });
        let invite = post(&server, &format!("/pages/{folder}/invites"), request).await;
        assert_eq!(invite["token"].as_str().unwrap().len(), 64);
        let received = see(&server, "/invites").await;
        assert_eq!(
            (&received[0]["title"], &received[0]["from"]["name"]),
            (&json!("여행"), &json!("일반 사용자"))
        );
        let notifications = see(&server, "/notifications").await;
        assert_eq!(notifications["items"][0]["data"]["title"], "여행");
        assert_eq!(notifications["items"][0]["pageId"], Value::Null, "they cannot see it yet");
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{folder}"), json!({})).await, missing());

        let accepted = guest(&server, Method::POST, "/invites/accept", json!({ "id": invite["id"] })).await;
        assert_eq!(accepted, (200, json!({ "pageId": folder, "role": "viewer" })));
        let shared = see(&server, "/pages?view=shared").await;
        assert_eq!(
            titles(&shared["items"]),
            ["여행", "관리자 폴더"],
            "what they share themselves is here too"
        );
        assert_eq!(shared["items"][0]["parentId"], Value::Null, "what is above stays unknown");
        assert_eq!(shared["shares"][&folder]["role"], "viewer");
        assert_eq!(shared["shares"][&folder]["owner"]["name"], "일반 사용자");
        assert_eq!(titles(&read(&server, "/pages?view=shared").await["items"]), ["여행"]);

        let children = see(&server, &format!("/pages?parentId={folder}")).await;
        assert_eq!(
            titles(&children["items"]),
            ["오사카"],
            "smart folders show more than what is shared"
        );
        let detail = see(&server, &format!("/pages/{trip}")).await;
        assert_eq!(titles(&detail["path"]), ["여행"]);
        assert_eq!(detail["share"]["role"], "viewer");
        assert_eq!(see(&server, &format!("/pages/{trip}/markdown")).await["markdown"], "우유\n");
        see(&server, &format!("/pages/{trip}/document")).await;
        for page in [&secret, &top] {
            assert_eq!(guest(&server, Method::GET, &format!("/pages/{page}"), json!({})).await, missing());
        }
        let not_allowed = (403, json!("MEMO_NOT_ALLOWED"));
        for (method, path, body) in [
            (Method::PATCH, format!("/pages/{trip}"), json!({ "title": "도쿄" })),
            (Method::POST, format!("/pages/{trip}/blocks"), json!({ "markdown": "빵" })),
            (Method::POST, "/pages".to_owned(), json!({ "parentId": folder })),
            (Method::POST, format!("/pages/{trip}/trash"), json!({})),
            (Method::GET, format!("/pages/{trip}/versions"), json!({})),
            (Method::POST, format!("/pages/{folder}/invites"), json!({ "role": "viewer" })),
        ] {
            assert_eq!(guest(&server, method, &path, body).await, not_allowed, "{path}");
        }

        // Nobody else sees what the guest has chosen for themselves.
        let state = json!({ "favoritePosition": "a0", "visited": true });
        let (status, page) = guest(&server, Method::PUT, &format!("/pages/{trip}/state"), state).await;
        assert_eq!((status, &page["favoritePosition"]), (200, &json!("a0")));
        assert_eq!(read(&server, &format!("/pages/{trip}")).await["favoritePosition"], Value::Null);

        let left = guest(&server, Method::DELETE, &format!("/pages/{folder}/access/{GUEST}"), json!({})).await;
        assert_eq!(left.0, 204);
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{trip}"), json!({})).await, missing());
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_nobody_where_a_page_was_written() {
        let server = start("memo_share_origin").await;
        become_a(&server, "admin").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행", "origin": origin() })).await;
        let page = create(&server, json!({ "parentId": folder, "title": "첫날", "origin": origin() })).await;
        let_in(&server, &folder, "editor").await;
        for path in [
            format!("/pages/{page}"),
            format!("/pages?parentId={folder}"),
            "/pages?view=shared".to_owned(),
            "/changes".to_owned(),
        ] {
            let seen = see(&server, &path).await.to_string();
            assert!(seen.contains("\"origin\":null") && !seen.contains("서울숲"), "{path}: {seen}");
        }
        let path = format!("/pages/{page}");
        let (_, renamed) = guest(&server, Method::PATCH, &path, json!({ "title": "둘째 날" })).await;
        assert_eq!((&renamed["title"], &renamed["origin"]), (&json!("둘째 날"), &Value::Null));
        for change in [origin(), Value::Null] {
            let refusal = guest(&server, Method::PATCH, &path, json!({ "origin": change })).await;
            assert_eq!(refusal, (403, json!("MEMO_NOT_ALLOWED")));
        }
        // What the guest writes stays, without telling the owner where.
        let new = json!({ "parentId": folder, "title": "손님", "origin": origin() });
        let (status, written) = guest(&server, Method::POST, "/pages", new).await;
        assert_eq!((status, &written["origin"]), (201, &Value::Null));
        let written = read(&server, &format!("/pages/{}", written["id"].as_str().unwrap())).await;
        assert_eq!(written["origin"], Value::Null);
        assert_eq!(read(&server, &path).await["origin"], origin());

        post(&server, &format!("/pages/{page}/duplicate"), json!({})).await;
        send(
            &server,
            Method::PUT,
            Actor::User,
            &format!("{path}/publication"),
            &json!({ "slug": "first-day" }),
        )
        .await;
        let public = server.get(Actor::Nobody, "/api/memo/public/first-day").await;
        assert_eq!(public.status, 200, "{}", public.body);
        assert!(!public.body.to_string().contains("서울숲"));
        server.stop().await;
    }

    #[tokio::test]
    async fn lets_editors_write_where_they_were_let_in() {
        let server = start("memo_share_edit").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let inner = create(&server, json!({ "kind": "folder", "title": "준비", "parentId": folder })).await;
        let trip = create(&server, json!({ "title": "오사카", "parentId": folder })).await;
        let other = create(&server, json!({ "title": "다른 것" })).await;
        let_in(&server, &folder, "editor").await;

        let (status, _) = guest(&server, Method::POST, &format!("/pages/{trip}/blocks"), json!({ "markdown": "빵" })).await;
        assert_eq!(status, 200);
        assert_eq!(read(&server, &format!("/pages/{trip}/markdown")).await["markdown"], "빵\n");
        let history = read(&server, &format!("/pages/{trip}/history")).await;
        assert_eq!(history["items"][0]["userName"], "관리자");

        let own = guest(&server, Method::POST, "/pages", json!({ "title": "내 것" })).await.1;
        let (new, mine) = (id(), id());
        let mutations = json!([
            { "id": id(), "type": "page.create", "page": { "id": mine, "title": "내 폴더의 것" } },
            { "id": id(), "type": "page.create", "page": { "id": new, "title": "짐", "parentId": folder } },
            { "id": id(), "type": "page.update", "pageId": new, "changes": { "title": "짐 싸기" } },
            { "id": id(), "type": "page.move", "pageId": new, "parentId": inner },
            { "id": id(), "type": "page.update", "pageId": other, "changes": { "title": "바꾸기" } },
            { "id": id(), "type": "page.trash", "pageId": folder },
            { "id": id(), "type": "page.move", "pageId": trip, "parentId": null },
            { "id": id(), "type": "page.move", "pageId": trip, "parentId": own["parentId"] },
            { "id": id(), "type": "page.move", "pageId": own["id"], "parentId": folder },
            { "id": id(), "type": "page.trash", "pageId": trip },
        ]);
        let (status, outcomes) = guest(&server, Method::POST, "/mutations", json!({ "mutations": mutations })).await;
        assert_eq!(status, 200);
        let outcomes: Vec<_> = outcomes["results"].as_array().unwrap().iter().collect();
        let codes = outcomes.iter().map(|outcome| outcome["error"]["code"].as_str());
        assert_eq!(
            codes.collect::<Vec<_>>(),
            [
                None,
                None,
                None,
                None,
                Some("MEMO_PAGE_NOT_FOUND"),
                Some("MEMO_NOT_ALLOWED"),
                Some("MEMO_NOT_ALLOWED"),
                Some("MEMO_OTHER_SPACE"),
                Some("MEMO_OTHER_SPACE"),
                None,
            ]
        );
        assert_eq!(
            titles(&read(&server, &format!("/pages?parentId={inner}")).await["items"]),
            ["짐 싸기"]
        );
        assert_eq!(titles(&read(&server, "/pages?view=trash").await["items"]), ["오사카"]);
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{mine}"), json!({})).await.0, 200);
        assert_eq!(
            refusal(&server, Method::GET, &format!("/pages/{mine}"), json!({})).await,
            refused(404, "MEMO_PAGE_NOT_FOUND")
        );
        // The name of a page that is there already shows nothing of it.
        let guess = json!({ "id": other, "parentId": folder });
        assert_eq!(guest(&server, Method::POST, "/pages", guess).await, missing());

        // It goes with what it is in.
        post(&server, &format!("/pages/{inner}/move"), json!({ "parentId": null })).await;
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{new}"), json!({})).await, missing());
        post(&server, &format!("/pages/{inner}/move"), json!({ "parentId": folder })).await;
        see(&server, &format!("/pages/{new}")).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn names_who_looks_after_a_page() {
        let server = start("memo_page_owner").await;
        let page = create(&server, json!({ "title": "휴가 규정" })).await;
        let path = format!("/pages/{page}");
        let before = read(&server, &path).await;
        let me = before["createdBy"].clone();
        assert_eq!(
            (&before["updatedBy"], &before["ownerId"], &before["verification"]),
            (&me, &json!(null), &json!(null))
        );
        assert_eq!(before["people"][0]["id"], me);
        let own = async |owner: Value| refusal(&server, Method::PATCH, &path, json!({ "ownerId": owner })).await;
        assert_eq!(own(json!(GUEST)).await, refused(404, "MEMO_MEMBER_NOT_FOUND"), "who cannot see it");
        let_in(&server, &page, "editor").await;
        assert_eq!(own(json!(GUEST)).await, (200, String::new()));

        // Somebody else says that it is right.
        let verify = json!({ "verification": { "until": "2027-06-01", "by": me } });
        assert_eq!(guest(&server, Method::PATCH, &path, verify).await.0, 200);
        let after = read(&server, &path).await;
        assert_eq!((&after["ownerId"], &after["updatedBy"]), (&json!(GUEST), &json!(GUEST)));
        assert_eq!(
            (&after["verification"]["until"], &after["verification"]["by"]),
            (&json!("2027-06-01"), &json!(GUEST))
        );
        assert!(after["verification"]["at"].is_string());
        assert_eq!(after["updatedAt"], before["updatedAt"], "the page says the same as before");
        assert_eq!(after["people"].as_array().unwrap().len(), 2);

        let clear = json!({ "ownerId": null, "verification": null });
        assert_eq!(refusal(&server, Method::PATCH, &path, clear).await, (200, String::new()));
        let cleared = read(&server, &path).await;
        assert_eq!((&cleared["ownerId"], &cleared["verification"]), (&json!(null), &json!(null)));
    }

    #[tokio::test]
    async fn lets_owners_decide_who_sees_what() {
        let server = start("memo_share_roles").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let trip = create(&server, json!({ "title": "오사카", "parentId": folder })).await;
        let gift = create(&server, json!({ "title": "선물", "parentId": folder })).await;
        let_in(&server, &folder, "manager").await;
        let (of_trip, of_gift) = (format!("/pages/{trip}/access"), format!("/pages/{gift}/access"));

        let access = read(&server, &of_trip).await;
        assert_eq!(access["role"], "owner");
        let member = &access["members"][0];
        assert_eq!(
            [&member["id"], &member["role"], &member["isInherited"], &member["pageTitle"]],
            [&json!(GUEST), &json!("manager"), &json!(true), &json!("여행")]
        );
        let to_guest = async |path: &str, role: &str| {
            let answer = send(
                &server,
                Method::PUT,
                Actor::User,
                &format!("{path}/{GUEST}"),
                &json!({ "role": role }),
            )
            .await;
            (answer.status.as_u16(), answer.body["error"]["code"].clone())
        };
        assert_eq!(
            to_guest(&of_trip, "viewer").await,
            (409, json!("MEMO_ACCESS_INHERITED")),
            "the widest counts"
        );
        assert_eq!(to_guest(&of_trip, "none").await, (200, Value::Null));
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{trip}"), json!({})).await, missing());
        assert_eq!(see(&server, &format!("/pages/{folder}")).await["childCount"], 1);
        assert_eq!(read(&server, &of_trip).await["members"][0]["role"], "none");

        let cut = send(
            &server,
            Method::PUT,
            Actor::User,
            &format!("/pages/{gift}/inheritance"),
            &json!({ "inherits": false }),
        )
        .await;
        let members = &cut.body["data"]["members"];
        assert_eq!(
            (&members[0]["role"], &members[0]["isInherited"]),
            (&json!("manager"), &json!(false))
        );
        let removed = send(&server, Method::DELETE, Actor::User, &format!("{of_gift}/{GUEST}"), &json!({})).await;
        assert_eq!(removed.status.as_u16(), 204);
        assert_eq!(guest(&server, Method::GET, &format!("/pages/{gift}"), json!({})).await, missing());
        for (role, member) in [("owner", GUEST), ("viewer", "compare-user-other")] {
            let answer = send(
                &server,
                Method::PUT,
                Actor::User,
                &format!("{of_gift}/{member}"),
                &json!({ "role": role }),
            )
            .await;
            assert!(answer.status.is_client_error(), "{role}");
        }

        // Somebody who only sees the page does not learn how to reach the others.
        assert_eq!(to_guest(&format!("/pages/{folder}/access"), "viewer").await.0, 200);
        let access = see(&server, &format!("/pages/{folder}/access")).await;
        assert_eq!(access["members"][0]["email"], Value::Null);
        assert_eq!(access["invites"], json!([]));

        let locked = post(&server, "/pages", json!({ "title": "일기", "parentId": folder })).await["id"].clone();
        let lock = json!({ "revision": 0, "content": "AAAA", "encryption": {}, "fileIds": [] });
        let answer = send(
            &server,
            Method::POST,
            Actor::User,
            &format!("/pages/{}/lock", locked.as_str().unwrap()),
            &lock,
        )
        .await;
        assert!(answer.status.is_client_error());
        let notes = read(&server, "/bootstrap").await["folders"][0]["id"].clone();
        assert_eq!(
            refusal(
                &server,
                Method::POST,
                &format!("/pages/{}/invites", notes.as_str().unwrap()),
                json!({ "role": "viewer" })
            )
            .await,
            refused(409, "MEMO_CANNOT_SHARE")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn lets_people_come_by_link_and_ask() {
        let server = start("memo_share_link").await;
        let trip = create(&server, json!({ "title": "오사카" })).await;
        let invites = format!("/pages/{trip}/invites");
        let personal = post(&server, &invites, json!({ "email": GUEST_EMAIL, "role": "viewer" })).await;
        let accept = async |actor: Actor, body: Value| {
            let answer = send(&server, Method::POST, actor, "/invites/accept", &body).await;
            (answer.status.as_u16(), answer.body["error"]["code"].clone())
        };
        let by_token = json!({ "token": personal["token"] });
        assert_eq!(accept(Actor::Editor, by_token.clone()).await, (403, json!("MEMO_INVITE_FOR_OTHER")));
        let by_id = json!({ "id": personal["id"] });
        assert_eq!(accept(Actor::Editor, by_id).await, (404, json!("MEMO_INVITE_NOT_FOUND")));
        assert_eq!(accept(Actor::Admin, by_token.clone()).await, (200, Value::Null));
        assert_eq!(accept(Actor::Admin, by_token).await.0, 404, "it only works once");

        let link = post(&server, &invites, json!({ "role": "commenter" })).await;
        for actor in [Actor::Admin, Actor::Editor, Actor::User] {
            assert_eq!(accept(actor, json!({ "token": link["token"] })).await, (200, Value::Null));
        }
        let access = read(&server, &format!("/pages/{trip}/access")).await;
        assert_eq!(access["members"].as_array().unwrap().len(), 2, "the owner is none of them");
        assert_eq!(access["invites"][0]["email"], Value::Null);
        assert_eq!(access["invites"][0].get("token"), None);
        let path = format!("/invites/{}", link["id"].as_str().unwrap());
        assert_eq!(guest(&server, Method::DELETE, &path, json!({})).await.0, 404);
        assert_eq!(
            send(&server, Method::DELETE, Actor::User, &path, &json!({})).await.status.as_u16(),
            204
        );
        assert_eq!(accept(Actor::Editor, json!({ "token": link["token"] })).await.0, 404);

        let ask = json!({ "role": "editor", "message": "같이 고치고 싶어요" });
        for page in [&trip, &id()] {
            let asked = guest(&server, Method::POST, &format!("/pages/{page}/access-requests"), ask.clone()).await;
            assert_eq!(asked.0, 204, "nobody learns which pages there are");
        }
        guest(&server, Method::POST, &format!("/pages/{trip}/access-requests"), ask).await;
        let notifications = read(&server, "/notifications").await;
        assert_eq!(notifications["items"].as_array().unwrap().len(), 1);
        assert_eq!(notifications["items"][0]["kind"], "access_request");
        let requests = read(&server, &format!("/pages/{trip}/access")).await["requests"].clone();
        assert_eq!(requests[0]["message"], "같이 고치고 싶어요");
        let answer = format!("/access-requests/{}", requests[0]["id"].as_str().unwrap());
        assert_eq!(guest(&server, Method::POST, &answer, json!({ "role": "editor" })).await.0, 404);
        assert_eq!(
            send(&server, Method::POST, Actor::User, &answer, &json!({ "role": "editor" }))
                .await
                .status
                .as_u16(),
            204
        );
        assert_eq!(see(&server, &format!("/pages/{trip}")).await["share"]["role"], "editor");
        server.stop().await;
    }

    async fn changes(server: &TestServer, cursor: &str) -> Value {
        see(server, &format!("/changes?cursor={cursor}")).await
    }

    #[tokio::test]
    async fn tells_guests_what_has_changed() {
        let server = start("memo_share_sync").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "여행" })).await;
        let trip = create(&server, json!({ "title": "오사카", "parentId": folder })).await;
        let secret = create(&server, json!({ "title": "비밀" })).await;
        let before = see(&server, "/changes").await;
        assert_eq!(before.get("received"), None);
        let_in(&server, &folder, "viewer").await;

        let first = changes(&server, before["nextCursor"].as_str().unwrap()).await;
        let received = &first["received"][0];
        assert_eq!(received["isReset"], true);
        assert_eq!(received["owner"]["name"], "일반 사용자");
        let mut known = titles(&received["pages"]);
        known.sort_unstable();
        assert_eq!(known, ["여행", "오사카"]);
        assert_eq!(received["roles"], json!({ folder.clone(): "viewer", trip.clone(): "viewer" }));
        let mut cursor = first["nextCursor"].as_str().unwrap().to_owned();
        assert_eq!(changes(&server, &cursor).await.get("received"), None, "nothing is new");

        for (page, title) in [(&trip, "교토"), (&secret, "더 비밀")] {
            let answer = send(
                &server,
                Method::PATCH,
                Actor::User,
                &format!("/pages/{page}"),
                &json!({ "title": title }),
            )
            .await;
            assert_eq!(answer.status.as_u16(), 200);
        }
        let second = changes(&server, &cursor).await;
        assert_eq!(second["received"][0]["isReset"], false);
        assert_eq!(titles(&second["received"][0]["pages"]), ["교토"]);
        assert!(!second.to_string().contains(&secret), "nobody hears of what is not shared");

        // In small steps it is the same.
        let mut found = Vec::new();
        let mut step = String::new();
        loop {
            let answer = see(&server, &format!("/changes?limit=1{step}")).await;
            for received in answer["received"].as_array().into_iter().flatten() {
                found.extend(titles(&received["pages"]).into_iter().map(str::to_owned));
            }
            step = format!("&cursor={}", answer["nextCursor"].as_str().unwrap());
            if answer["hasMore"] == false {
                break;
            }
        }
        found.sort_unstable();
        assert_eq!(found, ["교토", "여행"]);

        cursor = second["nextCursor"].as_str().unwrap().to_owned();
        post(&server, &format!("/pages/{trip}/trash"), json!({})).await;
        let third = changes(&server, &cursor).await;
        assert_eq!(third["received"][0]["removed"], json!([trip]));
        assert_eq!(third["received"][0]["pages"], json!([]));
        cursor = third["nextCursor"].as_str().unwrap().to_owned();
        let path = format!("/pages/{folder}/access/{GUEST}");
        assert_eq!(
            send(&server, Method::DELETE, Actor::User, &path, &json!({})).await.status.as_u16(),
            204
        );
        let last = changes(&server, &cursor).await;
        assert_eq!(last["leftSpaceIds"], json!([received["spaceId"]]));
        cursor = last["nextCursor"].as_str().unwrap().to_owned();
        assert_eq!(changes(&server, &cursor).await.get("leftSpaceIds"), None);
        server.stop().await;
    }

    #[tokio::test]
    async fn opens_databases_to_guests() {
        let server = start("memo_share_database").await;
        let (database, source) = create_database(&server, "할 일").await;
        let (_, hidden_source) = create_database(&server, "가계부").await;
        let amount = add(&server, &source, json!({ "name": "금액", "type": "number" })).await;
        let amount = amount["id"].as_str().unwrap();
        let row = create(
            &server,
            json!({ "title": "장보기", "sourceId": source, "values": { amount: { "number": 3.0 } } }),
        )
        .await;
        let gift = create(
            &server,
            json!({ "title": "선물", "sourceId": source, "values": { amount: { "number": 5.0 } } }),
        )
        .await;
        let_in(&server, &database, "viewer").await;
        let kept = json!({ "role": "none" });
        let path = format!("/pages/{gift}/access/{GUEST}");
        assert_eq!(send(&server, Method::PUT, Actor::User, &path, &kept).await.status.as_u16(), 200);

        assert_eq!(see(&server, &format!("/databases/{database}")).await["sources"][0]["id"], source);
        let query = json!({ "calculations": [{ "propertyId": amount, "function": "sum" }] });
        let (status, rows) = guest(&server, Method::POST, &format!("/sources/{source}/query"), query).await;
        assert_eq!((status, titles(&rows["items"])), (200, vec!["장보기"]));
        assert_eq!(
            (&rows["count"], &rows["calculations"][0]["value"]),
            (&json!(1), &json!(3.0)),
            "without what is hidden"
        );
        assert_eq!(
            guest(&server, Method::POST, &format!("/sources/{hidden_source}/query"), json!({}))
                .await
                .0,
            404
        );
        let detail = see(&server, &format!("/pages/{row}")).await;
        assert_eq!(detail["values"][amount]["number"], 3.0);

        let write = json!({ "rows": [{ "pageId": row, "values": { amount: { "number": 4.0 } } }] });
        let rows = format!("/sources/{source}/values");
        assert_eq!(
            guest(&server, Method::PATCH, &rows, write.clone()).await,
            (403, json!("MEMO_NOT_ALLOWED"))
        );
        let role = async |role: &str| {
            let path = format!("/pages/{database}/access/{GUEST}");
            let answer = send(&server, Method::PUT, Actor::User, &path, &json!({ "role": role })).await;
            assert_eq!(answer.status.as_u16(), 200, "{}", answer.body);
        };
        role("content_editor").await;
        assert_eq!(guest(&server, Method::PATCH, &rows, write).await.0, 200);
        let of_gift = json!({ "rows": [{ "pageId": gift, "values": { amount: { "number": 0.0 } } }] });
        assert_eq!(guest(&server, Method::PATCH, &rows, of_gift).await, missing());
        let new = json!({ "title": "청소", "sourceId": source });
        assert_eq!(guest(&server, Method::POST, "/pages", new).await.0, 201);
        let properties = format!("/sources/{source}/properties");
        let property = json!({ "name": "메모", "type": "text" });
        assert_eq!(
            guest(&server, Method::POST, &properties, property.clone()).await,
            (403, json!("MEMO_NOT_ALLOWED"))
        );
        role("editor").await;
        assert_eq!(guest(&server, Method::POST, &properties, property).await.0, 201);
        let relation = json!({ "name": "가계부", "type": "relation", "config": { "relation": { "sourceId": hidden_source } } });
        assert_eq!(
            guest(&server, Method::POST, &properties, relation.clone()).await,
            (403, json!("MEMO_NOT_ALLOWED"))
        );

        // What the owner has linked shows nothing of the other database.
        add(&server, &source, relation).await;
        let rollup = json!({ "name": "합", "type": "formula", "config": { "formula": { "expression": "1 + 1" } } });
        assert_eq!(
            guest(&server, Method::POST, &properties, rollup).await,
            (403, json!("MEMO_NOT_ALLOWED"))
        );
        server.stop().await;
    }
}
