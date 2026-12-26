use axum::extract::{RawQuery, State};
use serde::Serialize;

use super::segment::Segment;
use crate::{
    iidx::{
        Activity, Comment, CommentList, Edit, Iidx, IidxError, NewComment, NewPost, Post, PostList, Result, check_id,
        extract::{IidxJson, IidxViewer, IidxWriter, LargeIidxJson},
        read_page,
    },
    response::Success,
};

#[derive(Serialize)]
pub struct Deleted {
    id: String,
}

fn page(query: Option<&str>) -> Result<u64> {
    read_page(query).ok_or(IidxError::InvalidPost)
}

pub async fn list(State(iidx): State<Iidx>, viewer: Option<IidxViewer>, RawQuery(query): RawQuery) -> Result<Success<PostList>> {
    let page = page(query.as_deref())?;
    iidx.posts(viewer.as_ref(), page).await.map(Success)
}

pub async fn publish(
    State(iidx): State<Iidx>,
    IidxWriter(author): IidxWriter,
    new: Result<LargeIidxJson<NewPost>>,
) -> Result<Success<Post>> {
    let LargeIidxJson(new) = new.map_err(IidxError::for_board)?;
    iidx.publish(&author, new).await.map(Success)
}

pub async fn show(State(iidx): State<Iidx>, viewer: Option<IidxViewer>, Segment(id): Segment) -> Result<Success<Post>> {
    iidx.post(viewer.as_ref(), check_id(&id)?).await.map(Success)
}

pub async fn edit(
    State(iidx): State<Iidx>,
    IidxWriter(editor): IidxWriter,
    Segment(id): Segment,
    edit: Result<LargeIidxJson<Edit>>,
) -> Result<Success<Post>> {
    let id = check_id(&id)?;
    let LargeIidxJson(edit) = edit.map_err(IidxError::for_board)?;
    iidx.edit_post(&editor, id, edit).await.map(Success)
}

pub async fn delete(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(id): Segment) -> Result<Success<Deleted>> {
    iidx.delete_post(&viewer, check_id(&id)?).await?;
    Ok(Success(Deleted { id }))
}

pub async fn list_comments(
    State(iidx): State<Iidx>,
    viewer: Option<IidxViewer>,
    Segment(post_id): Segment,
    RawQuery(query): RawQuery,
) -> Result<Success<CommentList>> {
    let (post_id, page) = (check_id(&post_id)?, page(query.as_deref())?);
    iidx.comments(viewer.as_ref(), post_id, page).await.map(Success)
}

pub async fn add_comment(
    State(iidx): State<Iidx>,
    IidxWriter(author): IidxWriter,
    Segment(post_id): Segment,
    new: Result<IidxJson<NewComment>>,
) -> Result<Success<Comment>> {
    let post_id = check_id(&post_id)?;
    let IidxJson(new) = new.map_err(IidxError::for_board)?;
    iidx.add_comment(&author, post_id, &new).await.map(Success)
}

pub async fn delete_comment(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(id): Segment) -> Result<Success<Deleted>> {
    iidx.delete_comment(&viewer, check_id(&id)?).await?;
    Ok(Success(Deleted { id }))
}

/// What happened to the posts of whoever is signed in.
pub async fn mine(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<Activity>> {
    iidx.activity(&viewer.account.id).await.map(Success)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::iidx::testing::{Answer, FREE, IidxServer, OWNER, Request, SOCIAL};

    const MISSING: &str = "00000000-0000-4000-8000-000000000000";

    fn content(text: &str) -> Value {
        json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": text }] }] })
    }

    async fn write(server: &IidxServer, session: &str, request: Request) -> Answer {
        server.send(&request.on_page().session(session)).await
    }

    async fn publish(server: &IidxServer, session: &str, kind: &str, title: &str) -> Answer {
        let body = json!({ "kind": kind, "title": title, "content": content("본문") });
        write(server, session, Request::post("/board/posts").json(body)).await
    }

    fn id(answer: &Answer) -> String {
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.body["data"]["id"].as_str().unwrap().to_owned()
    }

    async fn comment(server: &IidxServer, session: &str, post: &str, content: &str) -> Answer {
        let request = Request::post(&format!("/board/posts/{post}/comments"));
        write(server, session, request.json(json!({ "content": content }))).await
    }

    async fn edit(server: &IidxServer, session: &str, post: &str) -> Answer {
        let body = json!({ "title": " 고친 제목 ", "content": content("고친 본문") });
        write(server, session, Request::patch(&format!("/board/posts/{post}")).json(body)).await
    }

    async fn delete(server: &IidxServer, session: &str, path: &str) -> Answer {
        write(server, session, Request::delete(&format!("/board/{path}"))).await
    }

    async fn read(server: &IidxServer, session: &str, path: &str) -> Value {
        let answer = server.send(&Request::get(&format!("/board/{path}")).session(session)).await;
        assert_eq!(answer.status, 200, "{path} {}", answer.body);
        answer.body["data"].clone()
    }

    /// Lets everybody write as if they had not written anything for a while.
    async fn wait(server: &IidxServer) {
        server
            .run(
                "UPDATE iidx_post SET created_at = created_at - INTERVAL 10 MINUTE;
                 UPDATE iidx_comment SET created_at = created_at - INTERVAL 10 MINUTE",
            )
            .await;
    }

    fn strings<'a>(list: &'a Value, name: &str) -> Vec<&'a str> {
        let items = list.as_array().unwrap().iter();
        items.map(|item| item[name].as_str().unwrap()).collect()
    }

    #[tokio::test]
    async fn shows_a_post_as_it_was_written() {
        let server = IidxServer::start("iidx_board").await;
        let answer = publish(&server, "hub-owner", "general", " 제목 ").await;
        let id = id(&answer);
        let written = answer.body["data"]["createdAt"].clone();
        let expected = json!({
            "id": id, "kind": "general", "title": "제목",
            "author": { "handle": "owner", "name": "주인", "avatarUrl": null, "isPublic": false },
            "commentCount": 0, "createdAt": written, "updatedAt": written, "content": content("본문"), "canEdit": true, "canDelete": true
        });
        assert_eq!(answer.body["data"].to_string(), expected.to_string());
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert_eq!(read(&server, "hub-owner", &format!("posts/{id}")).await, expected);

        let list = read(&server, "unknown", "posts").await;
        let mut summary = expected.clone();
        for name in ["content", "canEdit", "canDelete"] {
            summary.as_object_mut().unwrap().remove(name);
        }
        let expected = json!({ "notices": [], "posts": [summary], "pagination": { "page": 1, "limit": 20, "total": 1, "totalPages": 1 } });
        assert_eq!(list, expected);
        assert!(!list.to_string().contains(OWNER));

        // What is stored has the names in the order of the original, which the pages compare as a text.
        let stored = sqlx::query_scalar!("SELECT content FROM iidx_post")
            .fetch_one(server.database())
            .await;
        assert_eq!(stored.unwrap(), content("본문").to_string());
        server.stop().await;
    }

    #[tokio::test]
    async fn only_some_people_change_a_post() {
        let server = IidxServer::start("iidx_board_owner").await;
        let password = server.sign_in(crate::iidx::testing::ADMIN).await;
        for session in ["hub-owner", &password] {
            let answer = publish(&server, session, "notice", "공지").await;
            assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"));
        }
        let free = server.sign_in(FREE).await;
        let general = format!("posts/{}", id(&publish(&server, "hub-owner", "general", "글").await));
        let notice = format!("posts/{}", id(&publish(&server, "hub-admin", "notice", "공지").await));
        for (path, session, rights) in [
            (&general, "unknown", (false, false)),
            (&general, &*free, (false, false)),
            (&general, "hub-owner", (true, true)),
            (&general, "hub-admin", (false, true)),
            (&general, &password, (false, false)),
            (&notice, "hub-owner", (false, false)),
            (&notice, "hub-admin", (true, true)),
            // The author of a notice is no administrator with the password alone.
            (&notice, &password, (false, false)),
        ] {
            let post = read(&server, session, path).await;
            assert_eq!(
                (&post["canEdit"], &post["canDelete"]),
                (&json!(rights.0), &json!(rights.1)),
                "{path} {session}"
            );
            if session == "unknown" {
                continue;
            }
            let answer = edit(&server, session, path.strip_prefix("posts/").unwrap()).await;
            assert_eq!(answer.status, if rights.0 { 200 } else { 403 });
            if !rights.1 {
                assert_eq!(delete(&server, session, path).await.code(), "FORBIDDEN");
            }
        }
        let edited = read(&server, "unknown", &general).await;
        assert_eq!((&edited["title"], &edited["content"]), (&json!("고친 제목"), &content("고친 본문")));
        assert_ne!(edited["createdAt"], edited["updatedAt"]);

        assert_eq!(
            id(&delete(&server, "hub-admin", &general).await),
            general.strip_prefix("posts/").unwrap()
        );
        for answer in [
            delete(&server, "hub-admin", &general).await,
            edit(&server, "hub-owner", general.strip_prefix("posts/").unwrap()).await,
            comment(&server, "hub-owner", general.strip_prefix("posts/").unwrap(), "댓글").await,
            server.send(&Request::get(&format!("/board/{general}"))).await,
            server.send(&Request::get(&format!("/board/{general}/comments"))).await,
        ] {
            assert_eq!((answer.status, answer.code()), (404, "POST_NOT_FOUND"));
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn counts_the_comments_of_a_post() {
        let server = IidxServer::start("iidx_comments").await;
        let post = id(&publish(&server, "hub-admin", "general", "글").await);
        let (path, free) = (format!("posts/{post}"), server.sign_in(FREE).await);
        let answer = comment(&server, "hub-owner", &post, "  댓글\n둘째 줄 ").await;
        let first = id(&answer);
        let expected = json!({
            "id": first, "author": { "handle": "owner", "name": "주인", "avatarUrl": null, "isPublic": false }, "content": "댓글\n둘째 줄",
            "createdAt": answer.body["data"]["createdAt"], "canDelete": true
        });
        assert_eq!(answer.body["data"].to_string(), expected.to_string());
        let second = id(&comment(&server, &free, &post, "다른 댓글").await);
        // Two people who write at once are both counted.
        let (third, fourth) = tokio::join!(comment(&server, "hub-owner", &post, "셋째"), comment(&server, &free, &post, "넷째"));
        assert_eq!((third.status, fourth.status), (200, 200));
        let list = read(&server, "hub-owner", &format!("{path}/comments")).await;
        assert_eq!(list["pagination"], json!({ "page": 1, "limit": 30, "total": 4, "totalPages": 1 }));
        assert_eq!(list["comments"][3], expected);
        assert_eq!(list["comments"][2]["canDelete"], false);
        assert_eq!(read(&server, "unknown", &path).await["commentCount"], 4);

        let activity = read(&server, "hub-admin", "mine").await;
        assert_eq!(strings(&activity["posts"], "id"), [&post]);
        let seen = &activity["comments"][3];
        let expected = json!({
            "id": first, "postId": post, "postTitle": "글", "author": expected["author"], "excerpt": "댓글 둘째 줄", "createdAt": expected["createdAt"]
        });
        assert_eq!(seen.to_string(), expected.to_string());
        assert_eq!(read(&server, &free, "mine").await, json!({ "posts": [], "comments": [] }));

        assert_eq!(delete(&server, &free, &format!("comments/{first}")).await.code(), "FORBIDDEN");
        assert_eq!(id(&delete(&server, "hub-owner", &format!("comments/{first}")).await), first);
        // Only one of two requests deletes a comment, and it is not counted twice.
        let path_of_second = format!("comments/{second}");
        let (one, other) = tokio::join!(
            delete(&server, "hub-admin", &path_of_second),
            delete(&server, &free, &path_of_second)
        );
        let mut statuses = [one.status, other.status];
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 404]);
        assert_eq!(delete(&server, &free, &path_of_second).await.code(), "COMMENT_NOT_FOUND");
        assert_eq!(read(&server, "unknown", &path).await["commentCount"], 2);
        server.run("UPDATE iidx_post SET comment_count = 0").await;
        assert_eq!(delete(&server, "hub-admin", &format!("comments/{}", id(&third))).await.status, 200);
        assert_eq!(read(&server, "unknown", &path).await["commentCount"], 0);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_post_can_go_while_others_write_about_it() {
        let server = IidxServer::start("iidx_board_race").await;
        let free = server.sign_in(FREE).await;
        for _ in 0..4 {
            let post = id(&publish(&server, "hub-owner", "general", "글").await);
            let first = id(&comment(&server, &free, &post, "댓글").await);
            let (path, first) = (format!("posts/{post}"), format!("comments/{first}"));
            let (deleted, added, removed) = tokio::join!(
                delete(&server, "hub-owner", &path),
                comment(&server, "hub-admin", &post, "댓글"),
                delete(&server, &free, &first)
            );
            assert_eq!(deleted.status, 200);
            assert!(matches!(added.status, 200 | 404), "{}", added.body);
            assert!(matches!(removed.status, 200 | 404), "{}", removed.body);
        }
        let left = sqlx::query_scalar!("SELECT (SELECT COUNT(*) FROM iidx_post) + (SELECT COUNT(*) FROM iidx_comment)");
        assert_eq!(left.fetch_one(server.database()).await.unwrap(), Some(0));
        server.stop().await;
    }

    #[tokio::test]
    async fn leaves_out_people_who_are_blocked() {
        let server = IidxServer::start("iidx_board_blocks").await;
        let free = server.sign_in(FREE).await;
        let own = id(&publish(&server, "hub-owner", "general", "내 글").await);
        let theirs = id(&publish(&server, "hub-admin", "general", "남의 글").await);
        publish(&server, "hub-admin", "notice", "공지").await;
        for session in ["hub-admin", &free, "hub-owner"] {
            comment(&server, session, &own, session).await;
        }
        for (blocked, posts, comments) in [
            (false, vec!["남의 글", "내 글"], vec!["hub-owner", &free, "hub-admin"]),
            (true, vec!["내 글"], vec!["hub-owner", &free]),
        ] {
            if blocked {
                assert_eq!(write(&server, "hub-owner", Request::put("/blocks/admin")).await.status, 200);
            }
            let list = read(&server, "hub-owner", "posts").await;
            assert_eq!(strings(&list["posts"], "title"), posts);
            assert_eq!(list["pagination"]["total"], posts.len());
            assert_eq!(strings(&list["notices"], "title"), ["공지"]);
            let list = read(&server, "hub-owner", &format!("posts/{own}/comments")).await;
            assert_eq!(strings(&list["comments"], "content"), comments);
            assert_eq!(list["pagination"]["total"], comments.len());
            let activity = read(&server, "hub-owner", "mine").await;
            assert_eq!(strings(&activity["comments"], "excerpt"), comments[1..]);
        }
        // The post is still there for those who have its address, and for everybody else.
        assert_eq!(read(&server, "hub-owner", &format!("posts/{theirs}")).await["title"], "남의 글");
        assert_eq!(read(&server, "hub-admin", "posts").await["pagination"]["total"], 2);
        server.stop().await;
    }

    #[tokio::test]
    async fn limits_how_much_somebody_writes() {
        let server = IidxServer::start("iidx_board_limits").await;
        let requests = (0..8).map(|_| publish(&server, "hub-owner", "general", "글"));
        let answers = futures_util::future::join_all(requests).await;
        let refused: Vec<_> = answers.iter().filter(|answer| answer.status != 200).collect();
        assert_eq!(refused.len(), 3);
        for answer in refused {
            assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
            assert_eq!(answer.body["error"]["message"], "작성이 너무 잦습니다. 잠시 후 다시 시도해 주세요.");
        }
        // The text counts first, and nobody else has to wait.
        let empty = json!({ "kind": "general", "title": "글", "content": { "type": "doc" } });
        let answer = write(&server, "hub-owner", Request::post("/board/posts").json(empty)).await;
        assert_eq!((answer.status, answer.code()), (400, "INVALID_CONTENT"));
        let post = id(&publish(&server, "hub-admin", "general", "글").await);
        let requests = (0..25).map(|_| comment(&server, "hub-owner", &post, "댓글"));
        let answers = futures_util::future::join_all(requests).await;
        assert_eq!(answers.iter().filter(|answer| answer.status == 200).count(), 20);
        assert_eq!(comment(&server, "hub-owner", MISSING, "댓글").await.code(), "RATE_LIMITED");
        assert_eq!(read(&server, "unknown", &format!("posts/{post}")).await["commentCount"], 20);
        wait(&server).await;
        assert_eq!(publish(&server, "hub-owner", "general", "글").await.status, 200);
        assert_eq!(comment(&server, "hub-owner", &post, "댓글").await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_what_nobody_can_mean() {
        let server = IidxServer::start("iidx_board_invalid").await;
        let post = id(&publish(&server, "hub-owner", "general", "글").await);
        for path in [
            "posts?page=0".to_owned(),
            "posts?page=a".to_owned(),
            "posts/not-a-uuid".to_owned(),
            "posts/%ff".to_owned(),
            "posts/not-a-uuid/comments".to_owned(),
            format!("posts/{post}/comments?page=-1"),
        ] {
            let answer = server.send(&Request::get(&format!("/board/{path}"))).await;
            assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"), "{path}");
        }
        for answer in [
            edit(&server, "hub-owner", "not-a-uuid").await,
            delete(&server, "hub-owner", "posts/not-a-uuid").await,
            delete(&server, "hub-owner", "comments/not-a-uuid").await,
            comment(&server, "hub-owner", "not-a-uuid", "").await,
        ] {
            assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"));
        }
        assert_eq!(read(&server, "unknown", "posts?page=2").await["posts"], json!([]));

        // A description that was stored before there was a limit can be read, but not stored again.
        let image = |length: usize| {
            let source = "/api/files/board/3f2b8c1e-5a47-4d9e-9b3a-1c2d3e4f5a6b.png";
            json!({ "type": "doc", "content": [{ "type": "image", "attrs": { "src": source, "alt": "가".repeat(length) } }] })
        };
        for (length, expected) in [(200, ""), (201, "INVALID_CONTENT")] {
            let body = json!({ "title": "그림", "content": image(length) });
            let answer = write(&server, "hub-owner", Request::patch(&format!("/board/posts/{post}")).json(body)).await;
            assert_eq!(answer.code(), expected);
        }
        let long = image(201);
        sqlx::query!("UPDATE iidx_post SET content = ?", long.to_string())
            .execute(server.database())
            .await
            .unwrap();
        assert_eq!(read(&server, "unknown", &format!("posts/{post}")).await["content"], long);
        server.stop().await;
    }

    #[tokio::test]
    async fn pages_begin_with_what_is_new() {
        let server = IidxServer::start("iidx_board_pages").await;
        server
            .run(
                "INSERT INTO iidx_post (id, author_id, kind, title, content, created_at, updated_at)
                     WITH RECURSIVE number (value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM number WHERE value < 31)
                     SELECT CONCAT('0c000000-0000-4000-8000-', LPAD(value, 12, '0')), '0a000000-0000-4000-8000-000000000001',
                         IF(value > 25, 'notice', 'general'), value, '{}', IF(value = 3, '2026-01-02', '2026-01-01'), '2026-01-01' FROM number;
                 INSERT INTO iidx_comment (id, post_id, author_id, content, created_at)
                     SELECT id, '0c000000-0000-4000-8000-000000000001', '0a000000-0000-4000-8000-000000000003', title, created_at FROM iidx_post",
            )
            .await;
        let first = read(&server, "unknown", "posts").await;
        let numbers = |numbers: &mut dyn Iterator<Item = u32>| numbers.map(|number| number.to_string()).collect::<Vec<_>>();
        // Of those that are equally old, the one with the largest identifier comes first.
        assert_eq!(
            strings(&first["posts"], "title"),
            numbers(&mut [3].into_iter().chain((7..=25).rev()))
        );
        assert_eq!(first["pagination"], json!({ "page": 1, "limit": 20, "total": 25, "totalPages": 2 }));
        let second = read(&server, "unknown", "posts?page=2").await;
        assert_eq!(strings(&second["posts"], "title"), ["6", "5", "4", "2", "1"]);
        for list in [&first, &second] {
            assert_eq!(strings(&list["notices"], "title"), ["31", "30", "29", "28", "27"]);
        }
        let comments = "posts/0c000000-0000-4000-8000-000000000001/comments";
        assert_eq!(
            read(&server, "unknown", &format!("{comments}?page=2")).await["comments"][0]["content"],
            "1"
        );
        let activity = read(&server, "hub-owner", "mine").await;
        assert_eq!(strings(&activity["posts"], "title"), ["3", "31", "30", "29", "28"]);
        assert_eq!(strings(&activity["comments"], "excerpt").len(), 8);

        // An account that was moved here without a profile gets one with its first post.
        let social = server.sign_in(SOCIAL).await;
        let answer = publish(&server, &social, "general", "첫 글").await;
        assert_eq!(answer.body["data"]["author"]["handle"], "user_0a0000000000");
        server.stop().await;
    }
}
