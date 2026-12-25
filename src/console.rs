use std::sync::Arc;

use url::{Position, Url};

use crate::{
    PublicUrl,
    signed_state::{is_allowed_redirect, with_parameter},
};

const LOGIN_PATH: &str = "/manage/login";
/// The parts of the site to which its login page returns.
const SECTIONS: [&str; 2] = ["/admin", "/manage"];
const SIGNED_OUT: &str = "UNAUTHORIZED";

/// The site where people manage the hub, which another application serves. Until it is configured, users stay on this server.
#[derive(Clone, Default)]
pub struct Console(Option<Arc<Url>>);

impl Console {
    pub fn new(url: Option<Url>) -> Self {
        Self(url.map(Arc::new))
    }

    /// The address of one of its pages.
    pub fn page(&self, path: &str) -> Option<String> {
        let url = self.0.as_ref()?;
        Some(format!("{}{path}", url.as_str().trim_end_matches('/')))
    }

    /// The page where users learn why they could not sign in.
    pub fn login(&self) -> Option<String> {
        self.page(LOGIN_PATH)
    }

    pub fn contains(&self, url: &Url) -> bool {
        self.0.as_ref().is_some_and(|console| console.origin() == url.origin())
    }

    /// The parsed address, if it is on this site.
    fn find(&self, address: &str) -> Option<Url> {
        Url::parse(address).ok().filter(|url| self.contains(url))
    }

    /// Whether users may be sent to an address that came from a request.
    pub fn may_return_to(&self, address: &str) -> bool {
        self.find(address).is_some() || is_allowed_redirect(address)
    }

    /// Where users return to after they connected an account. Without a valid wish that is one of the pages here, or the hub itself
    /// until there is a console.
    pub fn destination(&self, requested: Option<String>, page: &str, hub: &PublicUrl) -> String {
        requested
            .filter(|address| self.may_return_to(address))
            .or_else(|| self.page(page))
            .unwrap_or_else(|| hub.to(""))
    }

    /// Where users go instead of an address when their session has ended on the way there. Other sites sign users in themselves.
    pub fn detour(&self, address: &str) -> Option<String> {
        let login = self.login()?;
        let Some(page) = self.find(address) else {
            return Some(with_parameter(address, "error", SIGNED_OUT));
        };
        Some(match path_below_section(&page) {
            Some(path) => with_parameter(&login, "next", path),
            None => login,
        })
    }

    /// Tells the page at an address that an account was connected, and other sites also which one.
    /// The console finds the account by itself, so nothing personal has to be in its addresses.
    pub fn connected(&self, address: &str, parameter: &str, account: &str) -> String {
        let connected = with_parameter(address, "success", "true");
        if self.find(address).is_some() {
            connected
        } else {
            with_parameter(&connected, parameter, account)
        }
    }
}

/// What the login page has to know to return to a page. Paths elsewhere are left out, since `//host` would even lead to another site.
fn path_below_section(page: &Url) -> Option<&str> {
    let is_within = |section: &&str| {
        let rest = page.path().strip_prefix(*section);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    SECTIONS
        .iter()
        .any(is_within)
        .then(|| &page[Position::BeforePath..Position::AfterQuery])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console() -> Console {
        Console::new(Some("https://gumyo.net".parse().unwrap()))
    }

    #[test]
    fn has_no_pages_until_it_is_configured() {
        let console = Console::default();
        assert_eq!(console.page("/manage"), None);
        assert_eq!(console.detour("https://mail.gumyo.net/"), None);
        assert!(console.may_return_to("https://mail.gumyo.net/"));
        assert!(!console.may_return_to("https://preview.test/manage"));
    }

    #[test]
    fn keeps_personal_data_out_of_its_addresses() {
        assert_eq!(console().page("/manage").as_deref(), Some("https://gumyo.net/manage"));
        let connected = |address: &str| console().connected(address, "email", "a@b.test");
        assert_eq!(
            connected("https://gumyo.net/manage/mail/accounts?tab=1"),
            "https://gumyo.net/manage/mail/accounts?tab=1&success=true"
        );
        for address in [
            "https://mail.gumyo.net/a",
            "https://gumyo.net.evil.test/a",
            "http://gumyo.net/a",
            "/a",
        ] {
            assert_eq!(connected(address), format!("{address}?success=true&email=a%40b.test"));
        }
    }

    #[test]
    fn returns_users_to_itself_wherever_it_is() {
        let console = Console::new(Some("http://localhost:3400".parse().unwrap()));
        for address in ["http://localhost:3400/manage?tab=1", "https://mail.gumyo.net/", "/manage"] {
            assert!(console.may_return_to(address), "{address}");
        }
        for address in [
            "http://localhost:3000/manage",
            "https://localhost:3400/manage",
            "http://localhost:3400@evil.test/",
            "//localhost:3400/manage",
            "https://evil.test",
            "",
        ] {
            assert!(!console.may_return_to(address), "{address}");
        }
    }

    #[test]
    fn returns_users_to_a_page_of_its_own_unless_they_may_go_elsewhere() {
        let hub = PublicUrl::new(&"https://api.gumyo.net".parse().unwrap());
        let destination = |console: Console, requested: Option<&str>| console.destination(requested.map(str::to_owned), "/manage", &hub);
        let mail = "https://mail.gumyo.net/settings";
        assert_eq!(destination(console(), Some(mail)), mail);
        assert_eq!(destination(Console::default(), Some(mail)), mail);
        for requested in [None, Some("https://evil.test"), Some("//evil.test"), Some("")] {
            assert_eq!(destination(console(), requested), "https://gumyo.net/manage", "{requested:?}");
            assert_eq!(destination(Console::default(), requested), "https://api.gumyo.net", "{requested:?}");
        }
    }

    #[test]
    fn asks_to_sign_in_before_returning() {
        assert_eq!(
            console().detour("https://gumyo.net/manage/mail/accounts?tab=1").as_deref(),
            Some("https://gumyo.net/manage/login?next=%2Fmanage%2Fmail%2Faccounts%3Ftab%3D1")
        );
        assert_eq!(
            console().detour("https://mail.gumyo.net/settings").as_deref(),
            Some("https://mail.gumyo.net/settings?error=UNAUTHORIZED")
        );
    }

    #[test]
    fn asks_the_login_only_to_return_to_its_sections() {
        let detour = |path: &str| console().detour(&format!("https://gumyo.net{path}")).unwrap();
        for (path, next) in [
            ("/admin", "%2Fadmin"),
            ("/manage/", "%2Fmanage%2F"),
            ("/admin/users#top", "%2Fadmin%2Fusers"),
        ] {
            assert_eq!(detour(path), format!("https://gumyo.net/manage/login?next={next}"));
        }
        for path in [
            "",
            "/policy",
            "/manager",
            "/administration",
            "//evil.test/manage",
            "/manage/../\\evil.test",
            "/manage/%2e%2e//evil.test",
        ] {
            assert_eq!(detour(path), "https://gumyo.net/manage/login", "{path}");
        }
    }
}
