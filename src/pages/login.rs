use axum::{
    Extension, Router,
    extract::{Path, RawQuery, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{LOCATION, SET_COOKIE},
    },
    response::{AppendHeaders, IntoResponse, Response},
    routing::get,
};
use better_auth_port::{Auth, ProviderId, SignInRequest};
use maud::html;
use percent_encoding::utf8_percent_encode;

use super::{
    csrf,
    filters::Filters,
    page::{self, Form, Site, card, see_other},
};
use crate::{
    AppState,
    access::{Action, Resource},
    error::{AppError, Result},
    extract::CurrentUser,
    uri::COMPONENT,
};

pub fn router(site: Site) -> Router<AppState> {
    Router::new()
        .route("/theme", get(choose_theme))
        .route("/login", get(show))
        .route("/login/social/{provider}", get(sign_in))
        .route("/login/logout", get(sign_out).post(sign_out_with_form))
        .layer(Extension(site))
}

async fn choose_theme(Extension(site): Extension<Site>, RawQuery(query): RawQuery) -> Response {
    page::choose_theme(site, &Filters::parse(query.as_deref()))
}

fn next_page(site: Site, query: Option<&str>) -> String {
    let filters = Filters::parse(query);
    site.own_path(filters.text("next"), site.root()).to_owned()
}

async fn show(
    Extension(site): Extension<Site>,
    State(csrf): State<csrf::Csrf>,
    user: Option<CurrentUser>,
    RawQuery(query): RawQuery,
) -> Response {
    let next = next_page(site, query.as_deref());
    if user
        .as_ref()
        .is_some_and(|user| site == Site::Manage || user.can(Resource::Dashboard, Action::Read))
    {
        return see_other(&next);
    }
    let sign_in = |provider: &str| {
        let next = utf8_percent_encode(&next, COMPONENT);
        format!("{}/login/social/{provider}?next={next}", site.root())
    };
    let content = html! {
        div.login-title { (site.brand()) }
        @if let Some(CurrentUser(user)) = user {
            p.login-sub { (user.email) " 계정에는 어드민 권한이 없습니다. 다른 계정으로 로그인해 주세요." }
            form method="post" action="/admin/login/logout" {
                input type="hidden" name=(csrf::FIELD) value=(csrf.token(&user.id));
                button.btn.outline type="submit" { "로그아웃" }
            }
        } @else {
            p.login-sub {
                (match site {
                    Site::Admin => "관리자 계정으로 로그인해 주세요.",
                    Site::Manage => "계정으로 로그인해 주세요.",
                })
            }
            a.btn href=(sign_in("google")) { "Google 로그인" }
            a.btn.outline href=(sign_in("github")) { "GitHub 로그인" }
        }
        a.btn.ghost href="/" { "홈으로" }
    };
    card(site, &format!("{} Login · hyun-hub", site.name()), &content).into_response()
}

fn login_page(site: Site) -> String {
    format!("{}/login", site.root())
}

async fn sign_in(
    Extension(site): Extension<Site>,
    State(auth): State<Auth>,
    Path(provider): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    let provider = match provider.as_str() {
        "google" => ProviderId::Google,
        "github" => ProviderId::Github,
        _ => return see_other(&login_page(site)),
    };
    let request = SignInRequest {
        provider,
        callback_url: Some(next_page(site, query.as_deref())),
        new_user_callback_url: None,
        error_callback_url: None,
        scopes: Vec::new(),
        login_hint: None,
    };
    match auth.begin_sign_in(request).await {
        Ok(sign_in) => (
            StatusCode::FOUND,
            [(LOCATION, HeaderValue::from_str(sign_in.url.as_str()).expect("addresses are valid"))],
            [(SET_COOKIE, sign_in.cookie)],
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "signing in could not be started");
            see_other(&login_page(site))
        }
    }
}

async fn sign_out(Extension(site): Extension<Site>, State(auth): State<Auth>, headers: HeaderMap) -> Result<Response> {
    let cookies = auth.sign_out(&headers).await.map_err(AppError::from)?;
    let cookies = AppendHeaders(cookies.map(|cookie| (SET_COOKIE, cookie)));
    Ok((StatusCode::FOUND, [(LOCATION, login_page(site))], cookies).into_response())
}

/// Signs out whoever sent the form. Those who are already signed out are only sent on.
async fn sign_out_with_form(
    site: Extension<Site>,
    auth: State<Auth>,
    headers: HeaderMap,
    user: Option<CurrentUser>,
    form: Result<Form, Response>,
) -> Result<Response> {
    match form {
        Err(rejection) if user.is_some() => Ok(rejection),
        _ => sign_out(site, auth, headers).await,
    }
}
