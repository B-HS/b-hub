//! What handlers of this application take from a request. All of these fail in its own words.

use axum::{
    RequestExt,
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Path, Request},
    http::{StatusCode, Uri, request::Parts},
    response::{IntoResponse, Response},
};
use chrono::TimeDelta;
use garde::Validate;
use serde::de::DeserializeOwned;
use url::form_urlencoded;

use super::{
    Account, Rbms, address, bearer_token,
    error::{Code, RbmsError, Result},
};
use crate::{
    AppState,
    access::{Action, Resource, allows},
    api_grant,
    auth::User,
    extract::{Actor, Requester, SiteAccount as SignedInAccount, ValidQuery, parse_json},
    site::Site,
    site_session::Visitor,
    time::Timestamp,
};

/// How long after signing in somebody may change what keeps others out.
const FRESH_FOR: TimeDelta = TimeDelta::days(1);
const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

/// A player whose game sent a token.
pub struct GameToken(pub Account);

/// The game account of somebody who is signed in to the pages, either with it or through the hub.
pub struct SiteAccount(pub Account);

/// A player, by the token of the game or by the session of a page. A token that does not work is not replaced by a session.
pub struct Player(pub Account);

/// An administrator of the hub who is signed in to the pages.
#[allow(dead_code, reason = "only some routes have to know who it is")]
pub struct AdminSession(pub User);

/// An administrator of the hub whose script sent a token of the hub that permits it. The tokens of the game never expire and lie in a
/// file, so they do not count here.
pub struct AdminToken(pub User);

/// Somebody who is signed in to the pages through the hub, even without a game account. Their page may say which user of the hub it was
/// shown to.
pub struct HubSession(pub Visitor);

/// A JSON body that was read and passed its rules.
pub struct RbmsJson<T>(pub T);

/// Query parameters that were read and passed their rules. The last one of several with the same name counts.
pub struct RbmsQuery<T>(pub T);

/// The parameters in the path. What cannot be read does not exist.
pub struct RbmsPath<T>(pub T);

impl Rbms {
    /// Finds whose token a request has. Only `UNAUTHORIZED` makes the game forget it.
    async fn account_of_token(&self, parts: &Parts) -> Result<Option<Account>> {
        let Some(token) = bearer_token(&parts.headers) else {
            return Ok(None);
        };
        Ok(Some(self.accounts.of_token(&token).await?.ok_or(Code::Unauthorized)?))
    }

    /// The game account of an administrator, which is what the tables remember about who changed something.
    pub async fn account_of_admin(&self, admin: &User) -> Result<Option<Account>> {
        Ok(self.accounts.of_user(&admin.id).await?)
    }
}

impl HubSession {
    /// Only somebody who has just proved who they are may take an account away from the user it is linked to.
    pub fn require_fresh(&self) -> Result<()> {
        if Timestamp::now() - self.0.signed_in_at < FRESH_FOR {
            Ok(())
        } else {
            Err(Code::SessionNotFresh.into())
        }
    }
}

fn require_admin(user: User) -> Result<User> {
    if allows(user.role.as_deref(), Resource::Rbms, Action::Write) {
        Ok(user)
    } else {
        Err(Code::Forbidden.into())
    }
}

/// Finds who is signed in to the pages. Without a cookie that is nobody, wherever the request came from, and a game that has lost its
/// token is told so.
async fn signed_in(parts: &mut Parts, state: &AppState) -> Result<SignedInAccount<Rbms>, Response> {
    let address = address(state).map_err(IntoResponse::into_response)?;
    if address.session_cookie().read(&parts.headers).is_none() {
        return Err(RbmsError::from(Code::Unauthorized).into_response());
    }
    <SignedInAccount<Rbms> as FromRequestParts<AppState>>::from_request_parts(parts, state).await
}

impl FromRequestParts<AppState> for GameToken {
    type Rejection = RbmsError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let account = state.apps.rbms.account_of_token(parts).await?;
        account.map(Self).ok_or_else(|| Code::Unauthorized.into())
    }
}

impl FromRequestParts<AppState> for SiteAccount {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let found = signed_in(parts, state).await?;
        let account = found
            .account
            .ok_or_else(|| RbmsError::from(Code::GameAccountRequired).into_response())?;
        Ok(Self(account))
    }
}

impl FromRequestParts<AppState> for Player {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let account = state.apps.rbms.account_of_token(parts).await;
        if let Some(account) = account.map_err(IntoResponse::into_response)? {
            return Ok(Self(account));
        }
        let SiteAccount(account) = SiteAccount::from_request_parts(parts, state).await?;
        Ok(Self(account))
    }
}

impl FromRequestParts<AppState> for HubSession {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let found = signed_in(parts, state).await?;
        let refuse = |code: Code| RbmsError::from(code).into_response();
        let visitor = found.signed_in.into_visitor().ok_or_else(|| refuse(Code::Forbidden))?;
        if visitor.is_replaced(Site::Rbms, &parts.headers) {
            return Err(refuse(Code::ViewerChanged));
        }
        Ok(Self(visitor))
    }
}

impl FromRequestParts<AppState> for AdminSession {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let HubSession(visitor) = HubSession::from_request_parts(parts, state).await?;
        require_admin(visitor.user).map(Self).map_err(IntoResponse::into_response)
    }
}

impl FromRequestParts<AppState> for AdminToken {
    type Rejection = RbmsError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let token = bearer_token(&parts.headers).ok_or(Code::Unauthorized)?;
        let program = state.api_tokens.authenticate(&token).await?.ok_or(Code::Unauthorized)?;
        Actor::identify(&parts.extensions, &program.user);
        // Administrators have no limit, and nobody else gets further than this.
        let requester = Requester::from(program);
        requester.require(api_grant::RBMS).map_err(|_| Code::Forbidden)?;
        Ok(Self(requester.user))
    }
}

impl<T: DeserializeOwned + Validate<Context = ()>> FromRequest<AppState> for RbmsJson<T> {
    type Rejection = RbmsError;

    async fn from_request(request: Request, _: &AppState) -> Result<Self> {
        read_json(request).await.map(Self)
    }
}

impl<T: DeserializeOwned + Validate<Context = ()>> FromRequestParts<AppState> for RbmsQuery<T> {
    type Rejection = RbmsError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let mut last = parts.clone();
        last.uri = last_of_each(parts.uri.query().unwrap_or_default())?;
        let ValidQuery(query) = ValidQuery::from_request_parts(&mut last, state).await?;
        Ok(Self(query))
    }
}

impl<T: DeserializeOwned + Send> FromRequestParts<AppState> for RbmsPath<T> {
    type Rejection = RbmsError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let path = Path::from_request_parts(parts, state).await;
        path.map(|Path(path)| Self(path)).map_err(|_| Code::NotFound.into())
    }
}

/// Reads a body up to the limit of its route. Handlers that count requests do that before, so that nobody can send as many bodies as
/// they like.
pub async fn read_json<T: DeserializeOwned + Validate<Context = ()>>(request: Request) -> Result<T> {
    parse(&read_body(request).await?)
}

/// Reads a body like [`read_json`], for those that are so large that they have to be parsed in the background.
pub async fn read_body(request: Request) -> Result<Bytes> {
    request.extract::<Bytes, _>().await.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Code::IrPayloadTooLarge.into()
        } else {
            RbmsError::invalid("body", "the body could not be received")
        }
    })
}

pub fn parse<T: DeserializeOwned + Validate<Context = ()>>(body: &[u8]) -> Result<T> {
    Ok(parse_json(body.strip_prefix(BYTE_ORDER_MARK).unwrap_or(body))?)
}

fn last_of_each(query: &str) -> Result<Uri> {
    let mut last: Vec<(String, String)> = Vec::new();
    for (name, value) in form_urlencoded::parse(query.as_bytes()).into_owned() {
        match last.iter_mut().find(|(other, _)| *other == name) {
            Some((_, kept)) => *kept = value,
            None => last.push((name, value)),
        }
    }
    let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(last).finish();
    format!("/?{query}")
        .parse()
        .map_err(|_| RbmsError::invalid("body", "the query cannot be read"))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::rbms::testing::{FREE_TOKEN, GameServer, Request, read};

    #[derive(Debug, Deserialize, Validate)]
    struct Item {
        #[garde(length(min = 1))]
        long_name: String,
    }

    #[derive(Debug, Deserialize, Validate)]
    struct List {
        #[garde(dive)]
        some_items: Vec<Item>,
    }

    #[tokio::test]
    async fn names_the_first_mistake_like_the_original() {
        for (body, field) in [
            (
                r#"{ "some_items": [{ "long_name": "a" }, { "long_name": "" }, { "long_name": "" }] }"#,
                "some_items.1.long_name",
            ),
            (r#"{ "some_items": [{ "long_name": "a" }, {}] }"#, "some_items.1.long_name"),
            (r#"{ "some_items": [{ "long_name": 1 }] }"#, "some_items.0.long_name"),
            (r#"{ "some_items": 1 }"#, "some_items"),
            ("{}", "some_items"),
            ("[]", "body"),
            ("null", "body"),
            ("{", "body"),
            ("", "body"),
        ] {
            let answer = read(parse::<List>(body.as_bytes()).unwrap_err()).await;
            assert_eq!(answer.status, 400, "{body}");
            assert_eq!(answer.body["error"]["code"], "VALIDATION_ERROR");
            assert_eq!(answer.body["error"]["details"]["field"], field, "{body}");
        }
        let marked = [BYTE_ORDER_MARK, br#"{ "some_items": [] }"#].concat();
        assert!(parse::<List>(&marked).unwrap().some_items.is_empty());
    }

    async fn extract<T: FromRequestParts<AppState>>(server: &GameServer, request: Request) -> Result<T, String> {
        let mut parts = request.parts();
        match T::from_request_parts(&mut parts, &server.server.state).await {
            Ok(extracted) => Ok(extracted),
            Err(refusal) => Err(read(refusal).await.code().to_owned()),
        }
    }

    #[tokio::test]
    async fn only_the_hub_makes_somebody_an_administrator() {
        let server = GameServer::start("rbms_guards").await;
        let request = || Request::get("/admin/builds");
        // The account is linked to an administrator, but its password and its tokens prove nothing about them.
        let page = server.sign_in("rbms-user-admin").await;
        let game_token = "rbms_token-of-the-admin";
        for (request, session, token) in [
            (request(), Some("UNAUTHORIZED"), Some("UNAUTHORIZED")),
            (request().session(&page), Some("FORBIDDEN"), Some("UNAUTHORIZED")),
            (request().token(game_token), Some("UNAUTHORIZED"), Some("UNAUTHORIZED")),
            (request().session("hub-owner"), Some("FORBIDDEN"), Some("UNAUTHORIZED")),
            (request().token("hub-owner"), Some("UNAUTHORIZED"), Some("FORBIDDEN")),
            (request().session("hub-admin"), None, Some("UNAUTHORIZED")),
            (request().token("hub-admin"), Some("UNAUTHORIZED"), None),
        ] {
            assert_eq!(extract::<AdminSession>(&server, request.clone()).await.err().as_deref(), session);
            assert_eq!(extract::<AdminToken>(&server, request).await.err().as_deref(), token);
        }
        let AdminSession(admin) = extract(&server, request().session("hub-admin")).await.ok().unwrap();
        let account = server.rbms().account_of_admin(&admin).await.unwrap().unwrap();
        assert_eq!(account.id, "rbms-user-admin");
        server.stop().await;
    }

    #[tokio::test]
    async fn a_token_counts_more_than_a_session() {
        let server = GameServer::start("rbms_player_guard").await;
        let page = server.sign_in("rbms-user-owner").await;
        let request = || Request::get("/auth/me").session(&page);
        let player = async |request| extract::<Player>(&server, request).await.map(|Player(account)| account.login_id);
        assert_eq!(player(request()).await.as_deref(), Ok("owner"));
        assert_eq!(player(request().token(FREE_TOKEN)).await.as_deref(), Ok("Kuro_neko"));
        assert_eq!(player(request().token("rbms_unknown")).await, Err("UNAUTHORIZED".to_owned()));
        assert_eq!(
            extract::<GameToken>(&server, request()).await.err().as_deref(),
            Some("UNAUTHORIZED")
        );
        let only_token = Request::get("/auth/me").token(FREE_TOKEN);
        assert_eq!(
            extract::<SiteAccount>(&server, only_token).await.err().as_deref(),
            Some("UNAUTHORIZED")
        );
        server.stop().await;
    }

    #[test]
    fn keeps_the_last_of_several_parameters() {
        let uri = last_of_each("limit=1&a=%ED%95%9C&limit=2&a=b+c").unwrap();
        assert_eq!(uri.query(), Some("limit=2&a=b+c"));
        assert_eq!(last_of_each("").unwrap().query(), Some(""));
    }
}
