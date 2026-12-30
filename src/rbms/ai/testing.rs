//! A server that stands in for the AI services, and what features need to compare themselves with the original.

use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use strum::IntoEnumIterator;
use tokio::{net::TcpListener, time::sleep};
use url::Url;

use super::{Ai, Effort, Feature, Language, Output, Provider, Shape};
use crate::{background::lock, golden, javascript::json as javascript_json, outbound::Outbound, rbms::testing::GameServer};

/// The headers that the services look at.
const SENT_HEADERS: [&str; 4] = ["authorization", "x-api-key", "anthropic-version", "content-type"];
/// What wraps the keys that were stored here before the hub did that.
const FORMER_KEYS: &str = r#"{"v1":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="}"#;
/// The original was given this and a made-up model for the hashes in the golden file.
const DIGEST: &str = r#"{"b":1,"a":[{"z":2.5,"y":null},"é\"\\\n"],"10":true,"9":1e21,"ａ":0.1,"😀":1e-7}"#;

const INSIGHTS: Shape = Shape::List(&Shape::Object(&[
    ("key", Shape::Text),
    ("title", Shape::Text),
    ("body", Shape::Text),
    ("tone", Shape::Choice(&["strength", "weakness", "neutral"])),
]));

/// Forms that together have everything that a form can have.
pub const SHAPES: [(&str, Shape); 3] = [
    (
        "play_report",
        Shape::Object(&[
            ("headline", Shape::Text),
            ("strengths", INSIGHTS),
            ("weaknesses", INSIGHTS),
            ("habits", INSIGHTS),
            (
                "practice_focus",
                Shape::List(&Shape::Object(&[("key", Shape::Text), ("action", Shape::Text)])),
            ),
            ("caveats", Shape::List(&Shape::Text)),
        ]),
    ),
    (
        "record_query",
        Shape::Object(&[
            (
                "filters",
                Shape::List(&Shape::Object(&[
                    (
                        "field",
                        Shape::Choice(&[
                            "level",
                            "lamp",
                            "ex_rate",
                            "bp",
                            "played_at",
                            "random",
                            "gauge",
                            "scratch_auto",
                            "title",
                            "table",
                            "tag",
                            "training",
                        ]),
                    ),
                    ("op", Shape::Choice(&["eq", "ne", "gte", "lte", "in", "contains"])),
                    ("value", Shape::Text),
                ])),
            ),
            ("sort_field", Shape::Choice(&["played_at", "ex_rate", "bp", "level", "lamp"])),
            ("sort_dir", Shape::Choice(&["asc", "desc"])),
            ("limit", Shape::Integer),
            ("explanation", Shape::Text),
        ]),
    ),
    (
        "training_plan",
        Shape::Object(&[
            ("description", Shape::Line(255)),
            ("base_bpm", Shape::Number),
            ("level", Shape::Number),
            ("shape", Shape::Choice(&["flat", "rising", "dip", "front_dip"])),
            (
                "sections",
                Shape::Filled(
                    &Shape::Object(&[
                        ("focus_key", Shape::Text),
                        (
                            "kind",
                            Shape::Choice(&[
                                "stream",
                                "chord_stream",
                                "trill",
                                "stair",
                                "jack",
                                "chord_jack",
                                "scratch_solo",
                                "scratch_mixed",
                                "scratch_run",
                                "ln_hold",
                                "ln_release",
                                "burst",
                                "rest",
                            ]),
                        ),
                        ("weight", Shape::Number),
                        ("lane_hint", Shape::Choice(&["all", "left", "right", "center", "wide", "adjacent"])),
                        ("chord_size", Shape::Number),
                        ("scratch_ratio", Shape::Number),
                        ("ln_ratio", Shape::Number),
                        ("bpm_ratio", Shape::Number),
                        ("intent", Shape::Line(100)),
                    ]),
                    12,
                ),
            ),
            ("advice", Shape::Line(300)),
        ]),
    ),
];

/// Compares everything that a feature sends to a service, except for its digest, with the original.
pub fn assert_original<T: Output>(feature: &Feature, language: Language) {
    let original = original(feature.name, language);
    assert_eq!(feature.system, original["system"]);
    assert_eq!(json!(feature.analysis_version), original["analysis_version"]);
    assert_eq!(json!(feature.prompt_version), original["prompt_version"]);
    assert_eq!(feature.schema_name, original["schema_name"]);
    assert_eq!(javascript_json::to_string(&T::SHAPE.schema()), original["schema"]);
    assert_eq!(json!(feature.max_output_tokens), original["max_output_tokens"]);
    assert_eq!(json!(feature.effort), original["effort"]);
    let digest = serde_json::from_str(DIGEST).unwrap();
    assert_eq!(
        feature.input_hash(&digest, Provider::Anthropic, "claude-test"),
        original["input_hash"]
    );
}

fn original(feature: &str, language: Language) -> Value {
    let features = golden::cases(include_str!("../../../tools/compare/golden/rbms/ai-feature.json"));
    let input = json!({ "feature": feature, "language": <&str>::from(language) });
    let (_, output) = features.into_iter().find(|(known, _)| *known == input).unwrap();
    output
}

/// What a service answers next.
#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reply {
    pub status: Option<u16>,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub is_unreachable: bool,
    #[serde(skip)]
    pub delay: Duration,
}

/// A request as a service got it.
#[derive(Clone, Debug, Serialize)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<&'static str, String>,
    pub body: Option<String>,
}

#[derive(Default)]
struct Exchange {
    reply: Reply,
    requests: Vec<Request>,
}

/// Answers every request to any service the same way, until it is told otherwise.
#[derive(Clone)]
pub struct StandIn {
    exchange: Arc<Mutex<Exchange>>,
    address: Url,
}

impl StandIn {
    pub async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let stand_in = Self {
            exchange: Arc::default(),
            address,
        };
        let answering = stand_in.clone();
        let router = Router::new().fallback(async move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            answering.answer(&method, &uri, &headers, &body).await
        });
        tokio::spawn(axum::serve(listener, router).into_future());
        stand_in
    }

    pub fn address(&self) -> Url {
        self.address.clone()
    }

    /// Sends all requests here.
    pub fn outbound(&self) -> Outbound {
        Outbound::new(Some(self.address()))
    }

    pub fn reply(&self, reply: Reply) {
        self.with(|exchange| exchange.reply = reply);
    }

    /// Answers with this and says that it is fine.
    pub fn reply_with(&self, body: &Value) {
        self.reply(Reply {
            body: body.to_string(),
            ..Reply::default()
        });
    }

    pub fn refuse(&self, status: u16, body: &Value) {
        self.reply(Reply {
            status: Some(status),
            body: body.to_string(),
            ..Reply::default()
        });
    }

    pub fn take_requests(&self) -> Vec<Request> {
        self.with(|exchange| std::mem::take(&mut exchange.requests))
    }

    fn with<T>(&self, change: impl FnOnce(&mut Exchange) -> T) -> T {
        change(&mut lock(&self.exchange))
    }

    async fn answer(&self, method: &Method, uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Response {
        let sent = SENT_HEADERS.iter().filter_map(|name| Some((*name, headers.get(*name)?)));
        let request = Request {
            method: method.to_string(),
            url: format!("https:/{uri}"),
            headers: sent.map(|(name, value)| (name, value.to_str().unwrap().to_owned())).collect(),
            body: (!body.is_empty()).then(|| String::from_utf8(body.to_vec()).unwrap()),
        };
        let reply = self.with(|exchange| {
            exchange.requests.push(request);
            exchange.reply.clone()
        });
        sleep(reply.delay).await;
        // The connection breaks before there is an answer, which is the same to whoever waits.
        assert!(!reply.is_unreachable, "this service cannot be reached");
        let status = StatusCode::from_u16(reply.status.unwrap_or(200)).unwrap();
        let mut response = (status, reply.body).into_response();
        response.headers_mut().remove("content-type");
        for (name, value) in &reply.headers {
            let name: HeaderName = name.parse().unwrap();
            response.headers_mut().insert(name, HeaderValue::from_str(value.trim()).unwrap());
        }
        response
    }
}

/// A server that asks the one that stands in.
pub struct AiServer {
    pub game: GameServer,
    pub stand_in: StandIn,
}

impl AiServer {
    pub async fn start(name: &str) -> Self {
        let stand_in = StandIn::start().await;
        let game = GameServer::start_with_services(name, stand_in.address(), Some(FORMER_KEYS.to_owned())).await;
        Self { game, stand_in }
    }

    pub fn ai(&self) -> &Ai {
        &self.game.rbms().ai
    }

    /// Stores the key of the owner for Anthropic the way it was done before the hub kept it.
    pub async fn store_former_key(&self) {
        let insert = "INSERT INTO rbms_ai_credential
            (account_id, provider, ciphertext, iv, auth_tag, wrapped_dek, dek_iv, dek_tag, kek_version, key_hint, created_at)
            VALUES ('rbms-user-owner', 'anthropic', 'A12OaesxqzGe7r8KbrKImMOp3xHmcQ==', 'JE2QHrEQVx8c0Akw', 'uP3feVPFGxvDwrhHa4qv8g==',
                    'eG80+0LYR/pONQNG5p+iMUAbIDV1omnlyoBYghP2jck=', 'UBS1kpYMDOTGbukD', 'hqLUqTNEtXq6K/IvnEh2nA==', 'v1', '6789', '2026-01-05')";
        sqlx::raw_sql(insert).execute(self.game.database()).await.unwrap();
    }

    /// Stores a key for a player, and the model that answers.
    pub async fn register(&self, account_id: &str, provider: Provider, model: Option<&str>) {
        self.stand_in.reply_with(&json!({}));
        self.ai().register(account_id, provider, "made-up-key-0123456789").await.unwrap();
        if let Some(model) = model {
            self.ai().choose_model(account_id, provider, model).await.unwrap();
        }
        self.stand_in.take_requests();
    }

    pub async fn stop(self) {
        self.game.stop().await;
    }
}

#[test]
fn compares_features_with_the_original() {
    #[derive(Serialize, Deserialize)]
    struct Report(Value);

    impl Output for Report {
        const SHAPE: Shape = SHAPES[0].1;
    }

    for language in Language::iter() {
        let original = original("play_report", language);
        let feature = Feature {
            name: "play_report",
            analysis_version: 2,
            prompt_version: original["prompt_version"].as_i64().unwrap().try_into().unwrap(),
            system: original["system"].as_str().unwrap().to_owned(),
            schema_name: "player_report",
            max_output_tokens: 12_000,
            effort: Some(Effort::Low),
        };
        assert_original::<Report>(&feature, language);
    }
}
