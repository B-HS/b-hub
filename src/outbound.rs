use std::sync::Arc;

use axum::body::Bytes;
use futures_util::TryStreamExt;
use reqwest::{Client, IntoUrl, Method, RequestBuilder, Response, StatusCode, redirect::Policy};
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

/// Reads the content of a successful answer, unless it is larger than expected.
pub async fn read(response: Response, max_bytes: usize) -> Option<Bytes> {
    let is_larger = |length: u64| length > max_bytes as u64;
    if response.status() != StatusCode::OK || response.content_length().is_some_and(is_larger) {
        return None;
    }
    let mut content = Vec::new();
    let mut chunks = std::pin::pin!(response.bytes_stream());
    while let Some(chunk) = chunks.try_next().await.ok()? {
        content.extend_from_slice(&chunk);
        if content.len() > max_bytes {
            return None;
        }
    }
    Some(content.into_boxed_slice().into())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::{io::AsyncWriteExt, net::TcpListener, time::timeout};

    use super::*;

    /// Reads up to four bytes of an answer from a server that never closes the connection.
    async fn read_from(answer: &'static str) -> Option<Bytes> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.unwrap();
            connection.write_all(answer.as_bytes()).await.unwrap();
            std::future::pending::<()>().await;
        });
        let response = Client::new().get(address).send().await.unwrap();
        timeout(Duration::from_secs(5), read(response, 4))
            .await
            .expect("this needs no more of the answer")
    }

    #[tokio::test]
    async fn reads_only_what_was_expected() {
        for (answer, expected) in [
            ("HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nfour", Some("four")),
            ("HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\n\r\nfour", None),
            // The announced length is enough to refuse the rest.
            ("HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\n", None),
            // Without one, the content is only read until there is too much.
            ("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n5\r\nfives\r\n", None),
            (
                "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n4\r\nfour\r\n0\r\n\r\n",
                Some("four"),
            ),
        ] {
            assert_eq!(read_from(answer).await.as_deref(), expected.map(str::as_bytes), "{answer}");
        }
    }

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
