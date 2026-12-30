use axum::http::{Method, header::COOKIE};
use serde_json::{Value, json};
use tokio::join;

use super::{Person, Site, UNKNOWN, each, list, text};
use crate::testing::Actor;

const NOT_FOUND: (u16, &str, &str) = (404, "NOT_FOUND", "error.postNotFound");
const FORBIDDEN: (u16, &str, &str) = (403, "FORBIDDEN", "error.forbidden");

pub fn body(text: &str) -> Value {
    json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": text }] }] })
}

fn new_post(board: &str, title: &str) -> Value {
    json!({ "boardKey": board, "title": title, "body": body(title) })
}

impl Site {
    pub async fn write_post(&self, person: Person, board: &str, title: &str) -> String {
        let created = self.post(person, "/posts", new_post(board, title)).await.data();
        assert_eq!(created["boardKey"], board);
        text(&created["id"])
    }

    pub async fn comment(&self, person: Person, post_id: &str, parent_id: Option<&str>) -> String {
        let comment = json!({ "parentId": parent_id, "body": " 댓글 " });
        let created = self.post(person, &format!("/posts/{post_id}/comments"), comment).await;
        text(&created.data()["id"])
    }

    pub async fn show_post(&self, post_id: &str) -> Value {
        self.get(Person::Nobody, &format!("/posts/{post_id}")).await.data()
    }

    pub async fn comments(&self, person: Person, post_id: &str) -> Value {
        self.get(person, &format!("/posts/{post_id}/comments")).await.data()
    }

    pub async fn points(&self, person: Person) -> i64 {
        let points = sqlx::query_scalar("SELECT CAST(COALESCE(SUM(delta), 0) AS SIGNED) FROM trip_point_ledger WHERE user_id = ?");
        points.bind(person.id()).fetch_one(&self.server.database).await.unwrap()
    }

    async fn accept(&self, person: Person, post_id: &str, comment_id: &str) -> super::Reply {
        let path = format!("/posts/{post_id}/accepted-comment");
        self.put(person, &path, json!({ "commentId": comment_id })).await
    }
}

#[tokio::test]
async fn keeps_posts_with_their_authors() {
    let site = Site::start("posts").await;
    let (private, shared) = (site.create(Person::Viewer).await, site.create(Person::Viewer).await);
    let share = async |is_public: bool| {
        let settings = json!({ "isPublic": is_public, "slug": "shared-trip" });
        site.put(Person::Viewer, &format!("/trips/{shared}/share"), settings).await.data();
    };
    share(true).await;
    let mut new = new_post(" free ", " 첫  글 ");
    new["tripId"] = json!(private);
    assert_eq!(site.post(Person::Editor, "/posts", new.clone()).await.failure(), FORBIDDEN);
    // Whoever manages the hub has no business in the trips of others.
    assert_eq!(site.post(Person::Owner, "/posts", new.clone()).await.failure(), FORBIDDEN);
    new["tripId"] = json!(UNKNOWN);
    assert_eq!(
        site.post(Person::Editor, "/posts", new.clone()).await.failure(),
        (404, "NOT_FOUND", "error.tripNotFound")
    );
    new["tripId"] = json!(shared.to_uppercase());
    let created = site.post(Person::Editor, "/posts", new.clone()).await.data();
    assert_eq!(created["boardKey"], "free");
    let id = text(&created["id"]);
    new["boardKey"] = "nothing".into();
    assert_eq!(
        site.post(Person::Editor, "/posts", new).await.failure(),
        (404, "NOT_FOUND", "error.boardNotFound")
    );

    let post = site.show_post(&id).await;
    assert!(post["createdAt"].is_string() && post["createdAt"] == post["updatedAt"]);
    let mut expected = json!({
        "id": id, "title": "첫  글", "excerpt": "첫 글", "tripId": shared, "viewCount": 0, "likeCount": 0, "commentCount": 0,
        "boardKey": "free", "boardKind": "free", "hasAcceptedComment": false,
        "author": { "id": Person::Editor.id(), "name": "편집자", "username": "editor", "image": null },
        "createdAt": post["createdAt"], "updatedAt": post["updatedAt"], "body": body(" 첫  글 "),
        "board": { "key": "free", "name": "자유게시판", "kind": "free" },
        "trip": { "id": shared, "title": "오사카", "shareSlug": "shared-trip", "isPublic": true },
    });
    assert_eq!(post, expected);
    share(false).await;
    expected["trip"]["isPublic"] = json!(false);
    expected["trip"]["shareSlug"] = Value::Null;
    assert_eq!(site.show_post(&id).await, expected);
    let listed = site.get(Person::Nobody, "/posts?board=free").await.data();
    for field in ["body", "updatedAt", "board", "trip"] {
        expected.as_object_mut().unwrap().remove(field);
    }
    let pagination = json!({ "page": 1, "limit": 20, "total": 1, "totalPages": 1 });
    assert_eq!(listed, json!({ "data": [expected], "pagination": pagination }));

    let path = format!("/posts/{id}");
    let edited = json!({ "title": "고친 글", "body": body("새 본문") });
    for person in [Person::Owner, Person::Stranger] {
        assert_eq!(site.send(person, Method::PATCH, &path, &edited).await.failure(), FORBIDDEN);
    }
    assert_eq!(site.delete(Person::Stranger, &path).await.failure(), FORBIDDEN);
    let place = json!({ "id": id, "boardKey": "free" });
    let capitals = format!("/posts/{}", id.to_uppercase());
    assert_eq!(site.send(Person::Editor, Method::PATCH, &capitals, &edited).await.data(), place);
    let post = site.show_post(&id).await;
    assert_eq!(
        (&post["title"], &post["excerpt"], &post["trip"], &post["body"]),
        (&json!("고친 글"), &json!("새 본문"), &Value::Null, &body("새 본문"))
    );
    assert_ne!(post["updatedAt"], post["createdAt"]);

    // Everybody counts once who opens the post, except its author.
    for person in [Person::Nobody, Person::Viewer, Person::Viewer, Person::Editor, Person::Newcomer] {
        assert_eq!(site.post(person, &format!("{path}/view"), Value::Null).await.data()["id"], id);
    }
    let viewed = site.show_post(&id).await;
    assert_eq!((&viewed["viewCount"], &viewed["updatedAt"]), (&json!(3), &post["updatedAt"]));

    // Administrators may delete what others wrote.
    assert_eq!(site.delete(Person::Owner, &path).await.data(), place);
    for method in [Method::GET, Method::DELETE] {
        assert_eq!(site.send(Person::Editor, method, &path, &Value::Null).await.failure(), NOT_FOUND);
    }
    assert_eq!(site.send(Person::Editor, Method::PATCH, &path, &edited).await.failure(), NOT_FOUND);
    for below in ["view", "comments"] {
        let comment = json!({ "body": "댓글" });
        assert_eq!(
            site.post(Person::Editor, &format!("{path}/{below}"), comment).await.failure(),
            NOT_FOUND
        );
    }
    let liked = json!({ "liked": true });
    assert_eq!(site.put(Person::Editor, &format!("{path}/like"), liked).await.failure(), NOT_FOUND);
    for below in ["like", "comments"] {
        assert_eq!(site.get(Person::Nobody, &format!("{path}/{below}")).await.failure(), NOT_FOUND);
    }
    site.stop().await;
}

#[tokio::test]
async fn rates_only_reviews() {
    let site = Site::start("ratings").await;
    let with_rating = |mut post: Value, rating: Value| {
        post["rating"] = rating;
        post
    };
    for rating in [json!(0), json!(6), json!(4.5), json!("5")] {
        let refused = site
            .post(Person::Editor, "/posts", with_rating(new_post("review", "후기"), rating.clone()))
            .await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "error.invalidInput"), "{rating}");
    }
    for (board, expected) in [("review", json!(4)), ("free", Value::Null)] {
        let new = with_rating(new_post(board, "글"), json!(4));
        let id = text(&site.post(Person::Editor, "/posts", new).await.data()["id"]);
        assert_eq!(site.show_post(&id).await["rating"], expected, "{board}");
        let listed = site.get(Person::Nobody, &format!("/posts?board={board}")).await.data();
        assert_eq!(listed["data"][0]["rating"], expected, "{board}");
        for (sent, stored) in [(json!(2), json!(2)), (Value::Null, Value::Null)] {
            let changed = with_rating(json!({ "title": "글", "body": body("글") }), sent);
            site.send(Person::Editor, Method::PATCH, &format!("/posts/{id}"), &changed)
                .await
                .data();
            let expected = if board == "review" { stored } else { Value::Null };
            assert_eq!(site.show_post(&id).await["rating"], expected, "{board}");
        }
    }
    site.stop().await;
}

#[tokio::test]
async fn only_authors_change_their_comments() {
    let site = Site::start("comment_edit").await;
    let post = site.write_post(Person::Editor, "free", "글").await;
    let comment = site.comment(Person::Viewer, &post, None).await;
    let path = format!("/comments/{comment}");
    let change = async |person: Person, body: Value| site.send(person, Method::PATCH, &path, &json!({ "body": body })).await;
    let shown = async || site.comments(Person::Nobody, &post).await[0].clone();
    // Not even an administrator puts words in the mouth of others.
    for person in [Person::Owner, Person::Editor] {
        assert_eq!(change(person, json!("남의 말")).await.failure(), FORBIDDEN);
    }
    for (body, message) in [
        (json!(" "), "validation.commentRequired"),
        (json!("a".repeat(2001)), "validation.commentTooLong"),
        (Value::Null, "error.invalidInput"),
    ] {
        assert_eq!(change(Person::Viewer, body).await.failure(), (400, "VALIDATION_ERROR", message));
    }
    let place = json!({ "id": comment, "postId": post });
    assert_eq!(change(Person::Viewer, json!(" 댓글 ")).await.data(), place);
    let same = shown().await;
    assert_eq!((&same["body"], same.get("editedAt")), (&json!("댓글"), None), "nothing has changed");
    assert_eq!(change(Person::Viewer, json!(" 고친 댓글 ")).await.data(), place);
    let edited = shown().await;
    assert_eq!((&edited["body"], &edited["createdAt"]), (&json!("고친 댓글"), &same["createdAt"]));
    assert!(edited["editedAt"].is_string());
    assert_eq!(site.show_post(&post).await["commentCount"], 1);

    let missing = (404, "NOT_FOUND", "error.commentNotFound");
    site.delete(Person::Editor, &format!("/posts/{post}")).await.data();
    assert_eq!(change(Person::Viewer, json!("늦음")).await.failure(), missing);
    site.post(Person::Owner, &format!("/admin/posts/{post}/restore"), Value::Null)
        .await
        .data();
    site.delete(Person::Viewer, &path).await.data();
    assert_eq!(change(Person::Viewer, json!("늦음")).await.failure(), missing);
    site.stop().await;
}

#[tokio::test]
async fn finds_posts_by_their_titles_in_pages() {
    let site = Site::start("post_list").await;
    for index in 0..41 {
        site.run(&format!(
            "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, created_at)
             SELECT 'post-{index:02}', id, '{}', 'title {index}', '{{}}', '', '2026-01-01' + INTERVAL {index} MINUTE FROM trip_board WHERE `key` = 'free'",
            Person::Editor.id()
        ))
        .await;
    }
    let find = async |query: &str| {
        let page = site.get(Person::Viewer, &format!("/posts?board=free{query}")).await.data();
        (
            list(&page["data"]).len(),
            page["data"][0]["id"].clone(),
            each(&json!([page["pagination"]]), "page"),
        )
    };
    let all = (20, json!("post-40"), json!([1]));
    assert_eq!(find("").await, all);
    assert_eq!(find("&page=2").await, (20, json!("post-20"), json!([2])));
    assert_eq!(find("&page=9").await, (1, json!("post-00"), json!([3])));
    assert_eq!(find("&page=a").await, all);
    site.run("UPDATE trip_post SET title = '100%_\\\\ off' WHERE id = 'post-07'").await;
    for query in ["100%25", "%25_", "_%5C", "%20100%25_%5C%20OFF%20"] {
        assert_eq!(find(&format!("&q={query}")).await, (1, json!("post-07"), json!([1])), "{query}");
    }
    assert_eq!(find("&q=%25%25").await, (0, Value::Null, json!([1])));
    assert_eq!(find("&q=title%201").await.0, 11);
    // A search that is too long is none.
    assert_eq!(find(&format!("&q={}", "a".repeat(81))).await, all);
    assert_eq!(find(&format!("&q={}", "a".repeat(80))).await.0, 0);
    for query in ["", "?board=nothing", "?board=free&board=free"] {
        let missing = site.get(Person::Viewer, &format!("/posts{query}")).await;
        assert_eq!(missing.failure(), (404, "NOT_FOUND", "error.boardNotFound"), "{query}");
    }

    let boards = site.get(Person::Nobody, "/boards").await.data();
    assert_eq!(each(&boards, "key"), json!(["free", "qna", "review"]));
    assert!(boards[0].get("posts").is_none());
    let boards = site.get(Person::Nobody, "/boards?preview=5").await.data();
    assert_eq!(
        each(&boards[0]["posts"], "id"),
        json!(["post-40", "post-39", "post-38", "post-37", "post-36"])
    );
    assert_eq!(boards[1]["posts"], json!([]));
    let board = site.get(Person::Nobody, "/boards/qna").await.data();
    let created_at = &board["createdAt"];
    assert_eq!(
        board,
        json!({
            "id": "927f0e2b-cc33-4e77-b5c2-a2e5b1420e0f", "key": "qna", "name": "질문게시판", "kind": "qna",
            "description": "여행 준비 중 궁금한 점을 물어보세요.", "sortOrder": 1, "createdAt": created_at,
        })
    );
    assert_eq!(site.get(Person::Nobody, "/boards/nothing").await.status, 404);
    site.stop().await;
}

#[tokio::test]
async fn gives_points_for_answers_and_takes_them_back() {
    let site = Site::start("points").await;
    let free = site.write_post(Person::Editor, "free", "글").await;
    site.comment(Person::Viewer, &free, None).await;
    let question = site.write_post(Person::Editor, "qna", "질문").await;
    let own = site.comment(Person::Editor, &question, None).await;
    assert_eq!((site.points(Person::Viewer).await, site.points(Person::Editor).await), (0, 0));
    let first = site.comment(Person::Viewer, &question, None).await;
    let second = site.comment(Person::Viewer, &question, None).await;
    assert_eq!(site.points(Person::Viewer).await, 2, "only the first answer counts");
    let reply = site.comment(Person::Stranger, &question, Some(&first)).await;
    assert_eq!(site.points(Person::Stranger).await, 0, "a reply is no answer");
    let other = site.comment(Person::Stranger, &question, None).await;
    assert_eq!(site.points(Person::Stranger).await, 2);
    assert_eq!(site.show_post(&question).await["commentCount"], 5);

    let below = json!({ "parentId": reply, "body": "답글의 답글" });
    let refused = site.post(Person::Editor, &format!("/posts/{question}/comments"), below).await;
    let no_parent = (404, "NOT_FOUND", "error.parentCommentNotFound");
    assert_eq!(refused.failure(), no_parent);
    let elsewhere = json!({ "parentId": first, "body": "다른 글의 답글" });
    let refused = site.post(Person::Editor, &format!("/posts/{free}/comments"), elsewhere).await;
    assert_eq!(refused.failure(), no_parent);

    // Only whoever asked accepts an answer, and only one that somebody else gave.
    let on_free = text(&site.comments(Person::Nobody, &free).await[0]["id"]);
    for (person, post, comment) in [
        (Person::Viewer, &question, &first),
        (Person::Owner, &question, &first),
        (Person::Editor, &question, &own),
        (Person::Editor, &question, &reply),
        (Person::Editor, &free, &on_free),
    ] {
        assert_eq!(site.accept(person, post, comment).await.failure(), FORBIDDEN);
    }
    let no_comment = (404, "NOT_FOUND", "error.commentNotFound");
    for (post, comment) in [(&question, UNKNOWN), (&free, first.as_str())] {
        assert_eq!(site.accept(Person::Editor, post, comment).await.failure(), no_comment);
    }

    assert_eq!(site.accept(Person::Editor, &question, &first).await.data(), json!({ "id": first }));
    assert_eq!(site.accept(Person::Editor, &question, &first).await.failure(), FORBIDDEN);
    assert_eq!(site.points(Person::Viewer).await, 12);
    assert_eq!(site.show_post(&question).await["hasAcceptedComment"], true);
    site.accept(Person::Editor, &question, &other).await.data();
    assert_eq!((site.points(Person::Viewer).await, site.points(Person::Stranger).await), (2, 12));
    site.accept(Person::Editor, &question, &first).await.data();
    assert_eq!((site.points(Person::Viewer).await, site.points(Person::Stranger).await), (12, 2));
    let comments = site.comments(Person::Nobody, &question).await;
    let accepted: Vec<_> = list(&comments)
        .into_iter()
        .filter(|comment| comment["isAccepted"] == true)
        .collect();
    assert_eq!((accepted.len(), &accepted[0]["id"]), (1, &json!(first)));

    // Deleting the answer takes its points along, but not those for having answered.
    let path = format!("/comments/{first}");
    assert_eq!(site.delete(Person::Editor, &path).await.failure(), FORBIDDEN);
    assert_eq!(
        site.delete(Person::Viewer, &path).await.data(),
        json!({ "id": first, "postId": question })
    );
    assert_eq!(site.delete(Person::Viewer, &path).await.failure(), no_comment);
    assert_eq!(site.points(Person::Viewer).await, 2);
    let post = site.show_post(&question).await;
    assert_eq!((&post["hasAcceptedComment"], &post["commentCount"]), (&json!(false), &json!(4)));
    let shown = site.comments(Person::Nobody, &question).await;
    let deleted = list(&shown).into_iter().find(|comment| comment["id"] == first).unwrap();
    assert_eq!(
        (&deleted["body"], &deleted["isDeleted"], &deleted["isAccepted"]),
        (&Value::Null, &json!(true), &json!(false))
    );
    assert_eq!(site.accept(Person::Editor, &question, &first).await.failure(), no_comment);
    // An administrator may delete what others wrote.
    site.delete(Person::Owner, &format!("/comments/{second}")).await.data();
    assert_eq!(site.points(Person::Viewer).await, 2);
    let profile = site.get(Person::Nobody, "/profiles/viewer").await.data();
    assert_eq!(profile["points"], 2);
    site.stop().await;
}

#[tokio::test]
async fn hides_people_from_whoever_blocked_them() {
    let site = Site::start("blocks").await;
    let theirs = site.write_post(Person::Editor, "review", "차단할 글").await;
    let own = site.write_post(Person::Viewer, "review", "내 글").await;
    site.comment(Person::Editor, &own, None).await;
    let path = format!("/me/blocks/{}", Person::Editor.id());
    let pair = json!({ "blockerId": Person::Viewer.id(), "blockedId": Person::Editor.id() });
    for _ in 0..2 {
        assert_eq!(site.put(Person::Viewer, &path, Value::Null).await.data(), pair);
    }
    for (id, expected) in [
        (Person::Viewer.id(), (400, "VALIDATION_ERROR", "error.cannotBlockSelf")),
        ("nobody", (404, "NOT_FOUND", "error.profileNotFound")),
        (Person::Newcomer.id(), (404, "NOT_FOUND", "error.profileNotFound")),
        (&"a".repeat(37), (400, "VALIDATION_ERROR", "error.invalidInput")),
    ] {
        let refused = site.put(Person::Viewer, &format!("/me/blocks/{id}"), Value::Null).await;
        assert_eq!(refused.failure(), expected, "{id}");
    }
    let blocked = site.get(Person::Viewer, "/me/blocks").await.data();
    assert_eq!(
        blocked,
        json!([{ "id": Person::Editor.id(), "name": "편집자", "username": "editor", "image": null }])
    );
    assert_eq!(site.get(Person::Newcomer, "/me/blocks").await.data(), json!([]));

    let titles = async |person: Person, path: &str| {
        let posts = site.get(person, path).await.data();
        let posts = posts.get("data").or_else(|| posts.get("posts")).unwrap();
        each(posts, "title")
    };
    for path in ["/posts?board=review", "/home"] {
        assert_eq!(titles(Person::Viewer, path).await, json!(["내 글"]), "{path}");
        assert_eq!(titles(Person::Nobody, path).await, json!(["내 글", "차단할 글"]), "{path}");
        assert_eq!(titles(Person::Editor, path).await, json!(["내 글", "차단할 글"]), "{path}");
    }
    assert_eq!(titles(Person::Viewer, "/profiles/editor/posts").await, json!([]));
    let boards = site.get(Person::Viewer, "/boards?preview=5").await.data();
    assert_eq!(each(&boards[2]["posts"], "title"), json!(["내 글"]));
    for below in ["", "/comments", "/like"] {
        let path = format!("/posts/{theirs}{below}");
        assert_eq!(site.get(Person::Viewer, &path).await.failure(), NOT_FOUND, "{path}");
        assert_eq!(site.get(Person::Nobody, &path).await.status, 200, "{path}");
    }
    let liked = json!({ "liked": true });
    let refused = site.put(Person::Viewer, &format!("/posts/{theirs}/like"), liked).await;
    assert_eq!(refused.failure(), NOT_FOUND);
    assert_eq!(site.comments(Person::Viewer, &own).await, json!([]));
    assert_eq!(list(&site.comments(Person::Nobody, &own).await).len(), 1);
    let is_blocked = async |person: Person| site.get(person, "/profiles/editor").await.data()["isBlocked"].clone();
    assert_eq!(
        (is_blocked(Person::Viewer).await, is_blocked(Person::Nobody).await),
        (json!(true), json!(false))
    );

    assert_eq!(site.delete(Person::Viewer, &path).await.data(), pair);
    assert_eq!(site.delete(Person::Viewer, &path).await.data(), pair);
    assert_eq!(list(&site.comments(Person::Viewer, &own).await).len(), 1);
    site.stop().await;
}

#[tokio::test]
async fn counts_likes_and_comments_that_arrive_at_the_same_time() {
    let site = Site::start("community_race").await;
    let id = site.write_post(Person::Owner, "qna", "질문").await;
    let path = format!("/posts/{id}/like");
    let like = |person, liked: bool| site.put(person, &path, json!({ "liked": liked }));
    for _ in 0..4 {
        let (a, b, c, d) = join!(
            like(Person::Editor, true),
            like(Person::Editor, true),
            like(Person::Viewer, true),
            like(Person::Stranger, true)
        );
        assert!([a, b, c, d].iter().all(|reply| reply.status == 200));
        let likes = site.get(Person::Editor, &path).await.data();
        assert_eq!(likes, json!({ "count": 3, "liked": true }));
        assert_eq!(site.get(Person::Nobody, &path).await.data(), json!({ "count": 3, "liked": false }));
        let (a, b, c) = join!(
            like(Person::Editor, false),
            like(Person::Viewer, false),
            like(Person::Stranger, false)
        );
        assert!([a, b, c].iter().all(|reply| reply.status == 200));
        assert_eq!(site.get(Person::Editor, &path).await.data(), json!({ "count": 0, "liked": false }));
    }
    let write = |person| site.comment(person, &id, None);
    let (first, second, ..) = join!(
        write(Person::Editor),
        write(Person::Viewer),
        write(Person::Editor),
        write(Person::Viewer)
    );
    assert_eq!(site.show_post(&id).await["commentCount"], 4);
    assert_eq!((site.points(Person::Editor).await, site.points(Person::Viewer).await), (2, 2));

    for _ in 0..4 {
        join!(site.accept(Person::Owner, &id, &first), site.accept(Person::Owner, &id, &second));
        assert_eq!(site.count("trip_comment WHERE is_accepted").await, 1);
        let points = [site.points(Person::Editor).await, site.points(Person::Viewer).await];
        assert!(points == [12, 2] || points == [2, 12], "{points:?}");
    }
    site.stop().await;
}

#[tokio::test]
async fn shows_the_first_page_and_the_map_of_the_site() {
    let site = Site::start("home").await;
    let trip = site.create(Person::Viewer).await;
    let settings = json!({ "isPublic": true, "slug": "shared-trip" });
    site.put(Person::Viewer, &format!("/trips/{trip}/share"), settings).await.data();
    for index in 0..9 {
        site.write_post(Person::Editor, if index < 5 { "review" } else { "free" }, &format!("글 {index}"))
            .await;
    }
    let keys = |page: &Value| page.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let home = site.get(Person::Nobody, "/home").await.data();
    assert_eq!(keys(&home), ["recent", "posts"]);
    assert_eq!((list(&home["posts"]).len(), &home["recent"][0]["id"]), (6, &json!(trip)));
    for person in [Person::Stranger, Person::Newcomer] {
        let home = site.get(person, "/home").await.data();
        assert_eq!(keys(&home), ["recent", "posts", "thisWeek", "thisMonth", "popular", "reviews"]);
        assert_eq!((list(&home["posts"]).len(), list(&home["reviews"]).len()), (8, 4));
        assert!(list(&home["reviews"]).iter().all(|post| post["boardKind"] == "review"));
    }

    site.run("UPDATE trip_profile SET updated_at = '2036-01-01' WHERE username = 'viewer'")
        .await;
    let map = site.get(Person::Nobody, "/sitemap").await.data();
    assert_eq!(keys(&map), ["boards", "trips", "posts", "profiles"]);
    assert_eq!(each(&map["boards"], "key"), json!(["free", "qna", "review"]));
    assert_eq!(each(&map["trips"], "shareSlug"), json!(["shared-trip"]));
    assert_eq!((list(&map["posts"]).len(), &map["posts"][0]["boardKey"]), (9, &json!("free")));
    // Somebody without a username has no address.
    assert_eq!(
        (list(&map["profiles"]).len(), &map["profiles"][0]["username"]),
        (3, &json!("viewer"))
    );
    site.run("UPDATE trip_profile SET banned = TRUE WHERE username = 'editor'").await;
    let map = site.get(Person::Nobody, "/sitemap").await.data();
    assert_eq!((&map["posts"], list(&map["profiles"]).len()), (&json!([]), 2));
    // On the pages themselves, what they wrote stays.
    assert_eq!(list(&site.get(Person::Nobody, "/home").await.data()["posts"]).len(), 6);
    site.stop().await;
}

/// Every address with which somebody changes something here, and whether it is only for administrators.
const WRITES: [(Method, &str, bool); 21] = [
    (Method::POST, "/posts", false),
    (Method::PATCH, "/posts/{post}", false),
    (Method::DELETE, "/posts/{post}", false),
    (Method::PUT, "/posts/{post}/like", false),
    (Method::POST, "/posts/{post}/comments", false),
    (Method::PUT, "/posts/{post}/accepted-comment", false),
    (Method::PATCH, "/comments/{comment}", false),
    (Method::DELETE, "/comments/{comment}", false),
    (Method::PATCH, "/me/profile", false),
    (Method::PUT, "/me/username", false),
    (Method::PUT, "/me/blocks/{user}", false),
    (Method::DELETE, "/me/blocks/{user}", false),
    (Method::POST, "/reports", false),
    (Method::POST, "/admin/reports/{report}/hide", true),
    (Method::POST, "/admin/reports/{report}/dismiss", true),
    (Method::POST, "/admin/reports/{report}/ban", true),
    (Method::POST, "/admin/reports/{report}/reopen", true),
    (Method::POST, "/admin/posts/{post}/restore", true),
    (Method::PUT, "/admin/users/{user}/ban", true),
    (Method::DELETE, "/admin/users/{user}/ban", true),
    // Looking at a post is the only thing that nobody has to sign in for.
    (Method::POST, "/posts/{post}/view", false),
];

#[tokio::test]
async fn checks_who_may_change_something_in_the_community() {
    let site = Site::start("community_permissions").await;
    let post = site.write_post(Person::Editor, "qna", "질문").await;
    let comment = site.comment(Person::Viewer, &post, None).await;
    let report = json!({ "kind": "post", "targetId": post, "reason": "spam" });
    let report = text(&site.post(Person::Viewer, "/reports", report).await.data()["id"]);
    let stored = async || {
        let tables = [
            "trip_post",
            "trip_comment",
            "trip_report",
            "trip_user_block",
            "trip_profile",
            "trip_point_ledger",
        ];
        let mut checksums = Vec::new();
        for table in tables {
            let sql = sqlx::AssertSqlSafe(format!("CHECKSUM TABLE {table}"));
            let (_, checksum): (String, i64) = sqlx::query_as(sql).fetch_one(&site.server.database).await.unwrap();
            checksums.push(checksum);
        }
        checksums
    };
    let before = stored().await;
    let borrowed = site.borrow(Person::Viewer).await;
    let foreign = "__Host-iidx.session=compare-session-token-admin-0001; __Secure-trip.session_token=compare-session-token-admin-0001";
    for (method, path, is_for_admins) in WRITES {
        let name = format!("{method} {path}");
        let path = path
            .replace("{post}", &post)
            .replace("{comment}", &comment)
            .replace("{report}", &report)
            .replace("{user}", Person::Editor.id());
        let from_elsewhere = site
            .client
            .request(method.clone(), format!("http://{}/api/trip{path}", site.server.address));
        let from_elsewhere = from_elsewhere.header("origin", "https://evil.gumyo.net");
        let cookie = site.cookie(Person::Owner).unwrap();
        let refused = Site::reply(from_elsewhere.header(COOKIE, cookie)).await;
        assert_eq!(refused.failure(), (403, "ORIGIN_NOT_ALLOWED", "ORIGIN_NOT_ALLOWED"), "{name}");
        let refused = Site::reply(site.request(Person::Nobody, method.clone(), &path).header(COOKIE, &borrowed)).await;
        assert_eq!(refused.failure(), FORBIDDEN, "{name}");
        if path.ends_with("/view") {
            continue;
        }
        let unauthorized = (401, "UNAUTHORIZED", "error.unauthorized");
        let nobody = site.reply_to_nonsense(Person::Nobody, method.clone(), &path).await;
        assert_eq!(nobody.failure(), unauthorized, "{name}");
        let foreign = site.request(Person::Nobody, method.clone(), &path).header(COOKIE, foreign);
        assert_eq!(Site::reply(foreign).await.failure(), unauthorized, "{name}");
        let newcomer = site.reply_to_nonsense(Person::Newcomer, method.clone(), &path).await;
        let code = if is_for_admins { "FORBIDDEN" } else { "PROFILE_REQUIRED" };
        assert_eq!(newcomer.failure(), (403, code, "error.forbidden"), "{name}");
        if is_for_admins {
            let user = site.reply_to_nonsense(Person::Editor, method, &path).await;
            assert_eq!(user.failure(), FORBIDDEN, "{name}");
        } else if !matches!(method, Method::DELETE) && !path.contains("/blocks/") {
            let malformed = site.reply_to_nonsense(Person::Editor, method, &path).await;
            assert_eq!(malformed.failure(), (400, "MALFORMED_JSON", "error.invalidJson"), "{name}");
        }
    }
    assert_eq!(stored().await, before);

    let invalid = (400, "VALIDATION_ERROR", "error.invalidInput");
    for (method, path) in [
        (Method::PATCH, "/posts/1"),
        (Method::DELETE, "/posts/1"),
        (Method::PUT, "/posts/1/like"),
        (Method::POST, "/posts/1/comments"),
        (Method::PATCH, "/comments/1"),
        (Method::DELETE, "/comments/1"),
        (Method::POST, "/admin/reports/1/hide"),
        (Method::POST, "/admin/reports/1/dismiss"),
        (Method::POST, "/admin/reports/1/ban"),
        (Method::POST, "/admin/reports/1/reopen"),
        (Method::POST, "/admin/posts/1/restore"),
    ] {
        assert_eq!(
            site.send(Person::Owner, method, path, &Value::Null).await.failure(),
            invalid,
            "{path}"
        );
    }
    for path in ["/me/profile", "/me/blocks", "/admin/reports", "/admin/posts/removed"] {
        assert_eq!(site.get(Person::Nobody, path).await.status, 401, "{path}");
    }
    for path in ["/admin/reports", "/admin/posts/removed"] {
        assert_eq!(site.get(Person::Editor, path).await.failure(), FORBIDDEN, "{path}");
    }
    assert_eq!(site.get(Person::Newcomer, "/me/profile").await.failure().1, "PROFILE_REQUIRED");
    // An administrator without a profile has nothing under which their decisions could be recorded.
    site.run("DELETE FROM trip_profile WHERE username = 'owner'").await;
    assert_eq!(site.get(Person::Owner, "/admin/reports").await.failure().1, "PROFILE_REQUIRED");
    let elsewhere = site.server.get(Actor::Admin, "/api/auth/get-session").await;
    assert_eq!(elsewhere.body["user"]["role"], "admin");
    site.stop().await;
}
