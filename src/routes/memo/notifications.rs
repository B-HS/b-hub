//! What happens at its time, what the user has to know of, and the devices that tell them.

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{delete, get, post, put},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::limit;
use crate::{
    AppState,
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{
        DeviceList, DeviceState, Memo, NotificationList, NotificationQuery, NotificationSelection, Schedule, TemplateRecurrence, Trial,
    },
    response::Success,
    time::Timestamp,
};

pub fn router(state: &AppState) -> Router<AppState> {
    let limited = Router::new()
        .route("/pages/{id}/recurrence", put(repeat).delete(stop_repeating))
        .route("/schedules/{id}/complete", post(complete))
        .route("/schedules/{id}/snooze", post(snooze))
        .route("/devices/{id}", put(note_device))
        .route("/devices/{id}/test", post(try_device))
        .route_layer(from_fn_with_state(state.clone(), limit));
    Router::new()
        .route("/schedules", get(schedules))
        .route("/notifications", get(list))
        .route("/notifications/read", post(read))
        .route("/notifications/archive", post(archive))
        .route("/devices", get(devices))
        .route("/devices/{id}", delete(forget_device))
        .merge(limited)
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ScheduleQuery {
    until: Option<Timestamp>,
}

#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct Snooze {
    until: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unread {
    unread_count: i64,
}

pub async fn schedules(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<ScheduleQuery>,
) -> Result<Success<Vec<Schedule>>> {
    memo.schedules(&user.id, query.until).await.map(Success)
}

pub async fn complete(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Schedule>> {
    memo.complete(&user.id, id).await.map(Success)
}

pub async fn snooze(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(Snooze { until }): ValidJson<Snooze>,
) -> Result<Success<Schedule>> {
    memo.snooze(&user.id, id, until).await.map(Success)
}

pub async fn repeat(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(page_id): Id<Uuid>,
    ValidJson(wanted): ValidJson<TemplateRecurrence>,
) -> Result<Success<Option<Schedule>>> {
    memo.repeat_template(&user.id, page_id, Some(wanted)).await.map(Success)
}

pub async fn stop_repeating(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(page_id): Id<Uuid>) -> Result<StatusCode> {
    memo.repeat_template(&user.id, page_id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidQuery(query): ValidQuery<NotificationQuery>,
) -> Result<Success<NotificationList>> {
    memo.notifications(&user.id, &query).await.map(Success)
}

pub async fn read(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(selection): ValidJson<NotificationSelection>,
) -> Result<Success<Unread>> {
    let unread_count = memo.read_notifications(&user.id, &selection).await?;
    Ok(Success(Unread { unread_count }))
}

pub async fn archive(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(selection): ValidJson<NotificationSelection>,
) -> Result<Success<Unread>> {
    let unread_count = memo.archive_notifications(&user.id, &selection).await?;
    Ok(Success(Unread { unread_count }))
}

pub async fn devices(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<DeviceList>> {
    memo.devices(&user.id).await.map(Success)
}

pub async fn note_device(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(device): ValidJson<DeviceState>,
) -> Result<StatusCode> {
    memo.note_device(&user.id, id, device).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn forget_device(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.forget_device(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn try_device(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Trial>> {
    memo.try_device(&user.id, id).await.map(Success)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::http::Method;
    use base64::{Engine, prelude::BASE64_STANDARD};
    use chrono::TimeDelta;
    use serde_json::{Value, json};
    use tokio::time::sleep;
    use yrs::{Any, Doc, ReadTxn, StateVector, Transact, WriteTxn, Xml, XmlElementPrelim, XmlFragment, XmlTextPrelim};

    use crate::{
        apple::new_apple_key,
        routes::memo::{
            databases::tests::{add, change, create_database, name},
            tests::{create, id, post, read, refusal, refused, send, start},
            webhooks::tests::Receiver,
        },
        testing::{Actor, TestServer},
        time::Timestamp,
    };

    fn from_now(minutes: i64) -> String {
        (Timestamp::now() + TimeDelta::minutes(minutes)).to_string()
    }

    /// Lets the time of everything come.
    async fn pass(server: &TestServer) {
        sqlx::query!(
            "UPDATE memo_schedule SET next_at = ? WHERE next_at IS NOT NULL",
            Timestamp::now() - TimeDelta::seconds(1)
        )
        .execute(&server.database)
        .await
        .unwrap();
        server.state.memo.ring_due().await.unwrap();
    }

    async fn set(server: &TestServer, page: &str, property: &Value, to: Value) {
        let values = json!({ "values": { name(property): to } });
        change(server, Method::PATCH, &format!("/pages/{page}/values"), values).await;
    }

    async fn row_with_reminder(server: &TestServer, reminder: Value) -> (String, Value) {
        let (_, source) = create_database(server, "할 일").await;
        let day = add(server, &source, json!({ "name": "날", "type": "date" })).await;
        let when = json!({ "date": { "from": from_now(60), "timeZone": "Asia/Seoul", "reminder": reminder } });
        let row = create(
            server,
            json!({ "sourceId": source, "title": "병원", "values": { name(&day): when } }),
        )
        .await;
        (row, day)
    }

    #[tokio::test]
    async fn reminds_of_the_dates_of_rows() {
        let server = start("memo_reminder").await;
        let repeat = json!({ "freq": "DAILY" });
        let (row, day) = row_with_reminder(&server, json!({ "before": "PT15M", "alert": "alarm", "repeat": repeat })).await;
        let schedules = read(&server, "/schedules").await;
        let schedule = &schedules[0];
        assert_eq!((&schedule["pageId"], &schedule["propertyId"]), (&json!(row), &day["id"]));
        assert_eq!((&schedule["alert"], &schedule["repeat"]), (&json!("alarm"), &repeat));
        let next: Timestamp = schedule["nextAt"].as_str().unwrap().parse().unwrap();
        assert!((next - Timestamp::now()).num_minutes().abs_diff(45) <= 1, "{next}");
        let value = read(&server, &format!("/pages/{row}")).await["values"][name(&day)].clone();
        assert_eq!(value["date"]["reminder"]["before"], "PT15M");
        let changes = read(&server, "/changes").await;
        assert_eq!(changes["schedules"][0]["id"], schedule["id"]);

        pass(&server).await;
        server.state.memo.ring_due().await.unwrap();
        let list = read(&server, "/notifications").await;
        assert_eq!((list["items"].as_array().unwrap().len(), &list["unreadCount"]), (1, &json!(1)));
        let item = &list["items"][0];
        assert_eq!((&item["kind"], &item["pageTitle"]), (&json!("reminder"), &json!("병원")));
        assert_eq!((&item["scheduleId"], &item["data"]["alert"]), (&schedule["id"], &json!("alarm")));
        // It rings again tomorrow at the same time.
        let path = format!("/schedules/{}", name(schedule));
        let after = read(&server, "/schedules").await[0]["nextAt"]
            .as_str()
            .unwrap()
            .parse::<Timestamp>()
            .unwrap();
        assert_eq!((after - next).num_minutes() % (24 * 60), 0);

        let until = from_now(10);
        let snoozed = post(&server, &format!("{path}/snooze"), json!({ "until": until })).await;
        assert_eq!(snoozed["nextAt"], json!(until));
        assert_eq!(read(&server, "/notifications").await["unreadCount"], 0);
        assert_eq!(read(&server, "/notifications?state=archived").await["items"][0]["id"], item["id"]);
        let done = post(&server, &format!("{path}/complete"), json!({})).await;
        assert!(done["nextAt"].as_str().unwrap() > &*until, "{done}");

        // The same date without a reminder rings no more.
        set(&server, &row, &day, json!({ "date": { "from": from_now(90) } })).await;
        assert_eq!(read(&server, "/schedules").await, json!([]));
        let refusal_of = async |path: &str, body: Value| refusal(&server, Method::POST, path, body).await;
        assert_eq!(
            refusal_of(&format!("{path}/complete"), json!({})).await,
            refused(404, "MEMO_SCHEDULE_NOT_FOUND")
        );
        let wrong = json!({ "values": { name(&day): { "date": { "from": from_now(9), "reminder": "in a while" } } } });
        let answer = send(&server, Method::PATCH, Actor::User, &format!("/pages/{row}/values"), &wrong).await;
        assert_eq!(answer.status, 400);
        server.stop().await;
    }

    #[tokio::test]
    async fn reminds_of_dates_in_a_text() {
        let server = start("memo_reminder_text").await;
        let page = create(&server, json!({ "title": "여행" })).await;
        let write = async |attributes: Value| {
            let doc = Doc::new();
            {
                let mut transaction = doc.transact_mut();
                let body = transaction.get_or_insert_xml_fragment("body");
                let paragraph = body.push_back(&mut transaction, XmlElementPrelim::empty("paragraph"));
                paragraph.insert_attribute(&mut transaction, "id", id());
                paragraph.push_back(&mut transaction, XmlTextPrelim::new("공항 "));
                let date = paragraph.push_back(&mut transaction, XmlElementPrelim::empty("dateMention"));
                for (name, value) in attributes.as_object().unwrap() {
                    date.insert_attribute(&mut transaction, name.clone(), Any::from_json(&value.to_string()).unwrap());
                }
            }
            let update = doc.transact().encode_state_as_update_v1(&StateVector::default());
            let update = json!({ "id": id(), "schemaVersion": 2, "update": BASE64_STANDARD.encode(update) });
            post(&server, &format!("/pages/{page}/document/updates"), update).await;
        };
        write(json!({ "from": "2037-02-03", "reminder": "P1D", "reminderId": id() })).await;
        write(json!({ "from": "2001-02-03", "reminder": "P1D", "reminderId": id() })).await;
        write(json!({ "from": "2037-02-03T04:00:00.000Z", "reminder": { "before": "PT0M", "alert": "alarm" } })).await;
        let mut schedules = Value::Null;
        for _ in 0..200 {
            schedules = read(&server, "/schedules").await;
            if schedules.as_array().unwrap().len() == 2 {
                break;
            }
            sleep(Duration::from_millis(25)).await;
        }
        // Whole days ring at nine in the morning where the user is.
        assert_eq!(schedules[0]["nextAt"], "2037-02-02T00:00:00.000Z");
        assert_eq!(
            (&schedules[1]["nextAt"], &schedules[1]["alert"]),
            (&json!("2037-02-03T04:00:00.000Z"), &json!("alarm"))
        );
        change(&server, Method::PATCH, "/settings", json!({ "timeZone": "Europe/Berlin" })).await;
        let moved = read(&server, "/schedules").await;
        assert_eq!(
            (&moved[0]["nextAt"], &moved[0]["timeZone"]),
            (&json!("2037-02-02T08:00:00.000Z"), &json!("Europe/Berlin"))
        );
        assert_eq!(moved[1]["nextAt"], schedules[1]["nextAt"]);

        post(&server, &format!("/pages/{page}/trash"), json!({})).await;
        assert_eq!(read(&server, "/schedules").await, json!([]));
        pass(&server).await;
        assert_eq!(read(&server, "/notifications").await["items"], json!([]));
        server.stop().await;
    }

    #[tokio::test]
    async fn makes_rows_from_time_to_time() {
        let server = start("memo_recurrence").await;
        let (_, source) = create_database(&server, "일기").await;
        let template = create(
            &server,
            json!({ "sourceId": source, "title": "오늘", "isTemplate": true, "markdown": "날씨" }),
        )
        .await;
        let path = format!("/pages/{template}/recurrence");
        let wanted = json!({ "startsAt": from_now(5), "repeat": { "freq": "WEEKLY", "byDay": ["MO", "TH"] } });
        let schedule = change(&server, Method::PUT, &path, wanted.clone()).await;
        assert_eq!(schedule["kind"], "template");
        pass(&server).await;
        let rows = post(&server, &format!("/sources/{source}/query"), json!({})).await;
        assert_eq!(
            (rows["items"].as_array().unwrap().len(), &rows["items"][0]["title"]),
            (1, &json!("오늘"))
        );
        assert!(read(&server, "/schedules").await[0]["nextAt"].is_string());
        change(&server, Method::DELETE, &path, json!({})).await;
        assert_eq!(read(&server, "/schedules").await, json!([]));
        let row = rows["items"][0]["id"].as_str().unwrap();
        let refusal = refusal(&server, Method::PUT, &format!("/pages/{row}/recurrence"), wanted).await;
        assert_eq!(refusal, refused(409, "MEMO_NO_TEMPLATE"));
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_the_devices_that_do_not_know() {
        let (push_service, server) = Receiver::start("memo_device").await;
        // The keys are those of the example in RFC 8291.
        let subscription = |endpoint: &str| {
            json!({
                "endpoint": format!("https://push.example.com/{endpoint}"),
                "keys": {
                    "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
                    "auth": "BTBZMqHH6r4Tts7J_aSIgg",
                },
            })
        };
        let device = async |id: &str, body: Value| {
            let answer = send(&server, Method::PUT, Actor::User, &format!("/devices/{id}"), &body).await;
            assert_eq!(answer.status, 204, "{}", answer.body);
        };
        let (browser, phone) = (id(), id());
        device(
            &browser,
            json!({ "platform": "web", "name": "맥의 사파리", "subscription": subscription("one") }),
        )
        .await;
        let armed = json!({ "platform": "ios", "subscription": subscription("two"), "armedSeq": 1_000_000, "armedUntil": from_now(600) });
        device(&phone, armed).await;
        let devices = read(&server, "/devices").await;
        assert_eq!(devices["items"].as_array().unwrap().len(), 2);
        assert_eq!(devices["webPushKey"].as_str().unwrap().len(), 87);
        assert!(!devices.to_string().contains("push.example.com"));

        row_with_reminder(&server, json!("PT0M")).await;
        pass(&server).await;
        for _ in 0..100 {
            if !push_service.heard.lock().unwrap().is_empty() {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
        sleep(Duration::from_millis(200)).await;
        let heard: Vec<_> = push_service
            .heard
            .lock()
            .unwrap()
            .iter()
            .map(|(headers, _)| headers.clone())
            .collect();
        // The phone has set its own alarm.
        assert_eq!(heard.len(), 1);
        assert_eq!(
            (&heard[0]["content-encoding"], &heard[0]["urgency"]),
            (&"aes128gcm".parse().unwrap(), &"high".parse().unwrap())
        );
        assert!(heard[0]["authorization"].to_str().unwrap().starts_with("vapid t="));

        let test = post(&server, &format!("/devices/{browser}/test"), json!({})).await;
        assert_eq!(test, json!({ "isDelivered": true }));
        push_service.answer.store(410, std::sync::atomic::Ordering::Relaxed);
        let test = post(&server, &format!("/devices/{browser}/test"), json!({})).await;
        assert_eq!(test["isDelivered"], false);
        let devices = read(&server, "/devices").await;
        let of_browser = devices["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|device| device["id"] == json!(browser))
            .unwrap();
        assert_eq!(of_browser["isReachable"], false);
        change(&server, Method::DELETE, &format!("/devices/{phone}"), json!({})).await;
        assert_eq!(read(&server, "/devices").await["items"].as_array().unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_the_applications_from_apple() {
        let (apple, server) = Receiver::start_with("memo_app_push", |config| config.apple_key = Some(new_apple_key())).await;
        let note = async |id: &str, token: &str, armed_seq: u64| {
            let apns = json!({ "token": token, "topic": "net.gumyo.memo", "isSandbox": token == "bb" });
            let body = json!({ "platform": "ios", "apns": apns, "armedSeq": armed_seq, "armedUntil": from_now(600) });
            let answer = send(&server, Method::PUT, Actor::User, &format!("/devices/{id}"), &body).await;
            assert_eq!(answer.status, 204, "{}", answer.body);
        };
        let (phone, mac) = (id(), id());
        note(&phone, "aa", 0).await;
        note(&mac, "bb", 1_000_000).await;
        let devices = read(&server, "/devices").await;
        assert!(
            devices["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|device| device["isReachable"] == true)
        );
        assert!(!devices.to_string().contains("token"));
        let other = json!({ "platform": "ios", "apns": { "token": "aa", "topic": "net.example.other" } });
        let refused = send(&server, Method::PUT, Actor::User, &format!("/devices/{phone}"), &other).await;
        assert_eq!(refused.status, 400);

        // Whoever has not set the alarm yet does it now, without the user seeing anything.
        let (row, _) = row_with_reminder(&server, json!("PT0M")).await;
        let user_id = sqlx::query_scalar!("SELECT user_id FROM memo_device WHERE id = ?", phone)
            .fetch_one(&server.database)
            .await
            .unwrap();
        server.state.memo.nudge_now(&user_id).await;
        assert_eq!(apple.wait_for(1).await, [json!({ "aps": { "content-available": 1 } })]);
        server.state.memo.nudge_now(&user_id).await;

        pass(&server).await;
        let reminder = apple.wait_for(2).await.pop().unwrap();
        let schedule = read(&server, "/notifications").await["items"][0].clone();
        assert_eq!(
            reminder,
            json!({
                "aps": {
                    "alert": { "title": "병원", "loc-key": "push.reminder", "loc-args": ["", "", ""] },
                    "sound": "default",
                    "badge": 1,
                    "thread-id": row,
                    "category": "reminder",
                },
                "notificationId": schedule["id"],
                "scheduleId": schedule["scheduleId"],
                "pageId": row,
            })
        );
        let header = |index: usize, name: &str| apple.heard.lock().unwrap()[index].0[name].to_str().unwrap().to_owned();
        assert_eq!(
            (&*header(0, "apns-push-type"), &*header(1, "apns-push-type")),
            ("background", "alert")
        );
        assert_eq!(header(1, "apns-collapse-id").len(), 32);

        // What is in the trash rings no more.
        post(&server, &format!("/pages/{row}/trash"), json!({})).await;
        server.state.memo.nudge_now(&user_id).await;
        apple.wait_for(3).await;

        change(&server, Method::PATCH, "/settings", json!({ "hidesTitles": true })).await;
        let test = post(&server, &format!("/devices/{mac}/test"), json!({})).await;
        assert_eq!(test, json!({ "isDelivered": true }));
        apple.answer.store(410, std::sync::atomic::Ordering::Relaxed);
        let test = post(&server, &format!("/devices/{phone}/test"), json!({})).await;
        assert_eq!(test["isDelivered"], false);
        let paths = apple.paths.lock().unwrap().clone();
        let to = |host: &str, token: &str| format!("/{host}/3/device/{token}");
        let (live, sandbox) = (to("api.push.apple.com", "aa"), to("api.sandbox.push.apple.com", "bb"));
        assert_eq!(paths, [&*live, &live, &live, &sandbox, &live]);
        let devices = read(&server, "/devices").await;
        let reachable = devices["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|device| device["isReachable"] == true);
        assert_eq!(reachable.count(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_applications_without_a_key() {
        let server = start("memo_app_silent").await;
        let device = id();
        let body = json!({ "platform": "macos", "apns": { "token": "aa", "topic": "net.gumyo.memo" } });
        change(&server, Method::PUT, &format!("/devices/{device}"), body).await;
        assert_eq!(read(&server, "/devices").await["items"][0]["isReachable"], false);
        let test = send(&server, Method::POST, Actor::User, &format!("/devices/{device}/test"), &json!({})).await;
        assert_eq!(test.status, 503, "{}", test.body);
        row_with_reminder(&server, json!("PT0M")).await;
        pass(&server).await;
        server.stop().await;
    }
}
