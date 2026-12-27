use axum::http::Method;
use serde_json::{Value, json};
use tokio::join;

use super::{Person, Site, each, list, pictures, text};

const DUPLICATE: (u16, &str, &str) = (400, "VALIDATION_ERROR", "error.reportDuplicate");
const NO_REPORT: (u16, &str, &str) = (404, "NOT_FOUND", "error.reportNotFound");

impl Site {
    async fn report(&self, person: Person, kind: &str, target_id: &str) -> String {
        let report = json!({ "kind": kind, "targetId": target_id, "reason": "spam", "memo": " 메모 " });
        text(&self.post(person, "/reports", report).await.data()["id"])
    }

    /// Lets the administrator do something about a report.
    async fn handle(&self, report_id: &str, action: &str) -> super::Reply {
        self.post(Person::Owner, &format!("/admin/reports/{report_id}/{action}"), Value::Null)
            .await
    }

    async fn open_reports(&self) -> Value {
        self.get(Person::Owner, "/admin/reports").await.data()["data"].clone()
    }

    /// When a row was deleted or handled, as the database has it.
    async fn time_of(&self, column: &str, table: &str, id: &str) -> Option<String> {
        let sql = format!("SELECT CAST({column} AS CHAR) FROM {table} WHERE id = ?");
        let time = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id);
        time.fetch_one(&self.server.database).await.unwrap()
    }
}

#[tokio::test]
async fn tells_administrators_what_reports_are_about() {
    let site = Site::start("reports").await;
    let (first, second) = (
        site.write_post(Person::Editor, "free", "첫 글").await,
        site.write_post(Person::Editor, "qna", "둘째 글").await,
    );
    let comment = site.comment(Person::Viewer, &first, None).await;
    let on_deleted = site.comment(Person::Viewer, &second, None).await;
    let shown = |label: &str, href: Option<&str>| json!(["visible", label, href]);
    let hidden = |state: &str| json!([state, null, null]);
    let href = format!("/boards/free/{first}");
    let targets = [
        ("post", first.as_str(), shown("첫 글", Some(&href))),
        ("post", &second, hidden("deleted")),
        ("post", "nothing", hidden("missing")),
        ("comment", &comment, shown("댓글", Some(&href))),
        ("comment", &on_deleted, shown("댓글", None)),
        ("comment", "nothing", hidden("missing")),
        // The kind says what an identifier is.
        ("comment", &first, hidden("missing")),
        ("user", Person::Editor.id(), shown("editor", Some("/u/editor"))),
        ("user", Person::Stranger.id(), shown("남", None)),
        ("user", "nobody", hidden("withdrawn")),
    ];
    for (minute, (kind, id, _)) in targets.iter().enumerate() {
        let report = site.report(Person::Viewer, kind, id).await;
        site.run(&format!(
            "UPDATE trip_report SET created_at = '2026-01-01' - INTERVAL {minute} MINUTE WHERE id = '{report}'"
        ))
        .await;
    }
    site.delete(Person::Editor, &format!("/posts/{second}")).await.data();
    let reports = site.get(Person::Owner, "/admin/reports?page=9").await.data();
    assert_eq!(
        reports["pagination"],
        json!({ "page": 1, "limit": 20, "total": 10, "totalPages": 1 })
    );
    for (report, (kind, id, target)) in list(&reports["data"]).iter().zip(&targets) {
        let about = json!([report["targetState"], report["targetLabel"], report["targetHref"]]);
        assert_eq!((&report["kind"], &report["targetId"], &about), (&json!(kind), &json!(id), target));
    }
    let report = &reports["data"][0];
    assert_eq!(
        *report,
        json!({
            "id": report["id"], "kind": "post", "targetId": first, "reason": "spam", "memo": "메모", "status": "open",
            "reporter": { "id": Person::Viewer.id(), "name": "구경꾼", "username": "viewer", "image": null },
            "targetState": "visible", "targetLabel": "첫 글", "targetHref": href, "createdAt": "2026-01-01T00:00:00.000Z",
        })
    );

    for (field, value, message) in [
        ("kind", json!("trip"), "validation.reportKindRequired"),
        ("targetId", json!(""), "validation.reportTargetNotFound"),
        ("targetId", json!("a".repeat(37)), "validation.reportTargetNotFound"),
        ("targetId", json!(null), "error.invalidInput"),
        ("reason", json!("rude"), "validation.reportReasonRequired"),
        ("memo", json!("a".repeat(501)), "validation.memoTooLong"),
    ] {
        let mut report = json!({ "kind": "user", "targetId": "new", "reason": "spam" });
        report[field] = value;
        let refused = site.post(Person::Viewer, "/reports", report).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", message), "{field}");
    }
    let again = json!({ "kind": "post", "targetId": first, "reason": "other" });
    assert_eq!(site.post(Person::Viewer, "/reports", again.clone()).await.failure(), DUPLICATE);
    let send = || site.post(Person::Stranger, "/reports", again.clone());
    let (one, other) = join!(send(), send());
    let mut statuses = [one.status, other.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 400]);
    site.stop().await;
}

#[tokio::test]
async fn only_brings_back_what_the_same_report_has_hidden() {
    let site = Site::start("hide").await;
    let post = site.write_post(Person::Editor, "free", "글").await;
    let (first, second) = (
        site.report(Person::Viewer, "post", &post).await,
        site.report(Person::Stranger, "post", &post).await,
    );
    let is_shown = async || site.get(Person::Nobody, &format!("/posts/{post}")).await.status == 200;
    let hidden = |id: &str| json!({ "id": id, "status": "hidden", "postId": post });
    let open = |id: &str, post_id: Option<&str>| json!({ "id": id, "status": "open", "postId": post_id });
    assert_eq!(site.handle(&first, "hide").await.data(), hidden(&first));
    assert!(!is_shown().await);
    let hidden_at = site.time_of("deleted_at", "trip_post", &post).await;
    assert!(hidden_at.is_some());
    assert_eq!(site.time_of("handled_at", "trip_report", &first).await, hidden_at);
    // Hiding it twice keeps the time, or the post could not come back.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    assert_eq!(site.handle(&first, "hide").await.data(), hidden(&first));
    assert_eq!(site.time_of("handled_at", "trip_report", &first).await, hidden_at);
    // The other report comes too late to hide anything, so it does not bring anything back either.
    assert_eq!(site.handle(&second, "hide").await.data(), hidden(&second));
    assert_eq!(site.time_of("deleted_at", "trip_post", &post).await, hidden_at);
    assert_eq!(site.open_reports().await, json!([]));
    assert_eq!(site.handle(&second, "reopen").await.data(), open(&second, Some(&post)));
    assert!(!is_shown().await);
    assert_eq!(site.handle(&first, "reopen").await.data(), open(&first, Some(&post)));
    assert!(is_shown().await);
    assert_eq!(
        site.count("trip_report WHERE status = 'open' AND handled_by IS NULL AND handled_at IS NULL")
            .await,
        2
    );

    // What the author has deleted stays that way.
    site.delete(Person::Editor, &format!("/posts/{post}")).await.data();
    site.handle(&first, "hide").await.data();
    site.handle(&first, "reopen").await.data();
    assert!(!is_shown().await);
    let restore = format!("/admin/posts/{post}/restore");
    assert_eq!(site.post(Person::Owner, &restore, Value::Null).await.data(), json!({ "id": post }));
    assert!(is_shown().await);
    let missing = (404, "NOT_FOUND", "error.postNotFound");
    assert_eq!(site.post(Person::Owner, &restore, Value::Null).await.failure(), missing);

    let dismissed = json!({ "id": first, "status": "dismissed" });
    assert_eq!(site.handle(&first, "dismiss").await.data(), dismissed);
    assert!(is_shown().await);
    assert_eq!(site.handle(&first, "reopen").await.data(), open(&first, None));
    let gone = site.report(Person::Viewer, "comment", "nothing").await;
    assert_eq!(
        site.handle(&gone, "hide").await.data(),
        json!({ "id": gone, "status": "hidden", "postId": null })
    );
    let user = site.report(Person::Viewer, "user", Person::Editor.id()).await;
    assert_eq!(
        site.handle(&user, "hide").await.failure(),
        (400, "VALIDATION_ERROR", "error.cannotHideUserReport")
    );
    for action in ["hide", "dismiss", "ban", "reopen"] {
        assert_eq!(site.handle(super::UNKNOWN, action).await.failure(), NO_REPORT, "{action}");
    }
    site.stop().await;
}

#[tokio::test]
async fn lists_what_can_be_undone() {
    let site = Site::start("undo").await;
    let (hidden, deleted) = (
        site.write_post(Person::Editor, "free", "숨긴 글").await,
        site.write_post(Person::Editor, "free", "지운 글").await,
    );
    let comment = site.comment(Person::Viewer, &hidden, None).await;
    let handled = async || site.get(Person::Owner, "/admin/reports?status=handled").await.data();
    let reports = [
        site.report(Person::Viewer, "post", &hidden).await,
        site.report(Person::Stranger, "comment", &comment).await,
        site.report(Person::Viewer, "post", &deleted).await,
        site.report(Person::Viewer, "user", Person::Editor.id()).await,
    ];
    assert_eq!(handled().await["data"], json!([]));
    site.delete(Person::Editor, &format!("/posts/{deleted}")).await.data();
    for (report, action) in reports.iter().zip(["hide", "hide", "hide", "dismiss"]) {
        site.handle(report, action).await.data();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(site.open_reports().await, json!([]));
    let list = handled().await;
    assert_eq!(list["pagination"]["total"], 4);
    assert_eq!(each(&list["data"], "id"), json!([reports[3], reports[2], reports[1], reports[0]]));
    assert_eq!(each(&list["data"], "status"), json!(["dismissed", "hidden", "hidden", "hidden"]));
    // What its author has deleted is still not shown.
    assert_eq!(each(&list["data"], "targetLabel"), json!(["editor", null, "댓글", "숨긴 글"]));
    assert_eq!(
        each(&list["data"], "targetState"),
        json!(["visible", "deleted", "deleted", "deleted"])
    );
    assert!(list["data"][0]["handledAt"].is_string());
    site.handle(&reports[1], "reopen").await.data();
    assert_eq!(handled().await["pagination"]["total"], 3);

    // Posts that an administrator deleted without a report.
    let removed = async || site.get(Person::Owner, "/admin/posts/removed").await.data();
    assert_eq!(removed().await["data"], json!([]));
    let post = site.write_post(Person::Viewer, "qna", "관리자가 지운 글").await;
    site.delete(Person::Owner, &format!("/posts/{post}")).await.data();
    let own = site.write_post(Person::Owner, "free", "관리자의 글").await;
    site.delete(Person::Owner, &format!("/posts/{own}")).await.data();
    let list = removed().await;
    let removed_at = &list["data"][0]["removedAt"];
    assert!(removed_at.is_string());
    assert_eq!(
        list["data"],
        json!([{
            "id": post, "title": "관리자가 지운 글", "excerpt": "관리자가 지운 글", "boardKey": "qna", "removedAt": removed_at,
            "author": { "id": Person::Viewer.id(), "name": "구경꾼", "username": "viewer", "image": null },
        }])
    );
    site.post(Person::Owner, &format!("/admin/posts/{post}/restore"), Value::Null)
        .await
        .data();
    assert_eq!(removed().await["data"], json!([]));
    site.delete(Person::Viewer, &format!("/posts/{post}")).await.data();
    assert_eq!(removed().await["data"], json!([]), "the author did it this time");
    site.stop().await;
}

#[tokio::test]
async fn takes_points_back_with_a_hidden_answer() {
    let site = Site::start("hide_answer").await;
    let post = site.write_post(Person::Editor, "qna", "질문").await;
    let answer = site.comment(Person::Viewer, &post, None).await;
    let reply = site.comment(Person::Editor, &post, Some(&answer)).await;
    let accept = async || {
        let path = format!("/posts/{post}/accepted-comment");
        site.put(Person::Editor, &path, json!({ "commentId": answer })).await.data();
    };
    accept().await;
    assert_eq!(site.points(Person::Viewer).await, 12);
    let report = site.report(Person::Stranger, "comment", &answer).await;
    for _ in 0..2 {
        let hidden = site.handle(&report, "hide").await.data();
        assert_eq!(hidden["postId"], post);
        assert_eq!(site.points(Person::Viewer).await, 2);
        let shown = site.show_post(&post).await;
        assert_eq!((&shown["commentCount"], &shown["hasAcceptedComment"]), (&json!(1), &json!(false)));
        let comments = site.comments(Person::Nobody, &post).await;
        assert_eq!(each(&comments, "body"), json!([null, "댓글"]));
        assert_eq!(
            site.time_of("deleted_at", "trip_comment", &answer).await,
            site.time_of("handled_at", "trip_report", &report).await
        );
    }
    // The comment comes back, but not as the accepted one, and neither do the points.
    site.handle(&report, "reopen").await.data();
    let comments = site.comments(Person::Nobody, &post).await;
    assert_eq!(each(&comments, "id"), json!([answer, reply]));
    assert_eq!(each(&comments, "isAccepted"), json!([false, false]));
    assert_eq!(site.show_post(&post).await["commentCount"], 2);
    assert_eq!(site.points(Person::Viewer).await, 2);
    accept().await;
    assert_eq!(site.points(Person::Viewer).await, 12);

    // While one is hidden and another is written, the number still ends up right.
    let path = format!("/posts/{post}/comments");
    let body = json!({ "body": "a" });
    let (hidden, written) = join!(site.handle(&report, "hide"), site.post(Person::Stranger, &path, body));
    assert_eq!((hidden.status, written.status), (200, 200));
    assert_eq!(site.show_post(&post).await["commentCount"], 2);
    site.stop().await;
}

#[tokio::test]
async fn bans_people_from_this_site_only() {
    let site = Site::start("bans").await;
    let post = site.write_post(Person::Editor, "free", "글").await;
    let report = site.report(Person::Viewer, "post", &post).await;
    assert_eq!(
        site.handle(&report, "ban").await.data(),
        json!({ "id": report, "status": "banned" })
    );
    assert_eq!(
        site.count("trip_profile WHERE username = 'editor' AND banned AND ban_reason = 'spam'")
            .await,
        1
    );
    assert_eq!(site.get(Person::Editor, "/trips").await.status, 401);
    let elsewhere = site.server.get(crate::testing::Actor::User, "/api/auth/get-session").await;
    assert_eq!(elsewhere.body["user"]["id"], Person::Editor.id());
    // What they wrote stays, and only administrators hear about the ban.
    site.show_post(&post).await;
    let is_banned = async |person: Person| site.get(person, "/profiles/editor").await.data()["isBanned"].clone();
    assert_eq!(
        (is_banned(Person::Owner).await, is_banned(Person::Viewer).await),
        (json!(true), Value::Null)
    );
    assert_eq!(site.handle(&report, "reopen").await.data()["postId"], Value::Null);
    assert_eq!(site.get(Person::Editor, "/trips").await.status, 200);
    assert_eq!(is_banned(Person::Owner).await, false);
    // Dismissing does not touch the ban of another report.
    let path = format!("/admin/users/{}/ban", Person::Editor.id());
    let judged = json!({ "userId": Person::Editor.id() });
    assert_eq!(site.put(Person::Owner, &path, Value::Null).await.data(), judged);
    assert_eq!(
        site.count("trip_profile WHERE username = 'editor' AND ban_reason = 'No reason'")
            .await,
        1
    );
    site.handle(&report, "dismiss").await.data();
    site.handle(&report, "reopen").await.data();
    assert_eq!(is_banned(Person::Owner).await, true);
    assert_eq!(site.delete(Person::Owner, &path).await.data(), judged);
    assert_eq!(site.count("trip_profile WHERE banned OR ban_reason IS NOT NULL").await, 0);

    // Nobody can lock themselves out, whatever way they take.
    let own = site.write_post(Person::Owner, "free", "관리자의 글").await;
    let about_owner = site.report(Person::Viewer, "post", &own).await;
    let itself = (400, "VALIDATION_ERROR", "error.invalidInput");
    assert_eq!(site.handle(&about_owner, "ban").await.failure(), itself);
    for id in [Person::Owner.id().to_owned(), Person::Owner.id().to_uppercase()] {
        let refused = site.put(Person::Owner, &format!("/admin/users/{id}/ban"), Value::Null).await;
        assert_eq!(refused.failure(), itself, "{id}");
    }
    let missing = (404, "NOT_FOUND", "error.profileNotFound");
    for method in [Method::PUT, Method::DELETE] {
        let refused = site.send(Person::Owner, method, "/admin/users/nobody/ban", &Value::Null).await;
        assert_eq!(refused.failure(), missing);
    }
    let about_nobody = site.report(Person::Viewer, "user", "nobody").await;
    assert_eq!(site.handle(&about_nobody, "ban").await.failure(), missing);
    let about_nothing = site.report(Person::Viewer, "post", "nothing").await;
    assert_eq!(site.handle(&about_nothing, "ban").await.failure(), NO_REPORT);
    assert_eq!(site.count("trip_report WHERE status = 'open'").await, 4);
    site.stop().await;
}

#[tokio::test]
async fn shows_profiles_and_deletes_the_pictures_that_they_replace() {
    let (site, storage) = pictures::start("profile").await;
    let upload = async |person: Person, purpose: &str| {
        let form = pictures::form(pictures::picture("png"), "image/png", purpose);
        let saved = site.upload(person, form).await.data();
        (text(&saved["id"]), text(&saved["url"]))
    };
    let update = async |body: Value| site.send(Person::Editor, Method::PATCH, "/me/profile", &body).await;
    let deleted = async || {
        site.settle().await;
        let mut keys: Vec<_> = storage
            .take()
            .into_iter()
            .filter_map(|request| Some(format!("{}/{}", pictures::PUBLIC_URL, request.strip_prefix("DELETE ")?)))
            .collect();
        keys.sort_unstable();
        keys
    };
    let (avatar, avatar_url) = upload(Person::Editor, "avatar").await;
    let (banner, banner_url) = upload(Person::Editor, "banner").await;
    let saved = update(json!({ "name": " 새 이름 ", "bio": " 소개 ", "avatarUploadId": avatar, "bannerUploadId": banner })).await;
    let settings = json!({ "name": "새 이름", "username": "editor", "image": avatar_url, "bannerUrl": banner_url, "bio": "소개" });
    assert_eq!(saved.data(), settings);
    assert_eq!(site.get(Person::Editor, "/me/profile").await.data(), settings);
    let profile = site.get(Person::Nobody, "/profiles/EDITOR").await.data();
    assert_eq!(
        profile,
        json!({
            "id": Person::Editor.id(), "name": "새 이름", "username": "editor", "image": avatar_url, "bannerUrl": banner_url, "bio": "소개",
            "points": 0, "createdAt": profile["createdAt"], "isBlocked": false,
        })
    );
    assert_eq!(deleted().await, Vec::<String>::new());

    // Pictures that are not mentioned stay, and those of others or for something else are not taken.
    let (foreign, _) = upload(Person::Viewer, "avatar").await;
    for (field, id) in [
        ("avatarUploadId", &foreign),
        ("avatarUploadId", &banner),
        ("bannerUploadId", &avatar),
    ] {
        let mut body = json!({ "name": "다른 이름" });
        body[field] = json!(id);
        let refused = update(body).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "error.uploadNotFound"), "{field}");
    }
    let saved = update(json!({ "name": "이름" })).await.data();
    assert_eq!(
        (&saved["image"], &saved["bannerUrl"], &saved["bio"]),
        (&json!(avatar_url), &json!(banner_url), &Value::Null)
    );
    assert_eq!(site.count("trip_profile WHERE banner_upload_id IS NOT NULL").await, 1);
    assert_eq!(deleted().await, Vec::<String>::new());
    let (next, next_url) = upload(Person::Editor, "avatar").await;
    assert_eq!(
        update(json!({ "name": "이름", "avatarUploadId": next })).await.data()["image"],
        next_url
    );
    assert_eq!(deleted().await, [avatar_url]);
    let removed = update(json!({ "name": "이름", "avatarUploadId": null, "bannerUploadId": null })).await;
    assert_eq!(removed.data()["bannerUrl"], Value::Null);
    let mut both = [next_url, banner_url];
    both.sort_unstable();
    assert_eq!(deleted().await, both);
    assert_eq!(site.count("trip_profile WHERE banner_upload_id IS NOT NULL").await, 0);

    let rename = async |name: &str| site.put(Person::Editor, "/me/username", json!({ "username": name })).await;
    assert_eq!(
        rename("Editor").await.failure(),
        (400, "VALIDATION_ERROR", "error.sameUsernameAsCurrent")
    );
    assert_eq!(rename(" OWNER ").await.failure(), (400, "VALIDATION_ERROR", "error.usernameTaken"));
    assert_eq!(
        rename("a").await.failure(),
        (400, "VALIDATION_ERROR", "validation.usernameTooShort")
    );
    assert_eq!(rename(" New.Name ").await.data()["username"], "new.name");
    let missing = (404, "NOT_FOUND", "error.profileNotFound");
    for below in ["", "/posts", "/trips", "/liked-trips"] {
        assert_eq!(
            site.get(Person::Nobody, &format!("/profiles/editor{below}")).await.failure(),
            missing
        );
        assert_eq!(site.get(Person::Nobody, &format!("/profiles/new.name{below}")).await.status, 200);
    }
    site.stop().await;
}

#[tokio::test]
async fn lists_the_public_trips_of_a_profile() {
    let site = Site::start("profile_trips").await;
    let mut ids = Vec::new();
    for (index, person) in [Person::Editor, Person::Editor, Person::Viewer].into_iter().enumerate() {
        let id = site.create(person).await;
        let settings = json!({ "isPublic": true, "slug": format!("trip-{index}") });
        site.put(person, &format!("/trips/{id}/share"), settings).await.data();
        site.put(Person::Editor, &format!("/trips/{id}/like"), json!({ "liked": true }))
            .await
            .data();
        ids.push(id);
    }
    let private = json!({ "isPublic": false });
    site.put(Person::Editor, &format!("/trips/{}/share", ids[0]), private).await.data();
    let trips = site.get(Person::Nobody, "/profiles/editor/trips?page=3").await.data();
    assert_eq!(
        (&each(&trips["items"], "id"), &trips["page"], &trips["total"]),
        (&json!([ids[1]]), &json!(1), &json!(1))
    );
    let liked = site.get(Person::Nobody, "/profiles/editor/liked-trips").await.data();
    assert_eq!(
        (&each(&liked["items"], "id"), &liked["total"]),
        (&json!([ids[2], ids[1]]), &json!(2))
    );
    let nothing = site.get(Person::Nobody, "/profiles/owner/liked-trips").await.data();
    assert_eq!(
        nothing,
        json!({ "items": [], "page": 1, "pageSize": 20, "total": 0, "pageCount": 1 })
    );
    site.stop().await;
}
