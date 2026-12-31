//! Webhooks. Programs with a token cannot open these: whoever gets hold of a token would hear of everything from then on.

use axum::{extract::State, http::StatusCode};
use uuid::Uuid;

use crate::{
    error::Result,
    extract::{CurrentUser, Id, ValidJson, ValidQuery},
    memo::{Delivery, DeliveryList, DeliveryQuery, Memo, NewWebhook, Webhook, WebhookChanges, WebhookWithSecret},
    response::Success,
};

pub async fn list(CurrentUser(user): CurrentUser, State(memo): State<Memo>) -> Result<Success<Vec<Webhook>>> {
    memo.webhooks(&user.id).await.map(Success)
}

pub async fn add(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    ValidJson(new): ValidJson<NewWebhook>,
) -> Result<(StatusCode, Success<WebhookWithSecret>)> {
    let webhook = memo.add_webhook(&user.id, new).await?;
    Ok((StatusCode::CREATED, Success(webhook)))
}

pub async fn change(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidJson(changes): ValidJson<WebhookChanges>,
) -> Result<Success<Webhook>> {
    memo.change_webhook(&user.id, id, changes).await.map(Success)
}

pub async fn remove(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<StatusCode> {
    memo.delete_webhook(&user.id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn renew_secret(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
) -> Result<Success<WebhookWithSecret>> {
    memo.renew_secret(&user.id, id).await.map(Success)
}

pub async fn test(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Delivery>> {
    memo.test_webhook(&user.id, id).await.map(Success)
}

pub async fn deliveries(
    CurrentUser(user): CurrentUser,
    State(memo): State<Memo>,
    Id(id): Id<Uuid>,
    ValidQuery(query): ValidQuery<DeliveryQuery>,
) -> Result<Success<DeliveryList>> {
    memo.deliveries(&user.id, id, &query).await.map(Success)
}

pub async fn send_again(CurrentUser(user): CurrentUser, State(memo): State<Memo>, Id(id): Id<Uuid>) -> Result<Success<Delivery>> {
    memo.send_again(&user.id, id).await.map(Success)
}

#[cfg(test)]
pub mod tests {
    use std::{
        net::Ipv4Addr,
        sync::{
            Arc, Mutex,
            atomic::{AtomicU16, Ordering},
        },
        time::Duration,
    };

    use axum::{
        Router,
        body::Bytes,
        http::{HeaderMap, Method, StatusCode, Uri},
    };
    use base64::{Engine, prelude::BASE64_STANDARD};
    use hmac::{Hmac, KeyInit, Mac};
    use serde_json::{Value, json};
    use sha2::Sha256;
    use sqlx::query;
    use tokio::{net::TcpListener, time::sleep};

    use crate::{
        config::Config,
        routes::memo::tests::{create, id, post, read, read_in_pairs, refusal, refused, send, start_with},
        testing::{Actor, TestServer},
    };

    const ATTEMPTS: usize = 100;

    /// Another server that hears what the webhooks send, and answers as it is told.
    pub struct Receiver {
        pub heard: Arc<Mutex<Vec<(HeaderMap, String)>>>,
        /// Where that went to, with the host in front.
        pub paths: Arc<Mutex<Vec<String>>>,
        pub answer: Arc<AtomicU16>,
    }

    impl Receiver {
        pub async fn start(name: &str) -> (Self, TestServer) {
            Self::start_with(name, |_| {}).await
        }

        pub async fn start_with(name: &str, adapt: impl FnOnce(&mut Config)) -> (Self, TestServer) {
            let receiver = Self {
                heard: Arc::default(),
                paths: Arc::default(),
                answer: Arc::new(AtomicU16::new(204)),
            };
            let (heard, paths, answer) = (receiver.heard.clone(), receiver.paths.clone(), receiver.answer.clone());
            let router = Router::new().fallback(async move |uri: Uri, headers: HeaderMap, body: Bytes| {
                paths.lock().unwrap().push(uri.path().to_owned());
                heard.lock().unwrap().push((headers, String::from_utf8_lossy(&body).into_owned()));
                StatusCode::from_u16(answer.load(Ordering::Relaxed)).unwrap()
            });
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            let server = start_with(name, |config| {
                config.stand_in = Some(address.parse().unwrap());
                config.ai_encryption_key = Some("only-for-tests".to_owned());
                config.discord_webhook_url = Some("https://discord.example.com/alerts".parse().unwrap());
                adapt(config);
            })
            .await;
            (receiver, server)
        }

        pub fn events(&self) -> Vec<Value> {
            let heard = self.heard.lock().unwrap();
            heard.iter().map(|(_, body)| serde_json::from_str(body).unwrap()).collect()
        }

        pub async fn wait_for(&self, count: usize) -> Vec<Value> {
            for _ in 0..ATTEMPTS {
                if self.events().len() >= count {
                    break;
                }
                sleep(Duration::from_millis(50)).await;
            }
            let events = self.events();
            assert_eq!(events.len(), count, "{events:?}");
            events
        }
    }

    fn sign(secret: &str, headers: &HeaderMap, body: &str) -> String {
        let key = BASE64_STANDARD.decode(secret.strip_prefix("whsec_").unwrap()).unwrap();
        let header = |name: &str| headers[name].to_str().unwrap().to_owned();
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).unwrap();
        mac.update(format!("{}.{}.{body}", header("webhook-id"), header("webhook-timestamp")).as_bytes());
        format!("v1,{}", BASE64_STANDARD.encode(mac.finalize().into_bytes()))
    }

    async fn status(server: &TestServer, webhook: &str) -> Value {
        read(server, &format!("/webhooks/{webhook}/deliveries")).await["items"][0].clone()
    }

    #[tokio::test]
    async fn tells_others_what_happens() {
        let (receiver, server) = Receiver::start("memo_webhooks").await;
        let folder = create(&server, json!({ "kind": "folder", "title": "일" })).await;
        let new = json!({ "name": "알림", "url": "https://hooks.example.com/memo", "events": ["page.created", "page.updated", "page.trashed"], "pageId": folder });
        let webhook = post(&server, "/webhooks", new).await;
        let (webhook_id, secret) = (webhook["id"].as_str().unwrap(), webhook["secret"].as_str().unwrap());
        assert!(!read(&server, "/webhooks").await.to_string().contains("secret"));

        create(&server, json!({ "title": "다른 곳" })).await;
        let page = create(&server, json!({ "parentId": folder, "title": "회의" })).await;
        let events = receiver.wait_for(1).await;
        assert_eq!(
            (&events[0]["event"], &events[0]["page"]["title"]),
            (&json!("page.created"), &json!("회의"))
        );
        assert_eq!(events[0]["actor"], json!({ "source": "app", "tokenName": null }));
        let (headers, body) = receiver.heard.lock().unwrap()[0].clone();
        assert_eq!(headers["webhook-signature"], sign(secret, &headers, &body));

        // Whoever writes for a while is one change for others, a minute later.
        for title in ["주간 회의", "월간 회의"] {
            send(
                &server,
                Method::PATCH,
                Actor::User,
                &format!("/pages/{page}"),
                &json!({ "title": title }),
            )
            .await;
        }
        post(&server, &format!("/pages/{page}/blocks"), json!({ "markdown": "안건" })).await;
        let waiting = status(&server, webhook_id).await;
        assert_eq!(
            (&waiting["status"], &waiting["payload"]["changed"]),
            (&json!("waiting"), &json!(["title", "document"]))
        );
        receiver.wait_for(1).await;
        query("UPDATE memo_webhook_delivery SET next_at = NOW(3) WHERE status = 'waiting'")
            .execute(&server.state.database)
            .await
            .unwrap();
        // The next change looks after everything that is due.
        post(&server, &format!("/pages/{page}/trash"), json!({})).await;
        let events = receiver.wait_for(3).await;
        let mut names: Vec<_> = events[1..].iter().map(|event| event["event"].as_str().unwrap()).collect();
        names.sort_unstable();
        assert_eq!(names, ["page.trashed", "page.updated"]);

        // Both secrets count for a while.
        let renewed = post(&server, &format!("/webhooks/{webhook_id}/secret"), json!({})).await;
        let ping = post(&server, &format!("/webhooks/{webhook_id}/test"), json!({})).await;
        assert_eq!((&ping["status"], &ping["responseStatus"]), (&json!("delivered"), &json!(204)));
        let (headers, body) = receiver.heard.lock().unwrap()[3].clone();
        let expected = [renewed["secret"].as_str().unwrap(), secret]
            .map(|secret| sign(secret, &headers, &body))
            .join(" ");
        assert_eq!(headers["webhook-signature"], expected);
        server.stop().await;
    }

    #[tokio::test]
    async fn tries_again_and_gives_up() {
        let (receiver, server) = Receiver::start("memo_webhook_failures").await;
        let database = &server.state.database;
        receiver.answer.store(500, Ordering::Relaxed);
        let new = json!({ "name": "알림", "url": "https://hooks.example.com/memo", "events": ["page.created"] });
        let webhook = post(&server, "/webhooks", new).await["id"].as_str().unwrap().to_owned();
        create(&server, json!({ "title": "하나" })).await;
        receiver.wait_for(1).await;
        sleep(Duration::from_millis(200)).await;
        let failed = status(&server, &webhook).await;
        assert_eq!(
            (&failed["status"], &failed["attempts"], &failed["responseStatus"]),
            (&json!("waiting"), &json!(1), &json!(500))
        );
        assert!(read(&server, "/webhooks").await[0]["failingSince"].is_string());

        // The next server goes on with what this one has left behind.
        query("UPDATE memo_webhook_delivery SET next_at = NOW(3) - INTERVAL 1 HOUR, attempts = 6")
            .execute(database)
            .await
            .unwrap();
        receiver.answer.store(200, Ordering::Relaxed);
        server.state.memo.resume().await.unwrap();
        receiver.wait_for(2).await;
        sleep(Duration::from_millis(200)).await;
        let done = status(&server, &webhook).await;
        assert_eq!((&done["status"], &done["nextAt"]), (&json!("delivered"), &Value::Null));
        for (wanted, count) in [("delivered", 1), ("failed", 0)] {
            let found = read(&server, &format!("/webhooks/{webhook}/deliveries?status={wanted}")).await;
            assert_eq!(found["items"].as_array().unwrap().len(), count, "{wanted}");
        }
        assert_eq!(read(&server, "/webhooks").await[0]["failingSince"], Value::Null);

        // Whoever says that the address is gone hears nothing anymore.
        receiver.answer.store(410, Ordering::Relaxed);
        let again = post(
            &server,
            &format!("/webhook-deliveries/{}/redeliver", done["id"].as_str().unwrap()),
            json!({}),
        )
        .await;
        assert_eq!((&again["id"], &again["status"]), (&done["id"], &json!("failed")));
        assert_eq!(read(&server, "/webhooks").await[0]["isActive"], false);
        let alert = &receiver.wait_for(4).await[3]["content"];
        assert!(
            alert
                .as_str()
                .unwrap()
                .ends_with("\n- 알림: 받는 쪽이 없어진 주소라고 답했습니다(410)."),
            "{alert}"
        );
        let heard = receiver.events().len();
        create(&server, json!({ "title": "둘" })).await;
        sleep(Duration::from_millis(200)).await;
        assert_eq!(receiver.events().len(), heard);
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_once_what_it_turns_off() {
        let (receiver, server) = Receiver::start("memo_webhook_alert").await;
        receiver.answer.store(500, Ordering::Relaxed);
        for name in ["하나", "둘"] {
            let new = json!({ "name": name, "url": "https://hooks.example.com/hidden", "events": ["page.created"] });
            post(&server, "/webhooks", new).await;
        }
        query("UPDATE memo_webhook SET failing_since = NOW(3) - INTERVAL 6 DAY")
            .execute(&server.state.database)
            .await
            .unwrap();
        create(&server, json!({ "title": "회의" })).await;
        let events = receiver.wait_for(3).await;
        let alert = events[2]["content"].as_str().unwrap();
        for part in ["b-hub-memo", "\n- 하나: 5일", "\n- 둘: 5일"] {
            assert!(alert.contains(part), "{alert}");
        }
        assert!(!alert.contains("hidden"), "{alert}");
        let webhooks = read(&server, "/webhooks").await;
        assert!(webhooks.as_array().unwrap().iter().all(|webhook| webhook["isActive"] == false));

        // Whoever tries one that is off already hears nothing new.
        let id = webhooks[0]["id"].as_str().unwrap();
        post(&server, &format!("/webhooks/{id}/test"), json!({})).await;
        sleep(Duration::from_millis(200)).await;
        receiver.wait_for(4).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_webhooks_to_their_user() {
        let (_, server) = Receiver::start("memo_webhook_rules").await;
        let new = json!({ "name": "알림", "url": "https://hooks.example.com/memo", "events": ["page.created"] });
        for (name, value) in [
            ("url", json!("http://hooks.example.com/")),
            ("url", json!("https://127.0.0.1/")),
            ("events", json!([])),
            ("events", json!(["ping"])),
            ("events", json!(["page.created", "page.created"])),
        ] {
            let mut wrong = new.clone();
            wrong[name] = value;
            assert_eq!(
                refusal(&server, Method::POST, "/webhooks", wrong).await,
                refused(400, "VALIDATION_ERROR"),
                "{name}"
            );
        }
        let webhook = post(&server, "/webhooks", new).await["id"].as_str().unwrap().to_owned();
        for (method, path) in [
            (Method::PATCH, format!("/webhooks/{webhook}")),
            (Method::DELETE, format!("/webhooks/{webhook}")),
            (Method::POST, format!("/webhooks/{webhook}/test")),
            (Method::POST, format!("/webhook-deliveries/{}/redeliver", id())),
        ] {
            let answer = send(&server, method, Actor::Admin, &path, &json!({})).await;
            assert_eq!(answer.body["error"]["code"], "MEMO_WEBHOOK_NOT_FOUND", "{path}");
        }
        assert_eq!(read(&server, "/webhooks").await.as_array().unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_every_delivery_of_the_same_moment() {
        let (_, server) = Receiver::start("memo_webhook_list").await;
        let new = json!({ "name": "알림", "url": "https://hooks.example.com/memo", "events": ["page.created"] });
        let webhook = post(&server, "/webhooks", new).await["id"].as_str().unwrap().to_owned();
        let mut sent = Vec::new();
        for _ in 0..5 {
            let delivery = post(&server, &format!("/webhooks/{webhook}/test"), json!({})).await;
            sent.push(delivery["id"].as_str().unwrap().to_owned());
        }
        query("UPDATE memo_webhook_delivery SET created_at = '2026-12-30 00:00:00.000'")
            .execute(&server.state.database)
            .await
            .unwrap();
        sent.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(read_in_pairs(&server, &format!("/webhooks/{webhook}/deliveries")).await, sent);
        server.stop().await;
    }
}
