use axum::extract::{RawQuery, State};

use super::segment::Segment;
use crate::{
    iidx::{
        Iidx, IidxError, MyProfile, Profile, ProfileInput, ProfileRecords, Result, UserList,
        extract::{IidxJson, IidxViewer, IidxWriter},
        read_page,
    },
    response::Success,
};

fn unavailable(error: IidxError) -> IidxError {
    error.or_unavailable(|cause| IidxError::ProfileUnavailable(Some(cause)))
}

fn id(viewer: Option<&IidxViewer>) -> Option<&str> {
    viewer.map(|viewer| viewer.account.id.as_str())
}

pub async fn mine(State(iidx): State<Iidx>, viewer: IidxViewer) -> Result<Success<MyProfile>> {
    iidx.my_profile(&viewer.account.id).await.map(Success).map_err(unavailable)
}

pub async fn save(
    State(iidx): State<Iidx>,
    IidxWriter(viewer): IidxWriter,
    IidxJson(input): IidxJson<ProfileInput>,
) -> Result<Success<MyProfile>> {
    let saved = iidx.save_profile(&viewer.account.id, &input).await;
    saved.map(Success).map_err(unavailable)
}

pub async fn show(State(iidx): State<Iidx>, viewer: Option<IidxViewer>, Segment(handle): Segment) -> Result<Success<Profile>> {
    let profile = iidx.profile(&handle, id(viewer.as_ref())).await;
    profile.map(Success).map_err(unavailable)
}

pub async fn records(State(iidx): State<Iidx>, viewer: Option<IidxViewer>, Segment(handle): Segment) -> Result<Success<ProfileRecords>> {
    let records = iidx.profile_records(&handle, id(viewer.as_ref())).await;
    records.map(Success).map_err(unavailable)
}

pub async fn follow(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(handle): Segment) -> Result<Success<Profile>> {
    let profile = iidx.set_follow(&viewer.account.id, &handle, true).await;
    profile.map(Success).map_err(unavailable)
}

pub async fn unfollow(State(iidx): State<Iidx>, IidxWriter(viewer): IidxWriter, Segment(handle): Segment) -> Result<Success<Profile>> {
    let profile = iidx.set_follow(&viewer.account.id, &handle, false).await;
    profile.map(Success).map_err(unavailable)
}

pub async fn list(State(iidx): State<Iidx>, RawQuery(query): RawQuery) -> Result<Success<UserList>> {
    let page = read_page(query.as_deref()).ok_or(IidxError::InvalidPage)?;
    let users = iidx.users(page).await;
    users
        .map(Success)
        .map_err(|error| error.or_unavailable(IidxError::UsersUnavailable))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::iidx::testing::{ADMIN, AVATAR, Answer, FREE, FakeStorage, IidxServer, OWNER, Request, SOCIAL};

    const OTHER_AVATAR: &str = "avatar/00000000-0000-4000-8000-000000000009.png";

    fn input() -> Value {
        json!({ "name": " 새 이름 ", "handle": "renamed", "bio": " 소개 ", "isPublic": true, "avatarKey": null })
    }

    fn save(session: &str, name: &str, value: impl Into<Value>) -> Request {
        let mut body = input();
        body[name] = value.into();
        Request::patch("/profiles/me").session(session).on_page().json(body)
    }

    async fn get(server: &IidxServer, path: &str, session: &str) -> Answer {
        server.send(&Request::get(path).session(session)).await
    }

    async fn start(name: &str, storage: Option<&FakeStorage>) -> IidxServer {
        let storage = match storage {
            Some(storage) => Some(storage.start().await),
            None => None,
        };
        let server = IidxServer::start_with(name, storage).await;
        server
            .run("UPDATE iidx_profile SET is_public = TRUE WHERE handle IN ('owner', 'admin')")
            .await;
        server
    }

    #[tokio::test]
    async fn shows_what_visitors_may_see() {
        let server = start("iidx_profile", None).await;
        server
            .run(
                "INSERT INTO iidx_record (account_id, chart_id, lamp, score_grade, memo, updated_at) VALUES
                     ('0a000000-0000-4000-8000-000000000001', 'chart-11111111111111111111111111111111', 'HARD', 'AA', '비밀 메모', '2026-01-02'),
                     ('0a000000-0000-4000-8000-000000000001', 'chart-22222222222222222222222222222222', 'NO_PLAY', NULL, '', '2026-01-03'),
                     ('0a000000-0000-4000-8000-000000000001', 'chart-00000000000000000000000000000000', 'EASY', NULL, '', '2026-01-02'),
                     ('0a000000-0000-4000-8000-000000000001', 'chart-33333333333333333333333333333333', 'EASY', NULL, '', '2026-01-04');
                 UPDATE iidx_chart SET is_active = FALSE WHERE id = 'chart-33333333333333333333333333333333';
                 INSERT INTO iidx_import (account_id, channel, game_version, style, generated_at, dj_name, iidx_id, dan_rank, radar_soflan,
                         received_count, matched_count, changed_count, created_at) VALUES
                     ('0a000000-0000-4000-8000-000000000001', 'file', 33, 0, NOW(), 'OLD', '1234-5678', NULL, NULL, 1, 1, 1, '2026-01-01'),
                     ('0a000000-0000-4000-8000-000000000001', 'file', 33, 0, NOW(), 'TEST', '1234-5678', '十段', 124.1, 1, 1, 1, '2026-01-02'),
                     ('0a000000-0000-4000-8000-000000000001', 'file', 33, 0, NOW(), NULL, NULL, NULL, NULL, 1, 1, 1, '2026-01-03')",
            )
            .await;
        let shown = get(&server, "/profiles/owner", "unknown").await;
        let expected = json!({
            "handle": "owner", "name": "주인", "avatarUrl": null, "isPublic": true, "bio": "", "followerCount": 0, "followingCount": 0,
            "playedCount": 2, "isOwner": false, "isFollowing": false,
            "eamusement": {
                "djName": "TEST", "danRank": "十段",
                "notesRadar": { "NOTES": null, "CHORD": null, "PEAK": null, "CHARGE": null, "SCRATCH": null, "SOF-LAN": 124.1 },
                "syncedAt": "2026-01-02T00:00:00.000Z"
            }
        });
        assert_eq!(shown.body["data"].to_string(), expected.to_string());
        let records = get(&server, "/profiles/owner/records", "unknown").await;
        let charts: Vec<_> = records.body["data"]["records"].as_array().unwrap().iter().collect();
        let expected = json!({
            "chartId": "chart-11111111111111111111111111111111", "title": "같은 곡", "difficulty": "L", "version": "1", "lamp": "HARD",
            "scoreGrade": "AA", "updatedAt": "2026-01-02T00:00:00.000Z"
        });
        assert_eq!(charts[2].to_string(), expected.to_string());
        assert_eq!(charts[0]["lamp"], "NO_PLAY");
        assert_eq!(charts.len(), 3);
        let everything = format!("{}{}", shown.body, records.body);
        for secret in [OWNER, "owner@example.test", "1234-5678", "비밀 메모", "compare-user"] {
            assert!(!everything.contains(secret), "{secret}");
        }

        // Without any value there is no radar.
        server.run("UPDATE iidx_import SET radar_soflan = NULL").await;
        let shown = get(&server, "/profiles/owner", "hub-owner").await;
        assert_eq!(shown.body["data"]["eamusement"]["notesRadar"], Value::Null);
        assert_eq!(shown.body["data"]["isOwner"], true);
        server.stop().await;
    }

    #[tokio::test]
    async fn hides_what_is_not_public() {
        let server = start("iidx_profile_private", None).await;
        let free = server.sign_in(FREE).await;
        for path in ["free", "missing", "BAD-HANDLE", "%ff", "%ED%95%9C%EA%B8%80"] {
            for (path, session) in [
                (format!("/profiles/{path}"), "unknown"),
                (format!("/profiles/{path}"), "hub-owner"),
                (format!("/profiles/{path}/records"), "hub-admin"),
            ] {
                let answer = get(&server, &path, session).await;
                assert_eq!((answer.status, answer.code()), (404, "PROFILE_NOT_FOUND"), "{path}");
            }
            let follow = Request::put(&format!("/profiles/{path}/follow")).session("hub-owner").on_page();
            assert_eq!(server.send(&follow).await.code(), "PROFILE_NOT_FOUND");
        }
        for path in ["/profiles/free", "/profiles/free/records"] {
            assert_eq!(get(&server, path, &free).await.status, 200);
        }

        // Somebody without a profile gets one when they look for it, but nobody else can make them have one.
        let social = server.sign_in(SOCIAL).await;
        let path = "/profiles/user_0a0000000000";
        assert_eq!(get(&server, path, "hub-owner").await.status, 404);
        assert_eq!(get(&server, path, &social).await.body["data"]["isOwner"], true);
        let expected = json!({
            "userId": SOCIAL, "handle": "user_0a0000000000", "name": "비밀번호 없음", "bio": "", "avatarKey": null, "avatarUrl": null, "isPublic": false
        });
        assert_eq!(
            get(&server, "/profiles/me", &social).await.body["data"].to_string(),
            expected.to_string()
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn stores_what_somebody_says_about_themselves() {
        let server = start("iidx_profile_save", None).await;
        let page = server.sign_in(OWNER).await;
        for (request, expected) in [
            (save(&page, "handle", "admin"), (409, "HANDLE_TAKEN")),
            (save(&page, "avatarKey", AVATAR), (400, "INVALID_AVATAR")),
            (save(&page, "avatarKey", "../secret.png"), (400, "INVALID_INPUT")),
            (save(&page, "userId", FREE), (400, "INVALID_INPUT")),
        ] {
            let answer = server.send(&request).await;
            assert_eq!((answer.status, answer.code()), expected);
        }
        let mine = get(&server, "/profiles/me", &page).await.body["data"].clone();
        assert_eq!((&mine["handle"], &mine["name"]), (&json!("owner"), &json!("주인")));

        let saved = server.send(&save(&page, "isPublic", true)).await.body["data"].clone();
        let expected = json!({
            "userId": OWNER, "handle": "renamed", "name": "새 이름", "bio": "소개", "avatarKey": null, "avatarUrl": null, "isPublic": true
        });
        assert_eq!(saved.to_string(), expected.to_string());
        // The name is the one that the session shows, while that of the user of the hub stays.
        let session = server.send(&Request::get("/auth/get-session").session(&page)).await;
        assert_eq!(session.body["user"]["name"], "새 이름");
        let names = sqlx::query_scalar!("SELECT name FROM user WHERE id = 'compare-user-normal'");
        assert_ne!(names.fetch_one(server.database()).await.unwrap(), "새 이름");
        // Saving the same again is fine.
        assert_eq!(server.send(&save(&page, "isPublic", true)).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn gives_a_handle_to_one_of_two_people() {
        let server = start("iidx_profile_race", None).await;
        let sessions = [server.sign_in(OWNER).await, server.sign_in(ADMIN).await, server.sign_in(FREE).await];
        for _ in 0..5 {
            let requests = sessions.each_ref().map(|session| save(session, "handle", "wanted"));
            let [first, second, third] = &requests;
            let (first, second, third) = tokio::join!(server.send(first), server.send(second), server.send(third));
            let mut codes = [first, second, third].map(|answer| (answer.status, answer.code().to_owned()));
            codes.sort_unstable();
            let taken = (409, "HANDLE_TAKEN".to_owned());
            assert_eq!(codes, [(200, String::new()), taken.clone(), taken]);
            server
                .run("UPDATE iidx_profile SET handle = CONCAT('p_', RIGHT(account_id, 3)) WHERE handle = 'wanted'")
                .await;
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn deletes_the_picture_that_nobody_shows_anymore() {
        let storage = FakeStorage::default();
        let server = start("iidx_profile_picture", Some(&storage)).await;
        server
            .run(
                "INSERT INTO iidx_file (`key`, owner_id, purpose, content_type, size, created_at) VALUES
                     ('avatar/00000000-0000-4000-8000-000000000001.png', '0a000000-0000-4000-8000-000000000001', 'avatar', 'image/png', 1, NOW()),
                     ('avatar/00000000-0000-4000-8000-000000000008.png', '0a000000-0000-4000-8000-000000000001', 'board', 'image/png', 1, NOW()),
                     ('avatar/00000000-0000-4000-8000-000000000009.png', '0a000000-0000-4000-8000-000000000003', 'avatar', 'image/png', 1, NOW())",
            )
            .await;
        let page = server.sign_in(OWNER).await;
        for key in [OTHER_AVATAR, "avatar/00000000-0000-4000-8000-000000000008.png"] {
            assert_eq!(server.send(&save(&page, "avatarKey", key)).await.code(), "INVALID_AVATAR");
        }
        for _ in 0..2 {
            let saved = server.send(&save(&page, "avatarKey", AVATAR)).await.body["data"].clone();
            assert_eq!(saved["avatarUrl"], format!("/api/files/{AVATAR}"));
        }
        assert_eq!(storage.deleted(), Vec::<String>::new());
        let shown = get(&server, "/profiles/renamed", "unknown").await;
        assert_eq!(shown.body["data"]["avatarUrl"], format!("/api/files/{AVATAR}"));

        let files = async || {
            let files = sqlx::query_scalar!("SELECT COUNT(*) FROM iidx_file WHERE `key` = ?", AVATAR);
            files.fetch_one(server.database()).await.unwrap()
        };
        // The profile is saved although the storage fails. The record stays, so that the file can still be found.
        storage.set_down(true);
        assert_eq!(server.send(&save(&page, "avatarKey", Value::Null)).await.status, 200);
        assert_eq!(files().await, 1);
        storage.set_down(false);
        server.send(&save(&page, "avatarKey", AVATAR)).await;
        assert_eq!(server.send(&save(&page, "avatarKey", Value::Null)).await.status, 200);
        assert_eq!((storage.deleted(), files().await), (vec![AVATAR.to_owned()], 0));
        server.stop().await;
    }

    #[tokio::test]
    async fn follows_somebody_once() {
        let server = start("iidx_follow", None).await;
        let follow = |handle: &str| Request::put(&format!("/profiles/{handle}/follow")).on_page();
        let unfollow = |handle: &str| Request::delete(&format!("/profiles/{handle}/follow")).on_page();
        for request in [follow("owner"), unfollow("owner")] {
            let answer = server.send(&request.session("hub-owner")).await;
            assert_eq!((answer.status, answer.code()), (400, "CANNOT_FOLLOW_SELF"));
        }
        for _ in 0..2 {
            let profile = server.send(&follow("admin").session("hub-owner")).await.body["data"].clone();
            assert_eq!((&profile["followerCount"], &profile["isFollowing"]), (&json!(1), &json!(true)));
        }
        let shown = get(&server, "/profiles/admin", "unknown").await.body["data"].clone();
        assert_eq!((&shown["followerCount"], &shown["isFollowing"]), (&json!(1), &json!(false)));
        assert_eq!(get(&server, "/profiles/owner", "unknown").await.body["data"]["followingCount"], 1);
        for _ in 0..2 {
            let profile = server.send(&unfollow("admin").session("hub-owner")).await.body["data"].clone();
            assert_eq!((&profile["followerCount"], &profile["isFollowing"]), (&json!(0), &json!(false)));
        }
        // Two people who follow each other at once wait for each other's account.
        for _ in 0..10 {
            let (first, second) = (follow("admin").session("hub-owner"), follow("owner").session("hub-admin"));
            let (first, second) = tokio::join!(server.send(&first), server.send(&second));
            assert_eq!((first.status, second.status), (200, 200));
            server.run("DELETE FROM iidx_follow").await;
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_people_by_their_last_record() {
        let server = start("iidx_users", None).await;
        server
            .run(
                "INSERT INTO iidx_account (id, name, created_at, updated_at)
                     WITH RECURSIVE number (value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM number WHERE value < 21)
                     SELECT LPAD(value, 36, '0'), CONCAT('사람 ', value), NOW(), NOW() FROM number;
                 INSERT INTO iidx_profile (account_id, handle, is_public, created_at, updated_at)
                     SELECT id, CONCAT('player_', RIGHT(id, 2)), TRUE, '2026-01-01', '2026-01-01' FROM iidx_account WHERE id LIKE '00%';
                 INSERT INTO iidx_record_revision (account_id, revision, updated_at)
                     SELECT account_id, 1, IF(handle = 'player_07', '2026-02-02', '2026-02-01') FROM iidx_profile;
                 UPDATE iidx_record_revision SET updated_at = NULL WHERE account_id = '0a000000-0000-4000-8000-000000000003'",
            )
            .await;
        let list = async |query: &str| {
            let answer = get(&server, &format!("/users{query}"), "unknown").await;
            assert_eq!(answer.status, 200, "{query}");
            let users = answer.body["data"]["users"].as_array().unwrap().clone();
            let handles: Vec<_> = users.iter().map(|user| user["handle"].as_str().unwrap().to_owned()).collect();
            (handles, answer.body["data"].clone())
        };
        // Those who hide themselves and those who never recorded anything are not in the list.
        let (handles, first) = list("").await;
        assert_eq!(handles[..4], ["player_07", "owner", "player_01", "player_02"]);
        assert_eq!(handles.len(), 20);
        assert_eq!(
            first["users"][0].to_string(),
            json!({ "handle": "player_07", "name": "사람 7", "avatarUrl": null, "updatedAt": "2026-02-02T00:00:00.000Z" }).to_string()
        );
        assert_eq!(first["pagination"], json!({ "page": 1, "limit": 20, "total": 22, "totalPages": 2 }));
        assert_eq!(list("?page=2").await.0, ["player_20", "player_21"]);
        assert_eq!(list("?page=9007199254740991").await.0, Vec::<String>::new());
        for query in ["?page=0", "?page=", "?page=a", "?page=041"] {
            let answer = get(&server, &format!("/users{query}"), "unknown").await;
            assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"));
            assert_eq!(answer.body["error"]["message"], "페이지 번호를 확인해 주세요.");
        }
        server.stop().await;
    }
}
