use reqwest::{Client, IntoUrl, Method, RequestBuilder};
use url::Url;

const LOCAL_HOST: &str = "127.0.0.1";

/// The client for every request to an external service.
#[derive(Clone)]
pub struct Outbound {
    client: Client,
    /// Receives all requests instead of the real services when set, so that tests never leave the machine.
    stand_in: Option<Url>,
}

impl Outbound {
    pub fn new(stand_in: Option<Url>) -> Self {
        Self {
            client: Client::new(),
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
