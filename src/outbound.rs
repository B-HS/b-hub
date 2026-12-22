use std::sync::Arc;

use reqwest::{Client, IntoUrl, Method, RequestBuilder, redirect::Policy};
use url::Url;

use crate::public_host::PublicResolver;

const LOCAL_HOST: &str = "127.0.0.1";

/// The client for every request to an external service.
#[derive(Clone)]
pub struct Outbound {
    client: Client,
    /// For addresses that came from a request. It neither follows redirects nor connects to internal hosts.
    guarded: Client,
    /// Receives all requests instead of the real services when set, so that tests never leave the machine.
    stand_in: Option<Url>,
}

impl Outbound {
    pub fn new(stand_in: Option<Url>) -> Self {
        Self {
            client: Client::new(),
            guarded: Client::builder()
                .dns_resolver(Arc::new(PublicResolver))
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .expect("the settings are valid"),
            stand_in,
        }
    }

    pub fn request(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        let Some(stand_in) = &self.stand_in else {
            return self.client.request(method, url);
        };
        match url.into_url() {
            Ok(url) if url.host_str() == Some(LOCAL_HOST) => self.client.request(method, url),
            Ok(url) => self.client.request(method, redirect(stand_in, &url)),
            Err(error) => self.client.request(method, error.url().map_or("", Url::as_str)),
        }
    }

    /// Asks for something at an address that came from a request. The caller has to check the host of the address,
    /// because addresses that are not names are not looked up.
    pub fn get_guarded(&self, url: &Url) -> RequestBuilder {
        match &self.stand_in {
            Some(stand_in) => self.guarded.get(redirect(stand_in, url)),
            None => self.guarded.get(url.clone()),
        }
    }

    pub fn get(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    pub fn post(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::POST, url)
    }
}

/// Moves the original host into the path: `https://a.test/b?c` becomes `{stand_in}/a.test/b?c`.
fn redirect(stand_in: &Url, url: &Url) -> Url {
    let mut redirected = stand_in.clone();
    redirected.set_path(&format!("/{}{}", url.authority(), url.path()));
    redirected.set_query(url.query());
    redirected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_original_target_in_the_path() {
        let stand_in = "http://127.0.0.1:1".parse().unwrap();
        let url = "https://api.example.test/v1/items?a=1&b=%20".parse().unwrap();
        assert_eq!(
            redirect(&stand_in, &url).as_str(),
            "http://127.0.0.1:1/api.example.test/v1/items?a=1&b=%20"
        );
    }
}
