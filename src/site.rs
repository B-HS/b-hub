use std::{sync::Arc, time::Duration};

use axum::{
    extract::FromRef,
    http::{HeaderMap, HeaderValue, header::ORIGIN},
    response::Response,
};
use percent_encoding::{percent_decode_str, utf8_percent_encode};
use serde::Serialize;
use strum::{EnumIter, EnumString, IntoEnumIterator, IntoStaticStr};
use url::{Position, Url, form_urlencoded};

use crate::{
    AppState,
    auth::HostCookie,
    config::AppConfigs,
    error::{AppError, Result},
    site_session::{SignedIn, Visitor},
    token,
    uri::COMPONENT,
};

/// How long visitors may take to sign in.
pub const SIGN_IN_LIFETIME: Duration = Duration::from_mins(10);
pub const HOME: &str = "/";
/// What pages begin with whose language is not the default one of the sites.
const LANGUAGE_PREFIXES: [&str; 2] = ["/en", "/ja"];

/// The sites whose users sign in with the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, EnumString, IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
pub enum Site {
    Trip,
    Iidx,
    Rbms,
    Lazy,
}

impl Site {
    pub fn name(self) -> &'static str {
        self.into()
    }

    /// Whether browsers send the session of the hub to this site, because it is below the domain that shares it.
    pub const fn shares_hub_session(self) -> bool {
        matches!(self, Self::Trip)
    }

    const fn default_address(self) -> &'static str {
        match self {
            Self::Trip => "https://trip.gumyo.net",
            Self::Iidx => "https://iidx.hyns.dev",
            Self::Rbms => "https://bms.hyuns.uk",
            Self::Lazy => "https://lazy.seok.dev",
        }
    }

    const fn callback_path(self) -> &'static str {
        match self {
            Self::Lazy => "/auth/github/callback",
            Self::Trip | Self::Iidx | Self::Rbms => "/api/auth/callback",
        }
    }

    /// The page that explains why nobody was signed in. Without one, visitors return to where they started.
    const fn failure_path(self) -> Option<&'static str> {
        match self {
            Self::Trip | Self::Rbms => Some("/login"),
            Self::Iidx | Self::Lazy => None,
        }
    }

    const fn cookie_names(self) -> (&'static str, &'static str) {
        match self {
            Self::Trip => ("trip.session", "trip.sso"),
            Self::Iidx => ("iidx.session", "iidx.sso"),
            Self::Rbms => ("rbms.session", "rbms.sso"),
            Self::Lazy => ("lazy.session", "lazy.sso"),
        }
    }
}

/// What an application adds to signing in at its site.
pub trait SiteApp: FromRef<AppState> + Clone + Send + Sync + 'static {
    const SITE: Site;
    /// Whether requests that change something may come without an origin, as those of the server of a site do. Browsers always
    /// name one.
    const ALLOWS_MISSING_ORIGIN: bool = false;
    /// What the site is told about whoever is signed in.
    type Shown: Serialize;

    /// Returns nothing if the site has to treat them like nobody, as when their account is gone.
    fn show(&self, signed_in: &SignedIn) -> impl Future<Output = Result<Option<Self::Shown>>> + Send;

    /// Prepares the application for somebody who signs in with the hub, maybe for the first time. Returns the path of a page that they
    /// have to see before the one that they asked for. That one is added to its address as `next`.
    fn welcome(&self, visitor: &Visitor) -> impl Future<Output = Result<Option<&'static str>>> + Send;

    /// Words a failure for the clients of the application.
    fn answer(error: AppError) -> Response;

    /// Words why a request does not count as one of the visitor.
    fn refuse(refusal: Refusal) -> Response {
        Self::answer(refusal.into())
    }
}

/// An application with accounts of its own, which people without one at the hub sign in to as well.
pub trait AccountApp: SiteApp {
    type Account: Send;

    /// Finds the account of a user of the hub, or the one with the id. If its user is banned, nobody has the account.
    fn account_of(&self, signed_in: &SignedIn) -> impl Future<Output = Result<Option<Self::Account>>> + Send;
}

/// Why a request does not count as one of a visitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It would change something, and does not come from the site itself.
    ForeignOrigin,
    SignedOut,
    /// It would change something in the name of somebody else, whom an administrator only looks at the site as.
    Impersonating,
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::SignedOut => Self::Unauthorized,
            Refusal::ForeignOrigin | Refusal::Impersonating => Self::Forbidden,
        }
    }
}

/// Where a site is. Its addresses are only ever made here and never from what a request claims.
#[derive(Clone, Debug)]
pub struct SiteAddress {
    pub site: Site,
    url: Url,
}

/// What a browser remembers while its user signs in, next to what the address says.
#[derive(Debug, PartialEq, Eq)]
pub struct PendingSignIn {
    pub state: String,
    pub verifier: String,
    /// The path that the visitor asked for.
    pub next: String,
}

/// The sites whose settings could be read.
#[derive(Clone)]
pub struct Sites(Arc<[SiteAddress]>);

impl Sites {
    pub fn new(apps: &AppConfigs) -> Self {
        let addresses = Site::iter().filter_map(|site| {
            let configured = match site {
                Site::Trip => apps.trip.as_ref().ok()?.public_url.clone(),
                Site::Iidx => apps.iidx.as_ref().ok()?.public_url.clone(),
                Site::Rbms => apps.rbms.as_ref().ok()?.public_url.clone(),
                Site::Lazy => apps.lazy.as_ref().ok()?.public_url.clone(),
            };
            Some(SiteAddress {
                site,
                url: configured.unwrap_or_else(|| site.default_address().parse().expect("the addresses of the sites are valid")),
            })
        });
        Self(addresses.collect())
    }

    pub fn at(&self, site: Site) -> Option<&SiteAddress> {
        self.0.iter().find(|address| address.site == site)
    }
}

impl SiteAddress {
    /// Turns the path that a visitor asked for into an address of the site, without the reason why they could not sign in before.
    /// Everything else leads to its first page.
    pub fn page(&self, path: Option<&str>) -> Url {
        path.and_then(|path| self.own_page(path)).unwrap_or_else(|| self.join(HOME))
    }

    fn own_page(&self, path: &str) -> Option<Url> {
        let page = self.url.join(path).ok().filter(|_| is_page_path(path))?;
        (page.origin() == self.url.origin()).then(|| without_error(page))
    }

    /// The page to see before another one, which it has to lead to, in the same language. Whoever asked for the first one itself gets it
    /// as they did, unless it would lead them to another site or to itself again.
    pub fn page_before(&self, first: &str, next: &str) -> Url {
        let next = self.page(Some(next));
        let mut first = self.join(&format!("{}{first}", language_prefix(&next)));
        if first.path() == next.path() {
            let leads_on = |path: &str| self.own_page(path).is_some_and(|page| page.path() != first.path());
            let is_sound = next.query_pairs().all(|(name, path)| name != "next" || leads_on(&path));
            return if is_sound { next } else { first };
        }
        first
            .query_pairs_mut()
            .append_pair("next", &next[Position::BeforePath..Position::AfterQuery]);
        first
    }

    /// Where the hub sends visitors who have signed in.
    pub fn callback(&self) -> Url {
        self.join(self.site.callback_path())
    }

    /// The page on which visitors read why they are not signed in. It finds the reason in its address, as `error`. They can try again
    /// from there, so it keeps where they wanted to go.
    pub fn failure_page(&self, next: Option<&str>) -> Url {
        let next = self.page(next);
        let Some(path) = self.site.failure_path() else { return next };
        let language = language_prefix(&next);
        let next = &next[Position::BeforePath..Position::AfterQuery];
        if [HOME, language].contains(&next) {
            self.join(&format!("{language}{path}"))
        } else {
            self.page_before(path, next)
        }
    }

    /// Where visitors go whom the hub cannot sign in and knows nothing else about.
    pub fn handover_failure_page(&self) -> Url {
        if self.site.shares_hub_session() {
            self.failure_page(None)
        } else {
            self.callback()
        }
    }

    /// Whether a request comes from a page of this site. It has to be the very same origin, and `null` is none.
    pub fn is_origin_of(&self, headers: &HeaderMap, allows_missing: bool) -> bool {
        match headers.get(ORIGIN) {
            Some(origin) => origin
                .to_str()
                .is_ok_and(|origin| origin == self.url.origin().ascii_serialization()),
            None => allows_missing,
        }
    }

    pub fn session_cookie(&self) -> HostCookie {
        self.cookie(self.site.cookie_names().0)
    }

    /// What the session of a request is stored under, for changes that spare it.
    pub fn session_hash(&self, headers: &HeaderMap) -> Option<String> {
        self.session_cookie().read(headers).map(|token| token::hash(&token))
    }

    pub fn remember(&self, pending: &PendingSignIn) -> HeaderValue {
        let PendingSignIn { state, verifier, next } = pending;
        let value = format!("{state}.{verifier}.{}", utf8_percent_encode(next, COMPONENT));
        self.pending_cookie().set(&value, SIGN_IN_LIFETIME)
    }

    pub fn pending(&self, headers: &HeaderMap) -> Option<PendingSignIn> {
        let value = self.pending_cookie().read(headers)?;
        let mut parts = value.splitn(3, '.');
        let (state, verifier, next) = (parts.next()?, parts.next()?, parts.next()?);
        Some(PendingSignIn {
            state: state.to_owned(),
            verifier: verifier.to_owned(),
            next: percent_decode_str(next).decode_utf8().ok()?.into_owned(),
        })
    }

    pub fn forget_pending(&self) -> HeaderValue {
        self.pending_cookie().expire()
    }

    fn pending_cookie(&self) -> HostCookie {
        self.cookie(self.site.cookie_names().1)
    }

    fn cookie(&self, name: &'static str) -> HostCookie {
        HostCookie::new(name, self.url.scheme() == "https")
    }

    fn join(&self, path: &str) -> Url {
        self.url.join(path).expect("paths can follow the addresses of the sites")
    }
}

/// Accepts paths with everything that browsers write in them. They read `//host` and `/\host` as other servers, and skip control
/// characters.
pub fn is_page_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    let lowercase = rest.to_ascii_lowercase();
    !rest.contains(|character: char| character == '\\' || character.is_control())
        && !["/", "%2f", "%5c"].iter().any(|prefix| lowercase.starts_with(prefix))
}

/// What the paths of the pages in the language of this one begin with.
fn language_prefix(page: &Url) -> &'static str {
    let is_prefix = |prefix: &&str| {
        let rest = page.path().strip_prefix(prefix);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    LANGUAGE_PREFIXES.into_iter().find(is_prefix).unwrap_or_default()
}

/// Removes the reason why nobody was signed in from an address. The rest stays as it was written.
pub fn without_error(mut address: Url) -> Url {
    let is_error = |pair: &&str| form_urlencoded::parse(pair.as_bytes()).any(|(name, _)| name == "error");
    let query = address.query().unwrap_or_default();
    if query.split('&').any(|pair| is_error(&pair)) {
        let kept = query.split('&').filter(|pair| !is_error(pair)).collect::<Vec<_>>().join("&");
        address.set_query(Some(kept.as_str()).filter(|kept| !kept.is_empty()));
    }
    address
}

#[cfg(test)]
mod tests {
    use axum::http::header::COOKIE;

    use super::*;
    use crate::ConfigError;

    fn sites() -> Sites {
        Sites::new(&AppConfigs::default())
    }

    #[test]
    fn stays_on_the_site() {
        for site in Site::iter() {
            let sites = sites();
            let address = sites.at(site).unwrap();
            let home = address.page(None);
            assert_eq!((home.path(), home.query()), ("/", None));
            for path in [
                "",
                "table",
                "//evil.test",
                "/\\evil.test",
                ".evil.test",
                "@evil.test",
                "https://evil.test",
                "https:evil.test",
                "javascript:alert(1)",
                "/%2Fevil.test",
                "/%5cevil.test",
                "/a\n//evil.test",
                "/\t/evil.test",
            ] {
                assert_eq!(address.page(Some(path)), home, "{path}");
            }
            for path in ["/table", "/a/..//evil.test", "/trips?tab=1&next=%2Fa", "/@evil.test", "/.evil.test"] {
                assert_eq!(address.page(Some(path)).origin(), home.origin(), "{path}");
            }
            for (path, page) in [
                ("/table?a=1", "table?a=1"),
                ("/table?q=a,b:c", "table?q=a,b:c"),
                ("/song/~x(1)!", "song/~x(1)!"),
                ("/table?q=한글 a", "table?q=%ED%95%9C%EA%B8%80%20a"),
                ("/table?q=%ED%95%9C+b", "table?q=%ED%95%9C+b"),
                ("/table?error=old", "table"),
                ("/table?a=%2F&error=old&b&%65rror=x", "table?a=%2F&b"),
                ("/table?errors=1&a=error", "table?errors=1&a=error"),
            ] {
                assert_eq!(address.page(Some(path)).as_str(), format!("{home}{page}"));
            }
        }
    }

    #[test]
    fn leads_from_one_page_to_the_next() {
        let sites = sites();
        let iidx = sites.at(Site::Iidx).unwrap();
        for (next, expected) in [
            ("/import", "/connect?next=%2Fimport"),
            ("/table?a=1&b=2", "/connect?next=%2Ftable%3Fa%3D1%26b%3D2"),
            ("//evil.test", "/connect?next=%2F"),
            ("/connect?next=%2Fimport", "/connect?next=%2Fimport"),
            ("/connect?next=//evil.test", "/connect"),
            ("/en", "/en/connect?next=%2Fen"),
            ("/ja/table", "/ja/connect?next=%2Fja%2Ftable"),
            ("/en/connect?next=%2Fen%2Fimport", "/en/connect?next=%2Fen%2Fimport"),
            ("/en/connect?next=//evil.test", "/en/connect"),
            ("/enter", "/connect?next=%2Fenter"),
        ] {
            let page = iidx.page_before("/connect", next);
            assert_eq!(page.as_str(), format!("https://iidx.hyns.dev{expected}"));
        }
    }

    #[test]
    fn says_what_went_wrong_where_the_site_expects_it() {
        let sites = sites();
        let [trip, rbms, iidx] = [Site::Trip, Site::Rbms, Site::Iidx].map(|site| sites.at(site).unwrap());
        for (next, expected) in [
            (None, "/login"),
            (Some("/"), "/login"),
            (Some("//evil.test"), "/login"),
            (Some("https://evil.test/a"), "/login"),
            (Some("/trips?tab=1&error=old"), "/login?next=%2Ftrips%3Ftab%3D1"),
            (Some("/a?next=//evil.test"), "/login?next=%2Fa%3Fnext%3D%2F%2Fevil.test"),
            (Some("/login?next=%2Fa"), "/login?next=%2Fa"),
            (Some("/login"), "/login"),
            (Some("/login?next=//evil.test"), "/login"),
            (Some("/login?next=https://evil.test"), "/login"),
            (Some("/login?next=%2F%5Cevil.test"), "/login"),
            (Some("/login?next=%2Fa&%6eext=%2F%2Fevil.test"), "/login"),
            (Some("/login?next=%2Flogin%3Fnext%3D%2F%2Fevil.test"), "/login"),
            (Some("/en"), "/en/login"),
            (Some("/en?error=old"), "/en/login"),
            (Some("/en/folders"), "/en/login?next=%2Fen%2Ffolders"),
            (Some("/ja/login?next=%2Fja%2Ffolders"), "/ja/login?next=%2Fja%2Ffolders"),
            (Some("/ja/login?next=//evil.test"), "/ja/login"),
            (Some("/en//evil.test"), "/en/login?next=%2Fen%2F%2Fevil.test"),
            (Some("/english"), "/login?next=%2Fenglish"),
        ] {
            for (site, address) in [(trip, "https://trip.gumyo.net"), (rbms, "https://bms.hyuns.uk")] {
                assert_eq!(site.failure_page(next).as_str(), format!("{address}{expected}"), "{next:?}");
            }
        }
        // It has no page of its own for that, so visitors return to where they started.
        for (next, expected) in [
            ("/table?tab=1", "/table?tab=1"),
            ("/en/connect?next=%2Fen%2Fimport", "/en/connect?next=%2Fen%2Fimport"),
            ("//evil.test", "/"),
        ] {
            assert_eq!(iidx.failure_page(Some(next)).as_str(), format!("https://iidx.hyns.dev{expected}"));
        }
    }

    #[test]
    fn only_trusts_the_very_same_origin() {
        let sites = sites();
        let iidx = sites.at(Site::Iidx).unwrap();
        let from = |origin: &str| HeaderMap::from_iter([(ORIGIN, origin.parse().unwrap())]);
        assert!(iidx.is_origin_of(&from("https://iidx.hyns.dev"), false));
        for origin in [
            "null",
            "",
            "https://evil.gumyo.net",
            "https://hyns.dev",
            "https://a.iidx.hyns.dev",
            "http://iidx.hyns.dev",
            "https://iidx.hyns.dev:8443",
            "https://iidx.hyns.dev.evil.test",
        ] {
            assert!(!iidx.is_origin_of(&from(origin), true), "{origin}");
        }
        assert!(iidx.is_origin_of(&HeaderMap::new(), true));
        assert!(!iidx.is_origin_of(&HeaderMap::new(), false));
    }

    #[test]
    fn remembers_who_began_to_sign_in() {
        let sites = sites();
        let iidx = sites.at(Site::Iidx).unwrap();
        let pending = PendingSignIn {
            state: "s".to_owned(),
            verifier: "v".to_owned(),
            next: "/a.b?c=1&d=%2Fe".to_owned(),
        };
        let cookie = iidx.remember(&pending);
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("__Host-iidx.sso="), "{cookie}");
        assert!(!cookie.contains("Domain"), "{cookie}");
        let headers = HeaderMap::from_iter([(COOKIE, cookie.split(';').next().unwrap().parse().unwrap())]);
        assert_eq!(iidx.pending(&headers), Some(pending));
        assert_eq!(sites.at(Site::Rbms).unwrap().pending(&headers), None);
    }

    #[test]
    fn uses_the_addresses_that_are_configured() {
        let mut apps = AppConfigs::default();
        apps.iidx.as_mut().unwrap().public_url = Some("http://localhost:3000".parse().unwrap());
        apps.trip = Err(ConfigError::Invalid("TRIP_PUBLIC_URL"));
        let sites = Sites::new(&apps);
        assert!(sites.at(Site::Trip).is_none());
        let iidx = sites.at(Site::Iidx).unwrap();
        assert_eq!(iidx.callback().as_str(), "http://localhost:3000/api/auth/callback");
        let cookie = iidx.session_cookie().expire();
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("iidx.session=;") && !cookie.contains("Secure"), "{cookie}");
        assert_eq!(
            sites.at(Site::Lazy).unwrap().callback().as_str(),
            "https://lazy.seok.dev/auth/github/callback"
        );
    }
}
