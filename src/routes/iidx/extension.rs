use axum::{
    extract::State,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{
    iidx::{Identity, Iidx, IidxError, extract::IidxViewer},
    response::Success,
};

#[derive(Serialize)]
struct Session {
    user: Option<Identity>,
}

/// Tells the browser extension who is signed in before it hands records over. Its published versions ask for this address.
pub async fn session(State(iidx): State<Iidx>, viewer: Option<IidxViewer>) -> Response {
    let identified = match viewer {
        Some(viewer) => iidx.identify(&viewer.account).await.map(Some),
        None => Ok(None),
    };
    match identified {
        Ok(user) => Success(Session { user }).into_response(),
        Err(IidxError::Other(error)) => IidxError::AuthUnavailable(error.into()).into_response(),
        Err(error) => error.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::iidx::testing::{IidxServer, OWNER, Request, SOCIAL};

    #[tokio::test]
    async fn tells_the_extension_who_is_signed_in() {
        let server = IidxServer::start("iidx_extension").await;
        let ask = |session: &str| Request::get("/extension/session").session(session);
        let nobody = json!({ "success": true, "data": { "user": null } });
        let answer = server.send(&Request::get("/extension/session")).await;
        assert_eq!((answer.status, &answer.body), (200, &nobody));
        assert_eq!(answer.headers["cache-control"], "private, no-store");
        assert!(!answer.headers.contains_key("access-control-allow-origin"));
        for session in ["unknown", "hub-other"] {
            assert_eq!(server.send(&ask(session)).await.body, nobody, "{session}");
        }
        let page = server.sign_in(OWNER).await;
        let owner = json!({ "success": true, "data": { "user": { "id": OWNER, "name": "주인", "handle": "owner" } } });
        for session in [&page, "hub-owner"] {
            assert_eq!(server.send(&ask(session)).await.body.to_string(), owner.to_string(), "{session}");
        }
        let foreign = Request::get("/extension/session").header("cookie", &format!("__Host-rbms.session={page}"));
        assert_eq!(server.send(&foreign).await.body, nobody);

        // An account that was moved here without a profile gets one, but only once.
        let page = server.sign_in(SOCIAL).await;
        let (first, second) = (ask(&page), ask(&page));
        let (first, second) = tokio::join!(server.send(&first), server.send(&second));
        for answer in [first, second] {
            assert_eq!(answer.body["data"]["user"]["handle"], "user_0a0000000000");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn says_when_nobody_can_know() {
        let server = IidxServer::start("iidx_extension_failure").await;
        let page = server.sign_in(SOCIAL).await;
        server
            .run("UPDATE iidx_profile SET handle = 'user_0a0000000000' WHERE handle = 'free'")
            .await;
        let request = Request::get("/extension/session").session(&page);
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (503, "PROFILE_UNAVAILABLE"));
        server.server.state.app_databases.iidx.close().await;
        let answer = server.send(&request).await;
        assert_eq!((answer.status, answer.code()), (503, "AUTH_UNAVAILABLE"));
        assert_eq!(answer.body["error"]["message"], "인증 서비스를 사용할 수 없습니다.");
        server.stop().await;
    }
}
