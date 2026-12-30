use serde_json::{Value, json};

use super::*;
use crate::{
    golden,
    rbms::{
        ai::testing::AiServer,
        extract::parse,
        testing::{Answer, GameServer, OWNER_TOKEN, Request, read},
    },
    testing::assert_agreed,
};

const KEY: &str = "made-up-key-0123456789";
const CREDENTIAL: &str = "/fe/me/ai/credentials/anthropic";

/// The owner of the first account, signed in with its password.
async fn owner(server: &AiServer) -> String {
    server.game.sign_in("rbms-user-owner").await
}

async fn send(server: &AiServer, request: Request) -> Answer {
    server.game.send(&request.on_page()).await
}

/// Every address of this file, with a body that is accepted.
fn requests() -> [Request; 11] {
    let limits = json!({ "daily_calls": 60, "concurrent_runs": 2, "default_monthly_token_limit": 500_000 });
    [
        Request::get("/fe/me/ai/credentials"),
        Request::put(CREDENTIAL).json(json!({ "api_key": KEY })),
        Request::patch(CREDENTIAL).json(json!({ "model": "claude-test" })),
        Request::post("/fe/me/ai/credentials/anthropic/validate"),
        Request::get("/fe/me/ai/credentials/anthropic/models"),
        Request::get("/fe/me/ai/settings"),
        Request::put("/fe/me/ai/settings").json(json!({ "monthly_token_limit": 5, "default_provider": "openai" })),
        Request::get("/fe/me/ai/usage"),
        Request::delete(CREDENTIAL),
        Request::get("/admin/ai/limits"),
        Request::put("/admin/ai/limits").json(limits),
    ]
}

#[tokio::test]
async fn only_lets_those_in_who_are_signed_in_to_the_pages() {
    let server = AiServer::start("rbms_ai_guards").await;
    let session = owner(&server).await;
    for (index, request) in requests().into_iter().enumerate() {
        for refused in [
            request.clone(),
            request.clone().token(OWNER_TOKEN),
            request.clone().session("unknown"),
            request.clone().header("cookie", &format!("__Host-iidx.session={session}")),
        ] {
            let answer = send(&server, refused).await;
            assert_eq!((answer.status, answer.code()), (401, "UNAUTHORIZED"), "{index}");
        }
        let is_read = [0, 4, 5, 7, 9].contains(&index);
        if !is_read {
            let elsewhere = request.clone().session(&session).header("origin", "https://evil.example.test");
            let answer = server.game.send(&elsewhere).await;
            assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"), "{index}");
        }
        let is_for_administrators = index >= 9;
        let answer = send(&server, request.clone().session("hub-other")).await;
        let expected = if is_for_administrators {
            (403, "FORBIDDEN")
        } else {
            (409, "GAME_ACCOUNT_REQUIRED")
        };
        assert_eq!((answer.status, answer.code()), expected, "{index}");
        if is_for_administrators {
            let page = server.game.sign_in("rbms-user-admin").await;
            for session in [&session, "hub-owner", &page] {
                let answer = send(&server, request.clone().session(session)).await;
                assert_eq!((answer.status, answer.code()), (403, "FORBIDDEN"), "{index}");
            }
        }
    }
    assert!(server.stand_in.take_requests().is_empty());
    server.stop().await;
}

#[tokio::test]
async fn keeps_a_key_without_ever_showing_it() {
    let server = AiServer::start("rbms_ai_key").await;
    let session = owner(&server).await;
    let list = || Request::get("/fe/me/ai/credentials").session(&session);
    assert_eq!(send(&server, list()).await.body, json!({ "success": true, "data": [] }));

    server.stand_in.refuse(401, &json!({ "error": { "message": KEY } }));
    let register = || {
        Request::put(CREDENTIAL)
            .session(&session)
            .json(json!({ "api_key": format!(" {KEY} ") }))
    };
    let answer = send(&server, register()).await;
    assert_eq!((answer.status, answer.code()), (400, "AI_CREDENTIAL_INVALID"));
    assert_eq!(
        answer.body["error"]["details"],
        json!({ "reason": "invalid_key", "provider": "anthropic" })
    );
    assert_eq!(send(&server, list()).await.body["data"], json!([]));

    // The key is right, only not for listing models. Its owner is warned.
    server.stand_in.refuse(403, &json!({}));
    let answer = send(&server, register()).await;
    assert_eq!((answer.status, &answer.body["data"]["last_error_kind"]), (200, &json!("forbidden")));
    server.stand_in.reply_with(&json!({ "data": [{ "id": "claude-a" }] }));
    let answer = send(&server, register()).await;
    assert_eq!(answer.headers["cache-control"], "private, no-store");
    let mut shown = answer.body["data"].clone();
    let times = ["created_at", "last_validated_at"].map(|name| shown.as_object_mut().unwrap().shift_remove(name).unwrap());
    assert!(times.iter().all(|time| time.as_i64().is_some_and(|time| time > 1_700_000_000_000)));
    let expected = json!({ "provider": "anthropic", "key_hint": "6789", "model": null, "last_error_kind": null });
    assert_eq!(shown, expected);

    let choose = |model: &str| Request::patch(CREDENTIAL).session(&session).json(json!({ "model": model }));
    assert_eq!(send(&server, choose("claude-a")).await.body["data"]["model"], "claude-a");
    let models = || Request::get("/fe/me/ai/credentials/anthropic/models").session(&session);
    let expected = json!([{ "id": "claude-a", "label": "claude-a", "structured": null }]);
    assert_eq!(send(&server, models()).await.body["data"], expected);
    let check = || Request::post("/fe/me/ai/credentials/anthropic/validate").session(&session);
    assert_eq!(send(&server, check()).await.body["data"]["model"], "claude-a");

    // Nothing of the key is stored in a form that somebody could read.
    let rows = sqlx::query_scalar!(r#"SELECT CONCAT_WS(' ', credentials, key_hint) AS "row!: String" FROM ai_providers"#);
    let rows = rows.fetch_all(server.game.database()).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].contains(&KEY[..8]));

    server.stand_in.refuse(401, &json!({}));
    assert_eq!(send(&server, models()).await.code(), "AI_CREDENTIAL_INVALID");
    assert_eq!(send(&server, list()).await.body["data"][0]["last_error_kind"], "invalid_key");
    // Another key starts from the beginning.
    server.stand_in.reply_with(&json!({}));
    assert_eq!(send(&server, register()).await.body["data"]["model"], Value::Null);
    server.stop().await;
}

#[tokio::test]
async fn tells_nothing_about_a_key_that_cannot_be_stored() {
    let server = AiServer::start("rbms_ai_not_stored").await;
    let shrink = "ALTER TABLE ai_providers MODIFY credentials varchar(1) NOT NULL";
    sqlx::raw_sql(shrink).execute(server.game.database()).await.unwrap();
    server.stand_in.reply_with(&json!({}));
    let error = server.ai().register("rbms-user-owner", Provider::Openai, KEY).await.unwrap_err();
    let response = axum::response::IntoResponse::into_response(error);
    let report = response.extensions().get::<crate::error::ErrorReport>().unwrap();
    assert_eq!(
        report.description,
        "a key for an AI service could not be stored because of error 1406"
    );
    let answer = read(response).await;
    assert_eq!((answer.status, answer.code()), (500, "INTERNAL_ERROR"));
    assert_eq!(answer.body["error"]["details"], json!({ "reason": "ai_credential_write_failed" }));
    server.stop().await;
}

#[tokio::test]
async fn nobody_reaches_the_key_of_somebody_else() {
    let server = AiServer::start("rbms_ai_others").await;
    server.register("rbms-user-owner", Provider::Anthropic, Some("claude-test")).await;
    let (session, other) = (owner(&server).await, server.game.sign_in("rbms-user-admin").await);
    let delete = |session: &str| Request::delete(CREDENTIAL).session(session);
    for request in [
        Request::patch(CREDENTIAL).json(json!({ "model": "mine" })),
        Request::post("/fe/me/ai/credentials/anthropic/validate"),
        Request::get("/fe/me/ai/credentials/anthropic/models"),
        Request::delete(CREDENTIAL),
    ] {
        let answer = send(&server, request.session(&other)).await;
        assert_eq!((answer.status, answer.code()), (404, "AI_CREDENTIAL_NOT_FOUND"));
        assert_eq!(answer.body["error"]["details"], json!({ "reason": "credential_not_found" }));
    }
    let credentials = server.ai().credentials("rbms-user-owner").await.unwrap();
    assert_eq!(credentials[0].model.as_deref(), Some("claude-test"));
    assert_eq!(send(&server, delete(&session)).await.status, 204);
    assert_eq!(send(&server, delete(&session)).await.status, 404);
    server.stop().await;
}

#[tokio::test]
async fn hands_the_keys_that_it_has_stored_itself_over_to_the_hub() {
    let server = AiServer::start("rbms_ai_former").await;
    let session = owner(&server).await;
    let database = server.game.database();
    let keys = async || server.ai().credentials("rbms-user-owner").await.unwrap();
    server.store_former_key().await;
    server.ai().hand_over_keys(None).await.unwrap();
    let [credential] = &keys().await[..] else {
        panic!("one key was stored")
    };
    assert_eq!(credential.key_hint, "6789");
    assert_eq!(credential.created_at, 1_767_571_200_000);
    server.stand_in.reply_with(&json!({}));
    let check = Request::post("/fe/me/ai/credentials/anthropic/validate").session(&session);
    assert_eq!(send(&server, check).await.status, 200);
    assert_eq!(server.stand_in.take_requests()[0].headers["x-api-key"], KEY);

    // One that was removed does not come back.
    assert_eq!(send(&server, Request::delete(CREDENTIAL).session(&session)).await.status, 204);
    server.ai().hand_over_keys(None).await.unwrap();
    assert_eq!(keys().await, []);

    // What the owner has stored for all applications since then counts.
    sqlx::raw_sql("UPDATE rbms_ai_credential SET moved_at = NULL")
        .execute(database)
        .await
        .unwrap();
    server
        .ai()
        .register("rbms-user-owner", Provider::Anthropic, "made-up-key-newer")
        .await
        .unwrap();
    server.ai().hand_over_keys(None).await.unwrap();
    assert_eq!(keys().await[0].key_hint, "ewer");
    server.stop().await;
}

#[tokio::test]
async fn keeps_keys_only_for_accounts_that_belong_to_a_user_of_the_hub() {
    let server = AiServer::start("rbms_ai_unlinked").await;
    let session = server.game.sign_in("rbms-user-free").await;
    let [list, register, choose, ..] = requests();
    assert_eq!(send(&server, list.session(&session)).await.body["data"], json!([]));
    let answer = send(&server, register.session(&session)).await;
    assert_eq!((answer.status, answer.code()), (409, "HUB_ACCOUNT_REQUIRED"));
    assert_eq!(send(&server, choose.session(&session)).await.code(), "AI_CREDENTIAL_NOT_FOUND");
    assert!(server.stand_in.take_requests().is_empty());

    // A key from before waits until the account is linked.
    let unlink = "UPDATE rbms_account SET user_id = NULL, linked_at = NULL WHERE id = 'rbms-user-owner'";
    sqlx::raw_sql(unlink).execute(server.game.database()).await.unwrap();
    server.store_former_key().await;
    server.ai().hand_over_keys(None).await.unwrap();
    assert_eq!(server.ai().credentials("rbms-user-owner").await.unwrap(), []);
    let link = Request::post("/fe/account/link").session("hub-owner");
    let link = link.json(json!({ "id": "owner", "password": crate::rbms::testing::PASSWORD }));
    assert_eq!(send(&server, link).await.status, 200);
    assert_eq!(server.ai().credentials("rbms-user-owner").await.unwrap()[0].key_hint, "6789");
    server.stop().await;
}

#[tokio::test]
async fn needs_a_key_of_its_own_to_keep_others() {
    let server = GameServer::start("rbms_ai_unconfigured").await;
    let session = server.sign_in("rbms-user-owner").await;
    let [_, register, ..] = requests();
    let answer = server.send(&register.session(&session).on_page()).await;
    assert_eq!((answer.status, answer.code()), (503, "SERVICE_NOT_CONFIGURED"));
    assert_eq!(answer.body["error"]["details"], json!({ "reason": "ai_credential_kek_missing" }));
    assert_eq!(server.send(&Request::get("/fe/me/ai/usage").session(&session)).await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn limits_how_often_keys_are_tried() {
    let server = AiServer::start("rbms_ai_limits").await;
    let session = owner(&server).await;
    server.stand_in.reply_with(&json!({}));
    let register = |provider: &str| {
        let path = format!("/fe/me/ai/credentials/{provider}");
        Request::put(&path).session(&session).json(json!({ "api_key": KEY }))
    };
    // Those that are refused for another reason count too.
    let answer = send(&server, register("gemini")).await;
    assert_eq!((answer.status, answer.code()), (400, "VALIDATION_ERROR"));
    assert_eq!(answer.body["error"]["details"], json!({ "field": "provider" }));
    let check = || Request::post("/fe/me/ai/credentials/anthropic/validate").session(&session);
    for request in [register("anthropic"), check(), check(), check()] {
        assert_eq!(send(&server, request).await.status, 200);
    }
    for request in [register("anthropic"), register("gemini"), check()] {
        let answer = send(&server, request).await;
        assert_eq!((answer.status, answer.code()), (429, "RATE_LIMITED"));
    }
    assert_eq!(server.stand_in.take_requests().len(), 4);
    let models = Request::get("/fe/me/ai/credentials/anthropic/models").session(&session);
    assert_eq!(send(&server, models).await.code(), "AI_OUTPUT_INVALID");

    let large = Request::put("/fe/me/ai/settings")
        .session(&session)
        .json(json!({ "more": "x".repeat(body::AI) }));
    assert_eq!(send(&server, large).await.code(), "IR_PAYLOAD_TOO_LARGE");
    server.stop().await;
}

#[tokio::test]
async fn combines_the_limits_of_everybody_with_those_of_a_player() {
    let server = AiServer::start("rbms_ai_settings").await;
    let session = owner(&server).await;
    let usage = || Request::get("/fe/me/ai/usage").session(&session);
    let limits = async || send(&server, usage()).await.body["data"]["limits"].clone();
    assert_eq!(
        limits().await,
        json!({ "daily_calls": 30, "concurrent_runs": 1, "monthly_token_limit": null })
    );
    let admin = |request: Request| request.session("hub-admin");
    let answer = send(&server, admin(Request::get("/admin/ai/limits"))).await;
    let expected = json!({ "daily_calls": 30, "concurrent_runs": 1, "default_monthly_token_limit": null, "updated_at": null });
    assert_eq!(answer.body["data"], expected);

    let [.., change] = requests();
    let answer = send(&server, admin(change)).await;
    assert_eq!((answer.status, &answer.body["data"]["daily_calls"]), (200, &json!(60)));
    assert!(answer.body["data"]["updated_at"].is_i64());
    let changed_by = sqlx::query_scalar!("SELECT updated_by_account_id FROM rbms_ai_setting");
    assert_eq!(
        changed_by.fetch_one(server.game.database()).await.unwrap().as_deref(),
        Some("rbms-user-admin")
    );
    assert_eq!(
        limits().await,
        json!({ "daily_calls": 60, "concurrent_runs": 2, "monthly_token_limit": 500_000 })
    );

    let setting = || Request::get("/fe/me/ai/settings").session(&session);
    let expected = json!({ "monthly_token_limit": null, "default_provider": null, "updated_at": null });
    assert_eq!(send(&server, setting()).await.body["data"], expected);
    let body = json!({ "monthly_token_limit": 700_000.0, "default_provider": "openai" });
    let answer = send(&server, Request::put("/fe/me/ai/settings").session(&session).json(body)).await;
    assert_eq!(answer.body["data"]["monthly_token_limit"].to_string(), "700000");
    assert_eq!(send(&server, setting()).await.body, answer.body);
    assert_eq!(limits().await["monthly_token_limit"], 700_000);
    server.stop().await;
}

/// Names the field that is refused, as the original does.
async fn field_of<T: serde::de::DeserializeOwned + Validate<Context = ()>>(body: &Value) -> Option<String> {
    let error = parse::<T>(body.to_string().as_bytes()).err()?;
    let answer = read(error).await;
    Some(answer.body["error"]["details"]["field"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn accepts_the_same_bodies_as_the_original() {
    for (input, output) in golden::cases(include_str!("../../../../tools/compare/golden/rbms/ai-body.json")) {
        let body = &input["body"];
        let field = match input["schema"].as_str().unwrap() {
            "aiCredentialPutSchema" => field_of::<NewKey>(body).await,
            "aiCredentialModelSchema" => field_of::<ChosenModel>(body).await,
            "aiUserSettingPutSchema" => field_of::<NewSetting>(body).await,
            _ => field_of::<NewLimits>(body).await,
        };
        assert_eq!(output.as_str(), field.as_deref(), "{input}");
    }
}

#[test]
fn keeps_to_the_limits_that_the_sites_know() {
    assert_agreed("rbms.aiKeyLength", [MIN_KEY_LENGTH, MAX_KEY_LENGTH]);
    assert_agreed("rbms.aiModelLength", MAX_MODEL_LENGTH);
}
