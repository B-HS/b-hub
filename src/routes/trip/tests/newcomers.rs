use axum::http::{Method, header::COOKIE};
use serde_json::{Value, json};
use sqlx::query_scalar;
use tokio::join;

use super::{Person, Site, day};
use crate::{
    time::Timestamp,
    trip::{PRIVACY_VERSION, TERMS_VERSION},
};

fn consent(username: &str) -> Value {
    json!({ "username": username, "termsVersion": TERMS_VERSION, "privacyVersion": PRIVACY_VERSION })
}

impl Site {
    /// What the pages know about somebody. This answers without an envelope.
    async fn session(&self, person: Person) -> Value {
        self.get(person, "/auth/get-session?disableRefresh=true").await.body
    }

    async fn invite(&self, trip_id: &str, email: &str, role: &str) {
        let sql = format!(
            "INSERT INTO trip_invite (id, trip_id, email, role, invited_by) VALUES (UUID(), '{trip_id}', '{email}', '{role}', '{}')",
            Person::Owner.id()
        );
        self.run(&sql).await;
    }

    async fn consents(&self, person: Person) -> Vec<(String, String, Timestamp)> {
        sqlx::query_as("SELECT document, version, accepted_at FROM trip_user_consent WHERE user_id = ? ORDER BY document DESC")
            .bind(person.id())
            .fetch_all(&self.server.database)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn takes_nothing_from_somebody_before_they_agree() {
    let site = Site::start("welcome").await;
    let (first, second) = (site.create(Person::Owner).await, site.create(Person::Owner).await);
    site.invite(&first, "operator@example.test", "editor").await;
    site.invite(&second, "operator@example.test", "viewer").await;
    let session = site.session(Person::Newcomer).await;
    assert_eq!(
        (
            &session["user"]["name"],
            &session["user"]["hasProfile"],
            &session["user"]["username"]
        ),
        (&json!("Operator"), &json!(false), &Value::Null)
    );
    // Nobody can be a member without a profile, so the invitations wait.
    let accepted = site.post(Person::Newcomer, "/me/invites/accept", Value::Null).await;
    assert_eq!(accepted.data(), json!({ "accepted": 0 }));

    let stale = "auth.errors.CONSENT_VERSION_MISMATCH";
    for (field, value, message) in [
        ("username", json!(null), "error.invalidInput"),
        ("username", json!(" a "), "validation.usernameTooShort"),
        ("username", json!("a".repeat(31)), "validation.usernameTooLong"),
        ("username", json!("이름입니다"), "validation.usernamePattern"),
        ("username", json!("a-b"), "validation.usernamePattern"),
        ("username", json!("OWNER"), "error.usernameTaken"),
        ("termsVersion", json!("2026-01-01"), stale),
        ("privacyVersion", json!("2026-01-01"), stale),
        ("termsVersion", json!(""), "error.invalidInput"),
        ("privacyVersion", json!(null), "error.invalidInput"),
    ] {
        let mut body = consent("new.comer");
        body[field] = value;
        let refused = site.post(Person::Newcomer, "/me/welcome", body.clone()).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", message), "{body}");
    }
    assert_eq!(site.session(Person::Newcomer).await["user"]["hasProfile"], false);
    assert_eq!(site.consents(Person::Newcomer).await, []);

    let welcomed = site.post(Person::Newcomer, "/me/welcome", consent(" New.Comer ")).await;
    assert_eq!(welcomed.data(), json!({ "username": "new.comer" }));
    let session = site.session(Person::Newcomer).await;
    assert_eq!(session["user"]["id"], Person::Newcomer.id());
    for (field, expected) in [
        ("name", json!("Operator")),
        ("username", json!("new.comer")),
        ("displayUsername", json!("new.comer")),
        ("email", json!("operator@example.test")),
        ("emailVerified", json!(true)),
        ("role", json!("user")),
        ("hasProfile", json!(true)),
    ] {
        assert_eq!(session["user"][field], expected, "{field}");
    }
    assert!(session["session"].get("token").is_none() && session["session"]["expiresAt"].is_string());
    let consents = site.consents(Person::Newcomer).await;
    let agreed: Vec<_> = consents
        .iter()
        .map(|(document, version, _)| (document.as_str(), version.as_str()))
        .collect();
    assert_eq!(agreed, [("terms", TERMS_VERSION), ("privacy", PRIVACY_VERSION)]);

    // The invitations came along.
    for (id, role) in [(&first, "editor"), (&second, "viewer")] {
        let trip = site.get(Person::Newcomer, &format!("/trips/{id}")).await.data();
        assert_eq!((&trip["viewerRole"], &trip["revision"]), (&json!(role), &json!(1)));
    }
    site.create(Person::Newcomer).await;

    // Sending the form again changes neither the name nor when they agreed.
    let again = site.post(Person::Newcomer, "/me/welcome", consent("other")).await;
    assert_eq!(again.data(), json!({ "username": "new.comer" }));
    assert_eq!(site.consents(Person::Newcomer).await, consents);
    assert_eq!(site.session(Person::Owner).await["user"]["role"], "admin");
    site.stop().await;
}

#[tokio::test]
async fn asks_again_after_the_documents_changed() {
    let site = Site::start("consent").await;
    let trip = site.create(Person::Viewer).await;
    let agreed = async || {
        let session = site.session(Person::Viewer).await;
        (session["user"]["hasProfile"].clone(), session["user"]["hasAgreed"].clone())
    };
    assert_eq!(agreed().await, (json!(true), json!(true)));
    site.run("UPDATE trip_user_consent SET version = '2026-01-01' WHERE document = 'privacy'")
        .await;
    assert_eq!(agreed().await, (json!(true), json!(false)));
    // They still see what is theirs, but cannot store anything.
    assert_eq!(site.get(Person::Viewer, &format!("/trips/{trip}")).await.status, 200);
    let refused = site.delete(Person::Viewer, &format!("/trips/{trip}")).await;
    assert_eq!(refused.failure(), (403, "CONSENT_REQUIRED", "error.forbidden"));

    let mut stale = consent("");
    stale["termsVersion"] = json!("2026-01-01");
    let refused = site.put(Person::Viewer, "/me/consent", stale).await;
    assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "auth.errors.CONSENT_VERSION_MISMATCH"));
    let without_profile = site.put(Person::Newcomer, "/me/consent", consent("")).await;
    assert_eq!(without_profile.failure(), (403, "PROFILE_REQUIRED", "error.forbidden"));
    assert_eq!(site.put(Person::Nobody, "/me/consent", consent("")).await.status, 401);
    for _ in 0..2 {
        let renewed = site.put(Person::Viewer, "/me/consent", consent("")).await;
        assert_eq!(renewed.data(), json!({ "hasAgreed": true }));
    }
    assert_eq!(agreed().await, (json!(true), json!(true)));
    // What they agreed to before stays on record.
    let versions: Vec<_> = site
        .consents(Person::Viewer)
        .await
        .into_iter()
        .map(|(_, version, _)| version)
        .collect();
    assert_eq!(versions.len(), 3);
    assert_eq!(site.delete(Person::Viewer, &format!("/trips/{trip}")).await.status, 200);
    site.stop().await;
}

#[tokio::test]
async fn gives_a_name_to_one_person_only() {
    let site = Site::start("welcome_race").await;
    site.run("DELETE FROM trip_profile WHERE user_id = 'test-user-editor'").await;
    let send = |person| site.post(person, "/me/welcome", consent("wanted"));
    let (first, second) = join!(send(Person::Newcomer), send(Person::Viewer));
    let mut statuses = [first.status, second.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 400]);
    let (winner, loser) = if first.status == 200 {
        (Person::Newcomer, second)
    } else {
        (Person::Viewer, first)
    };
    assert_eq!(loser.failure(), (400, "VALIDATION_ERROR", "error.usernameTaken"));

    site.run(&format!("DELETE FROM trip_profile WHERE user_id = '{}'", winner.id()))
        .await;
    let (first, second) = join!(send(winner), send(winner));
    assert_eq!(
        (first.data(), second.data()),
        (json!({ "username": "wanted" }), json!({ "username": "wanted" }))
    );
    assert_eq!(site.consents(winner).await.len(), 2);
    site.stop().await;
}

#[tokio::test]
async fn only_accepts_invitations_with_a_verified_email() {
    let site = Site::start("invites").await;
    let ids = [site.create(Person::Owner).await, site.create(Person::Owner).await];
    let waiting = async |person| site.get(person, "/me/invites/waiting").await.data();
    let accept = async |person| site.post(person, "/me/invites/accept", Value::Null).await.data();
    let is_waiting = |is_waiting: bool| json!({ "isWaiting": is_waiting });
    let accepted = |count: usize| json!({ "accepted": count });

    site.change_email(Person::Stranger, "Friend@example.test", false).await;
    assert_eq!(waiting(Person::Stranger).await, is_waiting(false));
    site.invite(&ids[0], "friend@example.test", "viewer").await;
    site.invite(&ids[1], "friend@example.test", "editor").await;
    assert_eq!(waiting(Person::Stranger).await, is_waiting(true));
    assert_eq!(accept(Person::Stranger).await, accepted(0));

    // For the database, this is the same email.
    site.change_email(Person::Stranger, "fríend@example.test", false).await;
    assert_eq!(waiting(Person::Stranger).await, is_waiting(false));
    site.change_email(Person::Stranger, "fríend@example.test", true).await;
    assert_eq!(accept(Person::Stranger).await, accepted(0));

    site.change_email(Person::Stranger, "Friend@example.test", true).await;
    assert_eq!(waiting(Person::Stranger).await, is_waiting(false));
    let (first, second) = join!(accept(Person::Stranger), accept(Person::Stranger));
    let count = |answer: &Value| answer["accepted"].as_i64().unwrap();
    assert_eq!(count(&first) + count(&second), 2, "{first} {second}");
    assert_eq!(accept(Person::Stranger).await, accepted(0));
    for (id, role) in ids.iter().zip(["viewer", "editor"]) {
        let trip = site.get(Person::Stranger, &format!("/trips/{id}")).await.data();
        assert_eq!((&trip["viewerRole"], &trip["revision"]), (&json!(role), &json!(1)));
        let members = site.get(Person::Owner, &format!("/trips/{id}/members")).await.data();
        assert_eq!(members["invites"], json!([]));
    }

    // A later invitation decides what a member may do.
    site.run("UPDATE trip_invite SET role = 'editor', accepted_at = NULL").await;
    assert_eq!(accept(Person::Stranger).await, accepted(2));
    let trip = site.get(Person::Stranger, &format!("/trips/{}", ids[0])).await.data();
    assert_eq!(trip["viewerRole"], "editor");
    site.stop().await;
}

#[tokio::test]
async fn signs_in_with_the_hub() {
    let site = Site::start("auth").await;
    let unauthorized = (401, "UNAUTHORIZED", "error.unauthorized");
    for (method, path) in [
        (Method::POST, "/me/welcome"),
        (Method::POST, "/me/invites/accept"),
        (Method::GET, "/me/invites/waiting"),
        (Method::POST, "/uploads"),
    ] {
        let send = |cookie: &str| {
            let request = site.request(Person::Nobody, method.clone(), path).header(COOKIE, cookie);
            Site::reply(request)
        };
        assert_eq!(
            site.send(Person::Nobody, method.clone(), path, &Value::Null).await.failure(),
            unauthorized,
            "{path}"
        );
        // Cookies of the other sites mean nothing here.
        let token = Person::Owner.token().unwrap();
        for name in ["__Host-iidx.session", "__Host-rbms.session", "__Host-trip.session"] {
            assert_eq!(send(&format!("{name}={token}")).await.failure(), unauthorized, "{path} {name}");
        }
        if method == Method::GET {
            continue;
        }
        let borrowed = site.borrow(Person::Editor).await;
        assert_eq!(send(&borrowed).await.failure(), (403, "FORBIDDEN", "error.forbidden"), "{path}");
        let mut foreign = site.request(Person::Owner, method, path).build().unwrap();
        foreign.headers_mut().insert("origin", "https://evil.gumyo.net".parse().unwrap());
        assert_eq!(site.client.execute(foreign).await.unwrap().status(), 403, "{path}");
    }
    site.run("UPDATE trip_profile SET banned = TRUE WHERE user_id = 'compare-user-normal'")
        .await;
    assert_eq!(site.session(Person::Editor).await, Value::Null);
    assert_eq!(
        site.post(Person::Editor, "/me/welcome", consent("again")).await.failure(),
        unauthorized
    );

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let address = format!("http://{}/api/trip/auth/start?provider=github&next=/trips", site.server.address);
    let started = client.get(address).send().await.unwrap();
    assert_eq!(started.status(), 302);
    let location = started.headers()["location"].to_str().unwrap();
    assert!(location.starts_with("https://hub.example.test/api/auth/sso/trip?"), "{location}");
    for path in ["/auth/admin/list-users", "/auth/list-sessions", "/auth/callback"] {
        assert_eq!(
            site.get(Person::Owner, path).await.failure(),
            (404, "NOT_FOUND", "error.notFound"),
            "{path}"
        );
    }
    assert_eq!(site.session(Person::Nobody).await, Value::Null);
    let signed_out = site.post(Person::Viewer, "/auth/sign-out", Value::Null).await;
    assert_eq!((signed_out.status, signed_out.body), (200, json!({ "success": true })));
    assert_eq!(site.get(Person::Viewer, "/trips").await.failure(), unauthorized);

    let capabilities = site.get(Person::Nobody, "/capabilities").await.data();
    let expected = json!({
        "uploads": false, "ai": false, "storageBaseUrl": null, "termsVersion": TERMS_VERSION, "privacyVersion": PRIVACY_VERSION,
    });
    assert_eq!(capabilities, expected);
    site.stop().await;
}

#[tokio::test]
async fn forgets_a_deleted_user_and_counts_what_is_left() {
    let site = Site::start("deleted_user").await;
    let kept = site.create_shared().await;
    let gone = site.create(Person::Editor).await;
    let kind = site.get(Person::Editor, &format!("/trips/{gone}")).await.data()["scheduleKinds"][0]["id"].clone();
    let mut full = day("하루");
    full["scheduleItems"] = json!([{ "timeLabel": "9", "title": "A", "kindId": kind }]);
    site.put(Person::Editor, &format!("/trips/{gone}/days"), full).await.data();
    for person in [Person::Editor, Person::Viewer] {
        site.put(person, &format!("/trips/{kept}/like"), json!({ "liked": true }))
            .await
            .data();
    }
    let (editor, viewer) = (Person::Editor.id(), Person::Viewer.id());
    site.run(&format!(
        "INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt, trip_id, like_count, comment_count, accepted_comment_id)
            SELECT 'kept', id, '{viewer}', 'A', '{{}}', '', '{gone}', 2, 4, 'accepted' FROM trip_board LIMIT 1;
         INSERT INTO trip_post (id, board_id, author_id, title, body, excerpt)
            SELECT 'gone', id, '{editor}', 'B', '{{}}', '' FROM trip_board LIMIT 1;
         INSERT INTO trip_post_like (user_id, post_id) VALUES ('{editor}', 'kept'), ('{viewer}', 'kept');
         INSERT INTO trip_comment (id, post_id, author_id, parent_id, body, is_accepted, deleted_at) VALUES
            ('accepted', 'kept', '{editor}', NULL, 'a', TRUE, NULL), ('reply', 'kept', '{viewer}', 'accepted', 'b', FALSE, NULL),
            ('own', 'kept', '{viewer}', NULL, 'c', FALSE, NULL), ('hidden', 'kept', '{viewer}', NULL, 'd', FALSE, NOW());"
    ))
    .await;

    site.administrate("remove-user", Person::Editor).await;
    for table in [
        format!("trip_trip WHERE id = '{gone}'"),
        format!("trip_day WHERE trip_id = '{gone}'"),
        format!("trip_profile WHERE user_id = '{editor}'"),
        format!("trip_member WHERE user_id = '{editor}'"),
        "trip_post WHERE id = 'gone'".to_owned(),
    ] {
        assert_eq!(site.count(&table).await, 0, "{table}");
    }
    let left = "trip_post WHERE id = 'kept' AND like_count = 1 AND comment_count = 1 AND accepted_comment_id IS NULL AND trip_id IS NULL";
    assert_eq!(site.count(left).await, 1);
    let likes = site.get(Person::Owner, &format!("/trips/{kept}/like")).await.data();
    assert_eq!(likes["count"], 1);
    // That somebody else is gone does not change the trip.
    assert_eq!(site.detail(&kept).await["revision"], 0);

    // Somebody who never used the application is deleted as well.
    site.administrate("remove-user", Person::Newcomer).await;
    let users: i64 = query_scalar("SELECT COUNT(*) FROM user WHERE id IN (?, ?)")
        .bind(editor)
        .bind(Person::Newcomer.id())
        .fetch_one(&site.server.database)
        .await
        .unwrap();
    assert_eq!(users, 0);
    site.stop().await;
}
