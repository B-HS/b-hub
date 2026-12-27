use axum::http::{Method, header::COOKIE};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, MySqlPool, raw_sql};
use tokio::join;

use crate::{
    Config, golden,
    testing::TestServer,
    trip::{PRIVACY_VERSION, TERMS_VERSION},
};

mod community;
mod newcomers;
mod pictures;
mod reports;

/// Nobody has this identifier.
const UNKNOWN: &str = "00000000-0000-0000-0000-000000000000";
const SITE: &str = "https://trip.gumyo.net";
const PROFILES: &str = "
    INSERT INTO trip_profile (user_id, name, username) VALUES
        ('compare-user-admin', '주인', 'owner'),
        ('compare-user-normal', '편집자', 'editor'),
        ('test-user-editor', '구경꾼', 'viewer'),
        ('compare-user-other', '남', NULL);
";
const WRITES: [(Method, &str); 22] = [
    (Method::PUT, "/content"),
    (Method::PUT, "/basics"),
    (Method::PUT, "/flights"),
    (Method::PUT, "/lodgings"),
    (Method::PUT, "/sidebar"),
    (Method::PUT, "/bookings"),
    (Method::PUT, "/info-sections"),
    (Method::PUT, "/schedule-kinds"),
    (Method::PUT, "/days"),
    (Method::DELETE, "/days/{unknown}"),
    (Method::PUT, "/day-order"),
    (Method::PUT, "/favorite"),
    (Method::PUT, "/like"),
    (Method::PUT, "/schedule-items/{unknown}/check"),
    (Method::PUT, "/bookings/{unknown}/check"),
    (Method::DELETE, "/days/{unknown}/checks"),
    (Method::PUT, "/days/{unknown}/memo"),
    (Method::PUT, "/share"),
    (Method::POST, "/members"),
    (Method::PATCH, "/members/somebody"),
    (Method::DELETE, "/members/somebody"),
    (Method::DELETE, "/invites/{unknown}"),
];

/// Lets everybody who has a profile agree to the current documents.
pub async fn agree(database: &MySqlPool) {
    for (document, version) in [("terms", TERMS_VERSION), ("privacy", PRIVACY_VERSION)] {
        let consents = "INSERT INTO trip_user_consent (id, user_id, document, version) SELECT UUID(), user_id, ?, ? FROM trip_profile";
        sqlx::query(consents).bind(document).bind(version).execute(database).await.unwrap();
    }
}

/// Who sends a request. The names say what they are to the trip of the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Person {
    Nobody,
    Owner,
    Editor,
    Viewer,
    /// Uses the application, but has nothing to do with the trip. The email is not verified.
    Stranger,
    /// Is signed in, but has not agreed to the terms.
    Newcomer,
}

struct Site {
    server: Box<TestServer>,
    client: reqwest::Client,
}

struct Reply {
    status: u16,
    body: Value,
}

impl Person {
    fn token(self) -> Option<&'static str> {
        match self {
            Self::Nobody => None,
            Self::Owner => Some("compare-session-token-admin-0001"),
            Self::Editor => Some("compare-session-token-user-00001"),
            Self::Viewer => Some("test-session-token-editor"),
            Self::Stranger => Some("compare-session-token-other-0001"),
            Self::Newcomer => Some("test-session-token-operator"),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Nobody => "",
            Self::Owner => "compare-user-admin",
            Self::Editor => "compare-user-normal",
            Self::Viewer => "test-user-editor",
            Self::Stranger => "compare-user-other",
            Self::Newcomer => "test-user-operator",
        }
    }
}

impl Reply {
    #[track_caller]
    fn data(self) -> Value {
        assert_eq!(self.status, 200, "{}", self.body);
        self.body["data"].clone()
    }

    fn failure(&self) -> (u16, &str, &str) {
        let text = |name: &str| self.body["error"][name].as_str().unwrap_or_default();
        (self.status, text("code"), text("message"))
    }
}

impl Site {
    async fn start(name: &str) -> Self {
        Self::start_configured(name, |_| ()).await
    }

    async fn start_configured(name: &str, change: impl FnOnce(&mut Config)) -> Self {
        let server = Box::pin(TestServer::start_configured(&format!("trip_{name}"), change)).await;
        server.switch("trip", "on").await;
        let site = Self {
            server: Box::new(server),
            client: reqwest::Client::new(),
        };
        site.run(PROFILES).await;
        agree(&site.server.database).await;
        site
    }

    async fn run(&self, sql: &str) {
        raw_sql(AssertSqlSafe(sql.to_owned())).execute(&self.server.database).await.unwrap();
    }

    fn request(&self, person: Person, method: Method, path: &str) -> reqwest::RequestBuilder {
        let url = format!("http://{}/api/trip{path}", self.server.address);
        let request = self.client.request(method, url).header("origin", SITE);
        match self.cookie(person) {
            Some(cookie) => request.header(COOKIE, cookie),
            None => request,
        }
    }

    fn cookie(&self, person: Person) -> Option<String> {
        let cookie = self.server.state.auth.session_cookie(person.token()?);
        cookie.to_str().unwrap().split(';').next().map(str::to_owned)
    }

    async fn send(&self, person: Person, method: Method, path: &str, body: &Value) -> Reply {
        let request = self.request(person, method, path);
        Self::reply(if body.is_null() { request } else { request.json(body) }).await
    }

    async fn reply(request: reqwest::RequestBuilder) -> Reply {
        let response = request.send().await.unwrap();
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        Reply {
            status: response.status().as_u16(),
            body: response.json().await.unwrap(),
        }
    }

    /// The cookies of an administrator who looks at the site as somebody else.
    async fn borrow(&self, person: Person) -> String {
        let borrowed = self.administrate("impersonate-user", person).await;
        let cookies = borrowed.headers().get_all("set-cookie").iter();
        let cookies: Vec<_> = cookies.filter_map(|cookie| cookie.to_str().unwrap().split(';').next()).collect();
        cookies.join("; ")
    }

    /// Lets an administrator of the hub do something to a user.
    async fn administrate(&self, action: &str, person: Person) -> reqwest::Response {
        let address = format!("http://{}/api/auth/admin/{action}", self.server.address);
        let request = self.client.post(address).header(COOKIE, self.cookie(Person::Owner).unwrap());
        let request = request.header("origin", "https://hub.example.test");
        let response = request.json(&json!({ "userId": person.id() })).send().await.unwrap();
        assert_eq!(response.status(), 200, "{action}");
        response
    }

    async fn change_email(&self, person: Person, email: &str, is_verified: bool) {
        self.run(&format!(
            "UPDATE user SET email = '{email}', email_verified = {is_verified} WHERE id = '{}'",
            person.id()
        ))
        .await;
    }

    async fn count(&self, table_and_condition: &str) -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table_and_condition}");
        let count = sqlx::query_scalar(AssertSqlSafe(sql));
        count.fetch_one(&self.server.database).await.unwrap()
    }

    async fn get(&self, person: Person, path: &str) -> Reply {
        self.send(person, Method::GET, path, &Value::Null).await
    }

    async fn post(&self, person: Person, path: &str, body: Value) -> Reply {
        self.send(person, Method::POST, path, &body).await
    }

    async fn put(&self, person: Person, path: &str, body: Value) -> Reply {
        self.send(person, Method::PUT, path, &body).await
    }

    async fn delete(&self, person: Person, path: &str) -> Reply {
        self.send(person, Method::DELETE, path, &Value::Null).await
    }

    async fn create(&self, person: Person) -> String {
        let reply = self.send(person, Method::POST, "/trips", &new_trip()).await;
        text(&reply.data()["id"])
    }

    /// A trip with an editor and a viewer.
    async fn create_shared(&self) -> String {
        let id = self.create(Person::Owner).await;
        for (person, role) in [(Person::Editor, "editor"), (Person::Viewer, "viewer")] {
            let sql = format!(
                "INSERT INTO trip_member (trip_id, user_id, role) VALUES ('{id}', '{}', '{role}')",
                person.id()
            );
            self.run(&sql).await;
        }
        id
    }

    async fn detail(&self, id: &str) -> Value {
        self.get(Person::Owner, &format!("/trips/{id}")).await.data()
    }

    async fn settle(&self) {
        while !self.server.state.background.running().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    async fn stop(self) {
        let Self { server, .. } = self;
        Box::pin(async move { server.stop().await }).await;
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn list(value: &Value) -> Vec<Value> {
    value.as_array().unwrap().clone()
}

/// One field of every row.
fn each(rows: &Value, field: &str) -> Value {
    list(rows).iter().map(|row| row[field].clone()).collect()
}

fn new_trip() -> Value {
    json!({
        "title": " 오사카 ", "destination": "Osaka, Japan", "startDate": "2026-10-01", "endDate": "2026-10-07",
        "destinations": [{ "countryCode": "JP", "city": "오사카" }, { "countryCode": "KR" }],
    })
}

fn day(title: &str) -> Value {
    json!({ "date": "2026-10-01", "shortLabel": "1일차", "title": title })
}

/// Sample content of the original, as its schema reads it.
fn sample() -> Value {
    let (_, output) = golden::cases(include_str!("../../../tools/compare/golden/trip/templates.json")).remove(0);
    output["value"].clone()
}

#[tokio::test]
async fn shows_a_new_trip_with_the_kinds_of_its_language() {
    let site = Site::start("create").await;
    let mut new = new_trip();
    new["locale"] = "ja".into();
    let id = text(&site.send(Person::Owner, Method::POST, "/trips", &new).await.data()["id"]);
    let trip = site.detail(&id).await;
    let mut names: Vec<_> = trip.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort_unstable();
    let mut expected = [
        "id",
        "ownerId",
        "title",
        "eyebrow",
        "destination",
        "departureAirportCode",
        "startDate",
        "endDate",
        "customNights",
        "customDays",
        "periodNote",
        "disclaimer",
        "verifiedOn",
        "bufferPolicy",
        "bookingNote",
        "footerNote",
        "sidebarNote",
        "shareSlug",
        "isPublic",
        "likeCount",
        "revision",
        "createdAt",
        "updatedAt",
        "owner",
        "destinations",
        "flights",
        "lodgings",
        "sidebarLinks",
        "scheduleKinds",
        "days",
        "bookings",
        "infoSections",
        "viewerRole",
    ];
    expected.sort_unstable();
    assert_eq!(names, expected);
    assert_eq!(
        (&trip["title"], &trip["startDate"], &trip["revision"]),
        (&json!("오사카"), &json!("2026-10-01"), &json!(0))
    );
    assert_eq!(
        trip["owner"],
        json!({ "id": "compare-user-admin", "name": "주인", "username": "owner", "image": null })
    );
    assert_eq!(trip["viewerRole"], "owner");
    assert_eq!(each(&trip["scheduleKinds"], "label"), json!(["予定", "確定時刻", "予約目標"]));
    let place = &trip["destinations"][0];
    assert_eq!(
        (&place["tripId"], &place["sortOrder"], &place["city"]),
        (&json!(id), &json!(0), &json!("오사카"))
    );
    assert_eq!(place["createdAt"].as_str().unwrap().len(), "2026-01-01T00:00:00.000Z".len());

    let summary = &site.get(Person::Owner, "/trips").await.data()[0];
    assert_eq!(
        (&summary["role"], &summary["isFavorite"], &summary["dayCount"], &summary["isPublic"]),
        (&json!("owner"), &json!(false), &json!(0), &json!(false))
    );
    assert_eq!(
        summary["destinations"],
        json!([{ "countryCode": "JP", "city": "오사카" }, { "countryCode": "KR", "city": null }])
    );
    assert_eq!(site.get(Person::Newcomer, "/trips").await.data(), json!([]));
    let mut without_places = new_trip();
    without_places["destinations"] = json!([]);
    let refused = site.send(Person::Owner, Method::POST, "/trips", &without_places).await;
    assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "validation.tripDestinationsMin"));
    site.stop().await;
}

#[tokio::test]
async fn keeps_rows_and_their_order_when_they_are_saved_again() {
    let site = Site::start("content").await;
    let id = site.create(Person::Owner).await;
    let other = site.create(Person::Owner).await;
    let flight = |label: &str| json!({ "direction": "outbound", "label": label, "departCode": "ICN", "departTime": "9", "arriveCode": "KIX", "arriveTime": "11" });
    let link = |label: &str| json!({ "label": label, "url": "https://example.test/a" });
    let mut revision = 0;
    for (part, field, rows, list_name) in [
        ("flights", "flights", [flight("A"), flight("B")], None),
        ("lodgings", "lodgings", [json!({ "name": "A" }), json!({ "name": "B" })], None),
        ("sidebar", "sidebarLinks", [link("A"), link("B")], Some("links")),
        ("bookings", "bookings", [json!({ "title": "A" }), json!({ "title": "B" })], None),
        (
            "info-sections",
            "infoSections",
            [json!({ "title": "A" }), json!({ "title": "B" })],
            None,
        ),
    ] {
        let path = format!("/trips/{id}/{part}");
        let body = |rows: Value| list_name.map_or(rows.clone(), |name| json!({ name: rows }));
        let first = site.put(Person::Owner, &path, body(json!(rows))).await.data();
        let ids = list(&first["ids"]);
        assert_eq!(ids.len(), 2, "{part}");

        // Rows of another trip are not changed. Their identifiers count as new.
        let foreign = site
            .put(Person::Owner, &format!("/trips/{other}/{part}"), body(json!(rows)))
            .await
            .data();
        let with_id = |row: &Value, id: &Value| {
            let mut row = row.clone();
            row["id"] = id.clone();
            row
        };
        let changed = json!([
            with_id(&rows[1], &ids[1]),
            with_id(&rows[0], &ids[0]),
            with_id(&rows[0], &foreign["ids"][0])
        ]);
        let second = site.put(Person::Owner, &path, body(changed)).await.data();
        assert_eq!([&second["ids"][0], &second["ids"][1]], [&ids[1], &ids[0]], "{part}");
        assert_ne!(second["ids"][2], foreign["ids"][0], "{part}");

        revision += 2;
        let trip = site.detail(&id).await;
        assert_eq!(trip["revision"], revision, "{part}");
        assert_eq!(trip["updatedAt"], second["updatedAt"], "{part}");
        assert_eq!(each(&trip[field], "id"), second["ids"], "{part}");
        assert_eq!(each(&trip[field], "sortOrder"), json!([0, 1, 2]), "{part}");
        assert_eq!(each(&site.detail(&other).await[field], "id"), foreign["ids"], "{part}");
        let last = site
            .put(Person::Owner, &path, body(json!([with_id(&rows[0], &ids[0])])))
            .await
            .data();
        assert_eq!(last["ids"], json!([ids[0]]), "{part}");
        revision += 1;
    }

    let mut basics = new_trip();
    basics["title"] = "교토".into();
    basics["customNights"] = 6.0.into();
    basics["customDays"] = 7.into();
    basics["destinations"] = json!([{ "countryCode": "KR", "id": site.detail(&id).await["destinations"][1]["id"] }]);
    let saved = site.put(Person::Owner, &format!("/trips/{id}/basics"), basics.clone()).await.data();
    let trip = site.detail(&id).await;
    assert_eq!(
        (&trip["title"], &trip["customNights"], &trip["customDays"]),
        (&json!("교토"), &json!(6), &json!(7))
    );
    assert_eq!(each(&trip["destinations"], "id"), saved["ids"]);
    assert_eq!(saved["ids"], json!([basics["destinations"][0]["id"]]));
    site.stop().await;
}

#[tokio::test]
async fn names_what_is_below_bookings_and_sections() {
    let site = Site::start("below").await;
    let id = site.create(Person::Owner).await;
    for (part, field, below, ids_below, rows) in [
        (
            "bookings",
            "bookings",
            "attachments",
            "attachmentIds",
            json!([{ "url": "https://example.test/a" }, { "url": "https://example.test/b" }]),
        ),
        (
            "info-sections",
            "infoSections",
            "blocks",
            "blockIds",
            json!([{ "text": "a" }, { "text": "b" }]),
        ),
    ] {
        let path = format!("/trips/{id}/{part}");
        let first = site
            .put(Person::Owner, &path, json!([{ "title": "A" }, { "title": "B", below: rows }]))
            .await
            .data();
        assert_eq!(
            list(&first[ids_below]).iter().map(|ids| list(ids).len()).collect::<Vec<_>>(),
            [0, 2]
        );
        let rows: Vec<_> = list(&rows)
            .into_iter()
            .zip(list(&first[ids_below][1]))
            .map(|(mut row, id)| {
                row["id"] = id;
                row
            })
            .collect();
        let again = json!([{ "title": "A", "id": first["ids"][0] }, { "title": "B2", "id": first["ids"][1], below: rows }]);
        let second = site.put(Person::Owner, &path, again).await.data();
        assert_eq!((&second["ids"], &second[ids_below]), (&first["ids"], &first[ids_below]), "{part}");
        let trip = site.detail(&id).await;
        assert_eq!(each(&trip[field], "title"), json!(["A", "B2"]));
        assert_eq!(each(&trip[field][1][below], "id"), first[ids_below][1]);
    }
    let attachment = &site.detail(&id).await["bookings"][1]["attachments"][0];
    let names: Vec<_> = attachment.as_object().unwrap().keys().collect();
    assert_eq!(
        names,
        ["id", "bookingId", "sortOrder", "kind", "url", "label", "uploadId", "createdBy"]
    );
    site.stop().await;
}

#[tokio::test]
async fn only_attaches_uploads_of_the_visitor_or_the_trip() {
    let site = Site::start("uploads").await;
    let id = site.create_shared().await;
    let uploads = ["11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222"];
    for (upload, owner) in [(uploads[0], Person::Owner), (uploads[1], Person::Stranger)] {
        let sql = format!(
            "INSERT INTO trip_upload (id, owner_id, kind, `key`, url, mime, size) VALUES ('{upload}', '{}', 'booking', 'key', 'https://example.test/a', 'image/png', 1)",
            owner.id()
        );
        site.run(&sql).await;
    }
    let path = format!("/trips/{id}/bookings");
    let booking = |upload: &str| json!([{ "title": "A", "attachments": [{ "url": "https://example.test/a", "uploadId": upload }] }]);
    for (person, upload) in [(Person::Owner, uploads[1]), (Person::Editor, uploads[0]), (Person::Owner, UNKNOWN)] {
        let refused = site.put(person, &path, booking(upload)).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "error.uploadNotFound"), "{person:?}");
    }
    assert_eq!(site.detail(&id).await["revision"], 0);
    site.put(Person::Owner, &path, booking(uploads[0])).await.data();
    // The editor sends back what the owner has attached before.
    site.put(Person::Editor, &path, booking(uploads[0])).await.data();
    assert_eq!(site.detail(&id).await["bookings"][0]["attachments"][0]["uploadId"], uploads[0]);
    site.stop().await;
}

#[tokio::test]
async fn saves_days_with_everything_on_them() {
    let site = Site::start("days").await;
    let id = site.create(Person::Owner).await;
    let other = site.create(Person::Owner).await;
    let kind = site.detail(&id).await["scheduleKinds"][0]["id"].clone();
    let foreign_kind = site.detail(&other).await["scheduleKinds"][0]["id"].clone();
    let days = format!("/trips/{id}/days");
    let mut full = day("도착");
    full["facts"] = json!([{ "label": "날씨", "value": "맑음" }]);
    full["routes"] = json!([{ "origin": "a", "destination": "b", "minutes": 10.0 }]);
    full["scheduleItems"] = json!([{ "timeLabel": "9", "title": "B", "kindId": kind }, { "timeLabel": "8", "title": "A", "kindId": kind }]);
    full["notes"] = json!([{ "leading": "참고" }]);
    let saved = site.put(Person::Owner, &days, full.clone()).await.data();
    let stored = &site.detail(&id).await["days"][0];
    assert_eq!(
        (&stored["id"], &stored["dayIndex"], &stored["tripId"]),
        (&saved["id"], &json!(0), &json!(id))
    );
    for below in ["facts", "routes", "scheduleItems", "notes"] {
        assert_eq!(each(&stored[below], "id"), each(&saved[below], "id"), "{below}");
        assert_eq!(stored[below][0]["dayId"], saved["id"], "{below}");
    }
    assert_eq!(each(&stored["scheduleItems"], "title"), json!(["B", "A"]));

    full["scheduleItems"][0]["kindId"] = foreign_kind;
    let refused = site.put(Person::Owner, &days, full).await;
    assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "error.kindNotInTrip"));

    // Days that are not known are new, and come last.
    let second = site.put(Person::Owner, &days, day("둘째")).await.data();
    let mut third = day("셋째");
    third["id"] = UNKNOWN.into();
    let third = site.put(Person::Owner, &days, third).await.data();
    assert_ne!(third["id"], UNKNOWN);
    let ids = [&saved["id"], &second["id"], &third["id"]];
    let trip = site.detail(&id).await;
    assert_eq!(each(&trip["days"], "id"), json!(ids));
    assert_eq!(trip["revision"], 3);

    let order = format!("/trips/{id}/day-order");
    for wrong in [
        json!([ids[0], ids[1], ids[1]]),
        json!([ids[0], ids[1], ids[2], ids[0]]),
        json!([ids[0], ids[1]]),
    ] {
        let refused = site.put(Person::Owner, &order, json!({ "dayIds": wrong })).await;
        assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "error.dayOrderInvalid"));
    }
    let moved = json!([ids[2], ids[0], UNKNOWN, ids[1]]);
    assert_eq!(
        site.put(Person::Owner, &order, json!({ "dayIds": moved })).await.data(),
        json!({ "id": id })
    );
    let trip = site.detail(&id).await;
    assert_eq!(each(&trip["days"], "id"), json!([ids[2], ids[0], ids[1]]));
    assert_eq!(each(&trip["days"], "dayIndex"), json!([0, 1, 2]));

    let first = text(ids[2]);
    assert_eq!(
        site.delete(Person::Owner, &format!("{days}/{first}")).await.data(),
        json!({ "id": first })
    );
    assert_eq!(
        site.delete(Person::Owner, &format!("{days}/{first}")).await.data(),
        json!({ "id": first })
    );
    let trip = site.detail(&id).await;
    assert_eq!((each(&trip["days"], "dayIndex"), &trip["revision"]), (json!([1, 2]), &json!(6)));
    site.stop().await;
}

#[tokio::test]
async fn replaces_removed_kinds() {
    let site = Site::start("kinds").await;
    let id = site.create(Person::Owner).await;
    let kinds = site.detail(&id).await["scheduleKinds"].clone();
    let ids = each(&kinds, "id");
    let kind = |index: usize| {
        let kind = &kinds[index];
        json!({ "id": kind["id"], "key": kind["key"], "label": kind["label"], "legendLabel": kind["legendLabel"] })
    };
    let mut used = day("도착");
    used["scheduleItems"] =
        json!([{ "timeLabel": "8", "title": "A", "kindId": ids[0] }, { "timeLabel": "9", "title": "B", "kindId": ids[1] }]);
    site.put(Person::Owner, &format!("/trips/{id}/days"), used).await.data();

    let path = format!("/trips/{id}/schedule-kinds");
    let (a, b, c) = (text(&ids[0]), text(&ids[1]), text(&ids[2]));
    for replacements in [json!({}), json!({ &a: b, &b: a }), json!({ &a: b }), json!({ &a: UNKNOWN, &b: c })] {
        let refused = site
            .put(Person::Owner, &path, json!({ "kinds": [kind(2)], "replacements": replacements }))
            .await;
        assert_eq!(
            refused.failure(),
            (400, "VALIDATION_ERROR", "error.replacementKindRequired"),
            "{replacements}"
        );
    }
    assert_eq!(list(&site.detail(&id).await["scheduleKinds"]).len(), 3);
    // Kinds that nothing uses need no replacement.
    let saved = site.put(Person::Owner, &path, json!({ "kinds": [kind(1), kind(0)] })).await.data();
    assert_eq!(saved["ids"], json!([b, a]));
    let added = json!({ "key": "new", "label": "새", "legendLabel": "새" });
    let saved = site
        .put(Person::Owner, &path, json!({ "kinds": [added] , "replacements": {} }))
        .await;
    assert_eq!(saved.failure().2, "error.replacementKindRequired");
    let saved = site
        .put(Person::Owner, &path, json!({ "kinds": [kind(1)], "replacements": { &a: b } }))
        .await
        .data();
    assert_eq!(saved["ids"], json!([b]));
    assert_eq!(each(&site.detail(&id).await["days"][0]["scheduleItems"], "kindId"), json!([b, b]));
    site.stop().await;
}

#[tokio::test]
async fn takes_the_content_of_a_trip_elsewhere_and_back() {
    let site = Site::start("template").await;
    let sample = sample();
    let created = site.send(Person::Owner, Method::POST, "/trips/from-template", &sample).await.data();
    let id = text(&created["id"]);
    let template = format!("/trips/{id}/template");
    assert_eq!(site.get(Person::Owner, &template).await.data(), sample);
    let summary = &site.get(Person::Owner, "/trips").await.data()[0];
    let count = |days: &Value| list(days).iter().map(|day| list(&day["scheduleItems"]).len()).sum::<usize>();
    assert_eq!(summary["dayCount"], list(&sample["days"]).len());
    assert_eq!(summary["scheduleCount"], count(&sample["days"]));
    assert_eq!(summary["bookingCount"], list(&sample["bookings"]).len());

    let mut changed = sample.clone();
    changed["title"] = "바꾼 일정".into();
    changed["bookings"] = json!([]);
    assert_eq!(
        site.put(Person::Owner, &format!("/trips/{id}/content"), changed.clone())
            .await
            .data(),
        json!({ "id": id })
    );
    assert_eq!(site.get(Person::Owner, &template).await.data(), changed);
    assert_eq!(site.detail(&id).await["revision"], 1);
    changed["days"][0]["scheduleItems"][0]["kind"] = "unknown".into();
    let refused = site.put(Person::Owner, &format!("/trips/{id}/content"), changed).await;
    assert_eq!(refused.failure(), (400, "VALIDATION_ERROR", "validation.scheduleKindReference"));

    assert_eq!(
        site.delete(Person::Owner, &format!("/trips/{id}")).await.data(),
        json!({ "id": id })
    );
    let gone = site.get(Person::Owner, &format!("/trips/{id}")).await;
    assert_eq!(gone.failure(), (404, "NOT_FOUND", "error.tripNotFound"));
    site.stop().await;
}

#[tokio::test]
async fn shares_a_trip_at_an_address_of_its_own() {
    let site = Site::start("share").await;
    let (id, other) = (site.create(Person::Owner).await, site.create(Person::Owner).await);
    let share = format!("/trips/{id}/share");
    let settings = site.put(Person::Owner, &share, json!({ "isPublic": false })).await.data();
    let slug = text(&settings["slug"]);
    let suffix = slug.strip_prefix("osaka-japan-").unwrap();
    assert!(
        suffix.len() == 8 && suffix.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()),
        "{slug}"
    );
    let shared = format!("/shared/{slug}");
    assert_eq!(
        site.get(Person::Nobody, &shared).await.failure(),
        (404, "NOT_FOUND", "error.tripNotFound")
    );

    let settings = site.put(Person::Owner, &share, json!({ "isPublic": true })).await.data();
    assert_eq!(settings, json!({ "slug": slug, "isPublic": true }));
    for summary in list(&site.get(Person::Owner, "/trips").await.data()) {
        assert_eq!(summary["isPublic"], summary["id"] == id);
    }
    let public = site.get(Person::Nobody, &shared).await.data();
    let mut trip = site.detail(&id).await;
    trip.as_object_mut().unwrap().remove("viewerRole");
    assert_eq!(public, trip);
    assert_eq!(public["revision"], 2);

    let taken = site
        .put(
            Person::Owner,
            &format!("/trips/{other}/share"),
            json!({ "isPublic": true, "slug": slug }),
        )
        .await;
    assert_eq!(taken.failure(), (400, "VALIDATION_ERROR", "error.slugTaken"));
    let named = site
        .put(Person::Owner, &share, json!({ "isPublic": true, "slug": " osaka-2026 " }))
        .await
        .data();
    assert_eq!(named["slug"], "osaka-2026");
    assert_eq!(site.get(Person::Nobody, &shared).await.status, 404);
    assert_eq!(site.get(Person::Nobody, "/shared/osaka-2026").await.status, 200);
    site.stop().await;
}

#[tokio::test]
async fn invites_people_without_telling_who_has_an_account() {
    let site = Site::start("members").await;
    let id = site.create(Person::Owner).await;
    let members = format!("/trips/{id}/members");
    let invite = async |email: &str, role: &str| {
        site.send(Person::Owner, Method::POST, &members, &json!({ "email": email, "role": role }))
            .await
    };

    // Somebody new, somebody who only uses the hub, and somebody whose email is not verified all look the same.
    for email in ["new@example.test", "operator@example.test", "other@example.test"] {
        let invited = invite(email, "viewer").await.data();
        assert_eq!(invited["kind"], "invite", "{email}");
        assert_eq!(invite(&email.to_uppercase(), "editor").await.data(), invited, "{email}");
    }
    assert_eq!(
        invite("user@example.test", "viewer").await.data(),
        json!({ "kind": "member", "userId": Person::Editor.id() })
    );
    assert_eq!(invite("admin@example.test", "viewer").await.failure().2, "error.ownerAlreadyMember");

    let listed = site.get(Person::Owner, &members).await.data();
    assert_eq!(each(&listed["members"], "role"), json!(["owner", "viewer"]));
    assert_eq!(
        listed["members"][1],
        json!({ "userId": Person::Editor.id(), "name": "편집자", "email": "user@example.test", "username": "editor", "image": null, "role": "viewer" })
    );
    assert_eq!(
        each(&listed["invites"], "email"),
        json!(["new@example.test", "operator@example.test", "other@example.test"])
    );
    assert_eq!(each(&listed["invites"], "role"), json!(["editor", "editor", "editor"]));

    let member = |person: Person| format!("{members}/{}", person.id());
    let changed = site
        .send(Person::Owner, Method::PATCH, &member(Person::Editor), &json!({ "role": "editor" }))
        .await;
    assert_eq!(changed.data(), json!({ "id": id }));
    assert_eq!(
        site.get(Person::Editor, &format!("/trips/{id}")).await.data()["viewerRole"],
        "editor"
    );
    let refused = site
        .send(Person::Owner, Method::PATCH, &member(Person::Owner), &json!({ "role": "viewer" }))
        .await;
    assert_eq!(refused.failure().2, "error.ownerRoleImmutable");
    assert_eq!(
        site.delete(Person::Owner, &member(Person::Owner)).await.failure().2,
        "error.ownerCannotRemove"
    );
    site.delete(Person::Owner, &member(Person::Editor)).await.data();
    assert_eq!(site.get(Person::Editor, &format!("/trips/{id}")).await.status, 404);
    let invitation = text(&listed["invites"][0]["id"]);
    site.delete(Person::Owner, &format!("/trips/{id}/invites/{invitation}"))
        .await
        .data();
    let listed = site.get(Person::Owner, &members).await.data();
    assert_eq!((list(&listed["members"]).len(), list(&listed["invites"]).len()), (1, 2));

    // An invitation that somebody could not accept yet does not bring back its role once they were added.
    site.run("UPDATE user SET email_verified = TRUE WHERE id = 'compare-user-other'")
        .await;
    assert_eq!(invite("other@example.test", "viewer").await.data()["kind"], "member");
    assert_eq!(list(&site.get(Person::Owner, &members).await.data()["invites"]).len(), 1);
    // Letters with and without accents are the same to the database, but not the same person.
    site.run("UPDATE user SET email = 'usér@example.test' WHERE id = 'compare-user-normal'")
        .await;
    assert_eq!(invite("user@example.test", "viewer").await.data()["kind"], "invite");
    site.stop().await;
}

#[tokio::test]
async fn lists_members_in_the_order_of_the_original() {
    let site = Site::start("member_order").await;
    let id = site.create(Person::Owner).await;
    for (names, expected) in golden::cases(include_str!("../../../tools/compare/golden/trip/name-order.json")) {
        for (index, name) in list(&names).iter().enumerate() {
            let name = name.as_str().unwrap();
            site.run(&format!(
                "INSERT INTO user (id, name, email) VALUES ('member-{index}', '{name}', 'member-{index}@example.test');
                 INSERT INTO trip_profile (user_id, name) VALUES ('member-{index}', '{name}');
                 INSERT INTO trip_member (trip_id, user_id, role) VALUES ('{id}', 'member-{index}', 'viewer');"
            ))
            .await;
        }
        let members = site.get(Person::Owner, &format!("/trips/{id}/members")).await.data();
        assert_eq!(list(&each(&members["members"], "name"))[1..], list(&expected));
    }
    site.stop().await;
}

#[tokio::test]
async fn likes_and_favorites_leave_the_trip_alone() {
    let site = Site::start("marks").await;
    let id = site.create_shared().await;
    let other = site.create(Person::Viewer).await;
    let before = site.detail(&id).await;
    let (like, favorite) = (format!("/trips/{id}/like"), format!("/trips/{id}/favorite"));
    assert_eq!(
        site.put(Person::Viewer, &like, json!({ "liked": true })).await.data(),
        json!({ "count": 1, "liked": true })
    );
    assert_eq!(
        site.put(Person::Viewer, &like, json!({ "liked": true })).await.data(),
        json!({ "count": 1, "liked": true })
    );
    assert_eq!(site.get(Person::Owner, &like).await.data(), json!({ "count": 1, "liked": false }));
    for person in [Person::Nobody, Person::Stranger] {
        assert_eq!(
            site.get(person, &like).await.failure(),
            (404, "NOT_FOUND", "error.tripNotFound"),
            "{person:?}"
        );
    }
    assert_eq!(site.put(Person::Stranger, &like, json!({ "liked": true })).await.status, 404);

    let favorites = async || each(&site.get(Person::Viewer, "/trips/favorites").await.data(), "id");
    assert_eq!(favorites().await, json!([]));
    let marked = site
        .put(Person::Viewer, &format!("/trips/{other}/favorite"), json!({ "isFavorite": true }))
        .await
        .data();
    assert_eq!(marked, json!({ "id": other, "isFavorite": true }));
    for _ in 0..2 {
        site.put(Person::Viewer, &favorite, json!({ "isFavorite": true })).await.data();
    }
    assert_eq!(favorites().await, json!([other, id]));
    site.put(Person::Viewer, &format!("/trips/{other}/favorite"), json!({ "isFavorite": false }))
        .await
        .data();
    assert_eq!(favorites().await, json!([id]));
    let after = site.detail(&id).await;
    assert_eq!(
        (&after["revision"], &after["updatedAt"]),
        (&before["revision"], &before["updatedAt"])
    );
    site.run(&format!(
        "DELETE FROM trip_member WHERE user_id = '{}' AND trip_id = '{id}'",
        Person::Viewer.id()
    ))
    .await;
    assert_eq!(favorites().await, json!([]));

    site.put(Person::Owner, &format!("/trips/{id}/share"), json!({ "isPublic": true }))
        .await
        .data();
    assert_eq!(site.put(Person::Stranger, &like, json!({ "liked": true })).await.data()["count"], 2);
    assert_eq!(site.get(Person::Nobody, &like).await.data(), json!({ "count": 2, "liked": false }));
    assert_eq!(
        site.put(Person::Viewer, &like, json!({ "liked": false })).await.data(),
        json!({ "count": 1, "liked": false })
    );
    site.stop().await;
}

#[tokio::test]
async fn keeps_checks_and_notes_to_whoever_made_them() {
    let site = Site::start("user_state").await;
    let id = site.create_shared().await;
    let other = site.create(Person::Viewer).await;
    let kind = site.detail(&id).await["scheduleKinds"][0]["id"].clone();
    let mut content = day("도착");
    content["scheduleItems"] = json!([{ "timeLabel": "8", "title": "A", "kindId": kind }]);
    let saved = site.put(Person::Owner, &format!("/trips/{id}/days"), content).await.data();
    let bookings = site
        .put(Person::Owner, &format!("/trips/{id}/bookings"), json!([{ "title": "A" }]))
        .await
        .data();
    let (day_id, item, booking) = (
        text(&saved["id"]),
        text(&saved["scheduleItems"][0]["id"]),
        text(&bookings["ids"][0]),
    );
    let paths = |trip: &str| {
        [
            (
                format!("/trips/{trip}/schedule-items/{item}/check"),
                json!({ "checked": true }),
                json!({ "id": item, "checked": true }),
            ),
            (
                format!("/trips/{trip}/bookings/{booking}/check"),
                json!({ "checked": true }),
                json!({ "id": booking, "checked": true }),
            ),
            (
                format!("/trips/{trip}/days/{day_id}/memo"),
                json!({ "content": " 메모 " }),
                json!({ "id": day_id, "content": " 메모 " }),
            ),
        ]
    };
    for (path, body, expected) in paths(&id) {
        for _ in 0..2 {
            assert_eq!(site.put(Person::Viewer, &path, body.clone()).await.data(), expected, "{path}");
        }
    }
    // They belong to a trip, and cannot be reached through another one.
    for (path, body, _) in paths(&other) {
        assert_eq!(
            site.put(Person::Viewer, &path, body).await.failure(),
            (404, "NOT_FOUND", "error.itemNotFound"),
            "{path}"
        );
    }
    let state = format!("/trips/{id}/user-state");
    let empty = json!({ "scheduleCheckedIds": [], "bookingCheckedIds": [], "memos": {} });
    let filled = json!({ "scheduleCheckedIds": [item], "bookingCheckedIds": [booking], "memos": { &day_id: " 메모 " } });
    assert_eq!(site.get(Person::Viewer, &state).await.data(), filled);
    assert_eq!(site.get(Person::Owner, &state).await.data(), empty);
    assert_eq!(site.detail(&id).await["revision"], 2);

    let checks = format!("/trips/{id}/days/{day_id}/checks");
    assert_eq!(site.delete(Person::Viewer, &checks).await.data(), json!({ "id": day_id }));
    site.put(
        Person::Viewer,
        &format!("/trips/{id}/bookings/{booking}/check"),
        json!({ "checked": false }),
    )
    .await
    .data();
    let left = site.get(Person::Viewer, &state).await.data();
    assert_eq!((&left["scheduleCheckedIds"], &left["bookingCheckedIds"]), (&json!([]), &json!([])));
    let long = site
        .put(
            Person::Viewer,
            &format!("/trips/{id}/days/{day_id}/memo"),
            json!({ "content": "a".repeat(4001) }),
        )
        .await;
    assert_eq!(long.failure(), (400, "VALIDATION_ERROR", "error.invalidInput"));
    site.stop().await;
}

#[tokio::test]
async fn checks_who_may_do_what_before_it_looks_at_the_input() {
    let site = Site::start("permissions").await;
    let id = site.create_shared().await;
    let unauthorized = (401, "UNAUTHORIZED", "error.unauthorized");
    let not_found = (404, "NOT_FOUND", "error.tripNotFound");
    let forbidden = (403, "FORBIDDEN", "error.forbidden");
    for (index, (method, path)) in WRITES.into_iter().enumerate() {
        let (path, name) = (
            format!("/trips/{id}{}", path.replace("{unknown}", UNKNOWN)),
            format!("{method} {path}"),
        );
        // The body is never fine, which nobody hears who may not send it.
        let send = async |person| site.reply_to_nonsense(person, method.clone(), &path).await;
        assert_eq!(send(Person::Nobody).await.failure(), unauthorized, "{name}");
        assert_eq!(
            send(Person::Newcomer).await.failure(),
            (403, "PROFILE_REQUIRED", "error.forbidden"),
            "{name}"
        );
        // Likes read what is wanted first, as in the original.
        if !path.ends_with("/like") {
            assert_eq!(send(Person::Stranger).await.failure(), not_found, "{name}");
        }
        let (viewer, editor) = (send(Person::Viewer).await, send(Person::Editor).await);
        match index {
            0..11 => assert_eq!(viewer.failure(), forbidden, "{name}"),
            11..17 => assert_ne!(viewer.status, 403, "{name}"),
            _ => assert_eq!((viewer.failure(), editor.failure()), (forbidden, forbidden), "{name}"),
        }
        if index < 17 {
            assert_ne!(editor.status, 403, "{name}");
        }
        let wrong = path.replacen(&id, "1", 1);
        assert_eq!(
            site.reply_to_nonsense(Person::Owner, method, &wrong).await.failure().0,
            400,
            "{name}"
        );
    }
    for (path, viewer) in [("", 200), ("/template", 200), ("/user-state", 200), ("/members", 403)] {
        let path = format!("/trips/{id}{path}");
        assert_eq!(site.get(Person::Nobody, &path).await.failure(), unauthorized, "{path}");
        for person in [Person::Newcomer, Person::Stranger] {
            assert_eq!(site.get(person, &path).await.failure(), not_found, "{path}");
        }
        assert_eq!(site.get(Person::Viewer, &path).await.status, viewer, "{path}");
    }
    for path in ["/trips", "/trips/from-template"] {
        assert_eq!(
            site.send(Person::Nobody, Method::POST, path, &new_trip()).await.failure(),
            unauthorized
        );
        assert_eq!(
            site.send(Person::Newcomer, Method::POST, path, &new_trip()).await.failure().1,
            "PROFILE_REQUIRED"
        );
    }
    for path in ["/trips", "/trips/favorites"] {
        assert_eq!(site.get(Person::Nobody, path).await.failure(), unauthorized);
    }
    assert_eq!(site.delete(Person::Editor, &format!("/trips/{id}")).await.failure(), forbidden);
    // Whoever manages the hub has no business in the trips of others.
    let private = site.create(Person::Viewer).await;
    assert_eq!(site.get(Person::Owner, &format!("/trips/{private}")).await.failure(), not_found);
    assert_eq!(site.get(Person::Owner, "/trips/1").await.failure(), not_found);
    assert_eq!(
        site.get(Person::Owner, "/nothing").await.failure(),
        (404, "NOT_FOUND", "error.notFound")
    );
    assert_eq!(site.delete(Person::Owner, "/trips").await.failure().0, 405);
    site.stop().await;
}

impl Site {
    async fn reply_to_nonsense(&self, person: Person, method: Method, path: &str) -> Reply {
        let request = self.request(person, method, path).header("content-type", "application/json");
        Self::reply(request.body("nonsense")).await
    }
}

#[tokio::test]
async fn refuses_other_sites_bans_and_borrowed_sessions() {
    let site = Site::start("visitors").await;
    let id = site.create_shared().await;
    let forbidden = (403, "FORBIDDEN", "error.forbidden");
    let elsewhere = (403, "ORIGIN_NOT_ALLOWED", "ORIGIN_NOT_ALLOWED");
    let path = format!("/trips/{id}/flights");
    let save = |person: Person| site.request(person, Method::PUT, &path);
    for origin in ["https://evil.gumyo.net", "null", "http://trip.gumyo.net"] {
        let mut request = save(Person::Owner).json(&json!([])).build().unwrap();
        request.headers_mut().insert("origin", origin.parse().unwrap());
        let response = site.client.execute(request).await.unwrap();
        assert_eq!(response.status(), 403, "{origin}");
        let body = response.json().await.unwrap();
        assert_eq!(Reply { status: 403, body }.failure(), elsewhere, "{origin}");
    }
    // The server of the site passes on what its visitors do, and names no origin.
    let mut request = save(Person::Owner).json(&json!([])).build().unwrap();
    request.headers_mut().remove("origin");
    assert_eq!(site.client.execute(request).await.unwrap().status(), 200);
    let malformed = Site::reply(save(Person::Owner).header("content-type", "application/json").body("{")).await;
    assert_eq!(malformed.failure(), (400, "MALFORMED_JSON", "error.invalidJson"));

    // An administrator who looks at the site as the editor may only look.
    let cookies = site.borrow(Person::Editor).await;
    let send = |method: Method, path: &str| site.request(Person::Nobody, method, path).header(COOKIE, &cookies);
    assert_eq!(Site::reply(send(Method::PUT, &path).json(&json!([]))).await.failure(), forbidden);
    let looked = Site::reply(send(Method::GET, &format!("/trips/{id}"))).await.data();
    assert_eq!(looked["viewerRole"], "editor");
    site.put(Person::Editor, &path, json!([])).await.data();

    let ban = |ends: &str| format!("UPDATE trip_profile SET banned = TRUE, ban_expires = {ends} WHERE user_id = 'compare-user-normal'");
    site.run(&ban("NULL")).await;
    assert_eq!(site.get(Person::Editor, "/trips").await.status, 401);
    assert_eq!(site.put(Person::Editor, &path, json!([])).await.status, 401);
    let elsewhere = site.server.get(crate::testing::Actor::User, "/api/auth/get-session").await;
    assert_eq!(elsewhere.body["user"]["id"], Person::Editor.id());
    site.run(&ban("'2026-01-01'")).await;
    site.put(Person::Editor, &path, json!([])).await.data();
    site.stop().await;
}

/// For the database, identifiers in capitals are the same. What was saved with them is stored that way and still has to be found.
#[tokio::test]
async fn finds_what_was_saved_with_identifiers_in_capitals() {
    let site = Site::start("capitals").await;
    let id = site.create(Person::Owner).await;
    let trip = format!("/trips/{}", id.to_uppercase());
    let mut basics = new_trip();
    basics["destinations"] = json!([{ "countryCode": "KR" }]);
    site.put(Person::Owner, &format!("{trip}/basics"), basics).await.data();
    let flight =
        json!({ "direction": "outbound", "label": "A", "departCode": "ICN", "departTime": "9", "arriveCode": "KIX", "arriveTime": "11" });
    site.put(Person::Owner, &format!("{trip}/flights"), json!([flight])).await.data();
    site.put(Person::Owner, &format!("{trip}/share"), json!({ "isPublic": true }))
        .await
        .data();
    let routes = json!([
        [{ "countryCode": "KR", "city": null }],
        [{ "direction": "outbound", "departCode": "ICN", "arriveCode": "KIX" }],
    ]);
    let summary = &site.get(Person::Owner, "/trips").await.data()[0];
    assert_eq!(json!([summary["destinations"], summary["flights"]]), routes);
    let card = &site.get(Person::Nobody, "/explore").await.data()["items"][0];
    assert_eq!(json!([card["destinations"], card["flights"]]), routes);

    let kind = site.detail(&id).await["scheduleKinds"][0]["id"].clone();
    let mut changed = day("도착");
    let saved = site.put(Person::Owner, &format!("{trip}/days"), changed.clone()).await.data();
    changed["id"] = text(&saved["id"]).to_uppercase().into();
    changed["facts"] = json!([{ "label": "날씨", "value": "맑음" }]);
    changed["routes"] = json!([{ "origin": "a", "destination": "b", "minutes": 10 }]);
    changed["scheduleItems"] = json!([{ "timeLabel": "9", "title": "A", "kindId": kind }]);
    changed["notes"] = json!([{ "leading": "참고" }]);
    let saved = site.put(Person::Owner, &format!("{trip}/days"), changed).await.data();
    let bookings = json!([{ "title": "A", "attachments": [{ "url": "https://example.test/a" }] }]);
    site.put(Person::Owner, &format!("{trip}/bookings"), bookings).await.data();
    let sections = json!([{ "title": "A", "blocks": [{ "text": "a" }] }]);
    site.put(Person::Owner, &format!("{trip}/info-sections"), sections).await.data();
    for path in [format!("/trips/{id}"), trip] {
        let shown = site.get(Person::Owner, &path).await.data();
        assert_eq!(list(&shown["days"]).len(), 1, "{path}");
        for below in ["facts", "routes", "scheduleItems", "notes"] {
            assert_eq!(list(&saved[below]).len(), 1, "{below}");
            assert_eq!(each(&shown["days"][0][below], "id"), each(&saved[below], "id"), "{path} {below}");
        }
        let counts = [&shown["bookings"][0]["attachments"], &shown["infoSections"][0]["blocks"]].map(|rows| list(rows).len());
        assert_eq!(counts, [1, 1], "{path}");
    }
    site.stop().await;
}

#[tokio::test]
async fn shows_public_trips_in_pages() {
    let site = Site::start("explore").await;
    let id = site.create(Person::Owner).await;
    assert_eq!(
        site.get(Person::Nobody, "/explore").await.data(),
        json!({ "items": [], "page": 1, "pageSize": 20, "total": 0, "pageCount": 1 })
    );
    site.put(
        Person::Owner,
        &format!("/trips/{id}/share"),
        json!({ "isPublic": true, "slug": "first" }),
    )
    .await
    .data();
    for index in 0..20 {
        site.run(&format!(
            "INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date, is_public, share_slug, like_count, updated_at)
             VALUES ('trip-{index}', '{}', 'a', 'b', '2026-10-0{}', '2026-10-09', TRUE, 'slug-{index}', {index}, '2026-01-01')",
            Person::Editor.id(),
            index % 9 + 1
        ))
        .await;
    }
    site.run("UPDATE trip_trip SET is_public = FALSE WHERE id = 'trip-0'; UPDATE trip_trip SET share_slug = NULL WHERE id = 'trip-1'")
        .await;
    let page = site.get(Person::Nobody, "/explore").await.data();
    assert_eq!(
        (&page["total"], &page["pageCount"], list(&page["items"]).len()),
        (&json!(19), &json!(1), 19)
    );
    let card = &page["items"][0];
    let names: Vec<_> = card.as_object().unwrap().keys().collect();
    let expected = [
        "id",
        "title",
        "eyebrow",
        "destination",
        "startDate",
        "endDate",
        "customNights",
        "customDays",
        "periodNote",
        "shareSlug",
        "likeCount",
        "destinations",
        "flights",
        "owner",
        "updatedAt",
    ];
    assert_eq!(names, expected);
    assert_eq!((&card["shareSlug"], &card["owner"]["username"]), (&json!("first"), &json!("owner")));
    let popular = site.get(Person::Nobody, "/explore?sort=popular&page=7").await.data();
    assert_eq!((&popular["items"][0]["id"], &popular["page"]), (&json!("trip-19"), &json!(1)));
    // The latest trip comes first, which has to stay the same however long this takes.
    let more = "INSERT INTO trip_trip (id, owner_id, title, destination, start_date, end_date, is_public, share_slug, updated_at)
                SELECT CONCAT('more-', LEFT(id, 30)), owner_id, title, destination, start_date, end_date, TRUE, CONCAT('more-', id), '2026-01-01'
                FROM trip_trip";
    site.run(more).await;
    let last = site.get(Person::Nobody, "/explore?sort=unknown&page=99").await.data();
    assert_eq!(
        (&last["page"], &last["pageCount"], list(&last["items"]).len()),
        (&json!(2), &json!(2), 20)
    );
    // What is named twice counts as missing, as on the site.
    for (query, page, first) in [
        ("page=2&page=2", 1, "first"),
        ("sort=popular&sort=popular", 1, "first"),
        ("page=2&sort=popular&page=3", 1, "slug-19"),
        ("page=%ff&other=1&other=2", 1, "first"),
        ("%70age=2&sort=x", 2, ""),
    ] {
        let shown = site.get(Person::Nobody, &format!("/explore?{query}")).await.data();
        assert_eq!(shown["page"], page, "{query}");
        assert!(
            first.is_empty() || shown["items"][0]["shareSlug"] == first,
            "{query}: {}",
            shown["items"][0]
        );
    }
    let trip: crate::trip::Trip = axum::extract::FromRef::from_ref(&site.server.state);
    let home = trip.home(Some(Person::Owner.id()), "2026-10-01".parse().unwrap()).await;
    let home = json!(home.unwrap());
    for (part, start, end) in [("thisWeek", "2026-09-28", "2026-10-04"), ("thisMonth", "2026-10-01", "2026-10-31")] {
        let dates = each(&home[part], "startDate");
        assert_eq!(list(&dates).len(), 6, "{part}");
        assert!(
            list(&dates).iter().all(|date| (start..=end).contains(&date.as_str().unwrap())),
            "{part}: {dates}"
        );
        assert!(list(&dates).is_sorted_by_key(|date| date.as_str().unwrap()), "{part}: {dates}");
    }
    assert_eq!((list(&home["recent"]).len(), &home["popular"][0]["id"]), (6, &json!("trip-19")));
    site.stop().await;
}

#[tokio::test]
async fn saves_at_the_same_time_wait_for_each_other() {
    const SAVES: usize = 8;
    let site = Site::start("concurrent").await;
    let id = site.create_shared().await;
    let template = |number: usize| {
        let mut template = new_trip();
        let number = number.to_string();
        template["title"] = json!(number);
        template["destinations"] = json!([{ "countryCode": "JP", "city": number }]);
        template["days"] =
            json!([{ "date": "2026-10-01", "shortLabel": number, "title": "a", "scheduleItems": [{ "timeLabel": "9", "title": number }] }]);
        template
    };
    site.put(Person::Owner, &format!("/trips/{id}/content"), template(0)).await.data();
    let write = async {
        for round in 0..SAVES {
            let path = format!("/trips/{id}/content");
            let (first, second) = join!(
                site.put(Person::Owner, &path, template(round)),
                site.put(Person::Editor, &path, template(round + 100))
            );
            assert_eq!((first.status, second.status), (200, 200), "{} {}", first.body, second.body);
        }
    };
    let read = async {
        for _ in 0..SAVES * 4 {
            let trip = site.detail(&id).await;
            let title = &trip["title"];
            let below = [
                &trip["destinations"][0]["city"],
                &trip["days"][0]["shortLabel"],
                &trip["days"][0]["scheduleItems"][0]["title"],
            ];
            assert_eq!(below, [title; 3], "the parts are from different saves");
        }
    };
    join!(write, read);
    let trip = site.detail(&id).await;
    assert_eq!(trip["revision"], 1 + 2 * SAVES);
    assert_eq!((list(&trip["days"]).len(), list(&trip["scheduleKinds"]).len()), (1, 3));
    site.stop().await;
}
