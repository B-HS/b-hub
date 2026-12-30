use std::{error::Error, iter, sync::Arc, time::Duration};

use axum::body::Bytes;
use futures_util::TryStreamExt;
use reqwest::{
    Client, ClientBuilder, IntoUrl, Method, RequestBuilder, Response, StatusCode,
    header::{HeaderName, LOCATION},
    redirect::Policy,
};
use url::Url;

use crate::{
    public_host::{PublicResolver, is_public},
    spool::Progress,
};

const LOCAL_HOST: &str = "127.0.0.1";
/// How long an answer may take, up to its last byte. Requests that need another limit set their own.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long another server may stay silent in the middle of an answer that takes long.
const SILENCE: Duration = Duration::from_mins(5);
/// How much of such an answer may arrive before somebody reads it.
const UNREAD_ANSWER: u32 = 256 * 1024;
/// The same for all answers of one server, because they share a connection. Those that nobody reads yet must leave some of it to the
/// others, which would never arrive otherwise.
const UNREAD_ANSWERS: u32 = 64 * UNREAD_ANSWER;
/// What is read of an answer that only matters for its status.
const IGNORED_ANSWER: usize = 4096;

/// Why something large could not be sent.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("{0}")]
    Request(#[from] reqwest::Error),
    #[error("the other side did not take anything for minutes")]
    Stalled,
}

/// Why nothing was found at an address that somebody else has written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Astray {
    /// It leads to where nobody may ask.
    Refused,
    /// There was no answer, or only ones that lead further.
    Unanswered,
}

/// The client for every request to an external service.
#[derive(Clone)]
pub struct Outbound {
    client: Client,
    /// For answers that nobody knows the length of. It only gives up when nothing arrives anymore.
    patient: Client,
    /// For content that takes long to send. It never gives up by itself, because it would count the time of sending as silence.
    sending: Client,
    /// For addresses that came from a request. It neither follows redirects nor connects to internal hosts.
    guarded: Client,
    /// Receives all requests instead of the real services when set, so that tests never leave the machine.
    stand_in: Option<Url>,
}

impl Outbound {
    pub fn new(stand_in: Option<Url>) -> Self {
        Self {
            client: Client::new(),
            patient: patient().build().expect("the settings are valid"),
            sending: Client::builder().connect_timeout(TIMEOUT).build().expect("the settings are valid"),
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
        self.request_with(&self.client, method, url).timeout(TIMEOUT)
    }

    /// Asks for something that may take long as a whole, such as a large file or an answer that is being written.
    pub fn request_patiently(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        self.request_with(&self.patient, method, url)
    }

    /// Prepares to send something that may take hours, for [`send`].
    pub fn request_to_send(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        self.request_with(&self.sending, method, url)
    }

    fn request_with(&self, client: &Client, method: Method, url: impl IntoUrl) -> RequestBuilder {
        let Some(stand_in) = &self.stand_in else {
            return client.request(method, url);
        };
        match url.into_url() {
            Ok(url) if url.host_str() == Some(LOCAL_HOST) => client.request(method, url),
            Ok(url) => client.request(method, redirect(stand_in, &url)),
            Err(error) => client.request(method, error.url().map_or("", Url::as_str)),
        }
    }

    /// Asks for something at an address that came from a request. The caller has to check the host of the address,
    /// because addresses that are not names are not looked up.
    pub fn get_guarded(&self, url: &Url) -> RequestBuilder {
        let request = match &self.stand_in {
            Some(stand_in) => self.guarded.get(redirect(stand_in, url)),
            None => self.guarded.get(url.clone()),
        };
        request.timeout(TIMEOUT)
    }

    /// Asks for something with a credential that must not get to another server, wherever the one that is asked would send it.
    pub fn request_guarded(&self, method: Method, url: impl IntoUrl) -> RequestBuilder {
        self.request_with(&self.guarded, method, url).timeout(TIMEOUT)
    }

    /// Asks for what is at an address that somebody else has written, and goes where the answers lead. `admit` sees every address before
    /// anybody is asked there, and `prepare` adds to every request. Returns where the last answer is from.
    pub async fn follow(
        &self,
        mut url: Url,
        max_redirects: usize,
        admit: impl Fn(Url) -> Option<Url>,
        prepare: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<(Url, Response), Astray> {
        for _ in 0..=max_redirects {
            url = admit(url).ok_or(Astray::Refused)?;
            let response = prepare(self.get_guarded(&url)).send().await.map_err(|_| Astray::Unanswered)?;
            if !response.status().is_redirection() {
                return Ok((url, response));
            }
            let target = header(&response, LOCATION).ok_or(Astray::Unanswered)?;
            url = url.join(target).map_err(|_| Astray::Refused)?;
        }
        Err(Astray::Unanswered)
    }

    pub fn get(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::GET, url)
    }

    pub fn post(&self, url: impl IntoUrl) -> RequestBuilder {
        self.request(Method::POST, url)
    }
}

fn patient() -> ClientBuilder {
    Client::builder()
        .connect_timeout(TIMEOUT)
        .read_timeout(SILENCE)
        .http2_initial_stream_window_size(UNREAD_ANSWER)
        .http2_initial_connection_window_size(UNREAD_ANSWERS)
}

/// Moves the original host into the path: `https://a.test/b?c` becomes `{stand_in}/a.test/b?c`.
fn redirect(stand_in: &Url, url: &Url) -> Url {
    let mut redirected = stand_in.clone();
    redirected.set_path(&format!("/{}{}", url.authority(), url.path()));
    redirected.set_query(url.query());
    redirected
}

/// Admits the addresses of public websites for [`Outbound::follow`], unless they have a password in them.
pub fn website(url: Url) -> Option<Url> {
    let is_website = matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(is_public);
    (is_website && url.username().is_empty() && url.password().is_none()).then_some(url)
}

pub fn header(response: &Response, name: HeaderName) -> Option<&str> {
    response.headers().get(name)?.to_str().ok()
}

/// Sends something of which only matters whether it has arrived. Otherwise it tells why nobody has answered.
pub async fn deliver(request: RequestBuilder) -> Result<StatusCode, String> {
    let response = request.send().await.map_err(describe)?;
    let status = response.status();
    // The connection can be used again when the answer is short.
    drop(read_start(response, IGNORED_ANSWER).await);
    Ok(status)
}

/// Tells why a request failed, down to the first cause. The address is left out, because it may contain a secret.
pub fn describe(error: reqwest::Error) -> String {
    let error = error.without_url();
    let causes = iter::successors(Some(&error as &dyn Error), |&error| error.source());
    causes.map(ToString::to_string).collect::<Vec<_>>().join(": ")
}

/// Sends a request with a file in it, as long as the other side takes some of it now and then. The answer has to be short.
pub async fn send(request: RequestBuilder, progress: &Progress) -> Result<(StatusCode, Bytes), SendError> {
    let answer = async {
        let response = request.send().await?;
        Ok((response.status(), response.bytes().await?))
    };
    tokio::select! {
        answer = answer => answer,
        () = progress.stalled() => Err(SendError::Stalled),
    }
}

/// Reads the content of a successful answer, but not what comes after its first bytes.
pub async fn read_start(response: Response, max_bytes: usize) -> Option<Vec<u8>> {
    if response.status() != StatusCode::OK {
        return None;
    }
    let mut content = Vec::new();
    let mut chunks = std::pin::pin!(response.bytes_stream());
    while content.len() < max_bytes
        && let Some(chunk) = chunks.try_next().await.ok()?
    {
        content.extend_from_slice(&chunk);
    }
    content.truncate(max_bytes);
    Some(content)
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

    use axum::{
        Router,
        http::{Uri, Version},
        response::IntoResponse,
    };
    use tokio::{
        io::AsyncWriteExt,
        net::TcpListener,
        time::{sleep, timeout},
    };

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

    #[tokio::test]
    async fn tells_why_a_request_failed_but_not_its_address() {
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let talkative = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let without_tls = talkative.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut connection, _) = talkative.accept().await.unwrap();
            connection.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await.unwrap();
        });
        for (address, reason) in [
            ("http://127.0.0.1:1".to_owned(), "Connection refused"),
            (format!("http://{}", silent.local_addr().unwrap()), "timed out"),
            (format!("https://{without_tls}"), "corrupt message"),
        ] {
            let request = Client::new().get(format!("{address}/path?key=secret"));
            let error = request.timeout(Duration::from_millis(500)).send().await.unwrap_err();
            let description = describe(error);
            assert!(description.contains(reason), "{description}");
            assert!(!description.contains("secret") && !description.contains("path"), "{description}");
        }
    }

    /// Answers of the same server share a connection.
    #[tokio::test]
    async fn answers_that_wait_do_not_hold_up_the_others() {
        const SIZE: usize = 8 * 1024 * 1024;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(axum::serve(listener, Router::new().fallback(async || vec![b'a'; SIZE])).into_future());
        let client = patient().http2_prior_knowledge().build().unwrap();
        let mut answers = Vec::new();
        for _ in 0..8 {
            answers.push(client.get(&address).send().await.unwrap());
        }
        assert_eq!(answers[0].version(), Version::HTTP_2);
        // The server sends as much of all of them as it may.
        sleep(Duration::from_millis(300)).await;
        let last = answers.pop().unwrap();
        let content = timeout(Duration::from_secs(10), last.bytes()).await;
        assert_eq!(content.expect("nobody has to read the others first").unwrap().len(), SIZE);
    }

    #[test]
    fn gives_up_on_answers_unless_they_may_take_long() {
        let outbound = Outbound::new(None);
        let timeout = |request: RequestBuilder| request.build().unwrap().timeout().copied();
        let url: Url = "https://example.test".parse().unwrap();
        assert_eq!(timeout(outbound.get(url.clone())), Some(TIMEOUT));
        assert_eq!(timeout(outbound.get_guarded(&url)), Some(TIMEOUT));
        assert_eq!(timeout(outbound.get(url.clone()).timeout(SILENCE)), Some(SILENCE));
        assert_eq!(timeout(outbound.request_patiently(Method::GET, url)), None);
    }

    #[test]
    fn admits_only_public_websites() {
        for (address, is_admitted) in [
            ("https://example.com/a?b=1", true),
            ("http://example.com:8080/", true),
            ("ftp://example.com/", false),
            ("https://localhost/", false),
            ("http://169.254.169.254/latest", false),
            ("https://user@example.com/", false),
            ("https://:secret@example.com/", false),
        ] {
            assert_eq!(website(address.parse().unwrap()).is_some(), is_admitted, "{address}");
        }
    }

    #[tokio::test]
    async fn follows_only_where_it_may() {
        let answer = async |uri: Uri| match uri.path() {
            "/example.com/start" => (StatusCode::FOUND, [("location", "https://www.example.com/next")]).into_response(),
            "/www.example.com/next" => (StatusCode::FOUND, [("location", "/end")]).into_response(),
            "/www.example.com/end" => "arrived".into_response(),
            "/example.com/inside" => (StatusCode::FOUND, [("location", "http://192.168.0.1/")]).into_response(),
            _ => StatusCode::FOUND.into_response(),
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stand_in = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(axum::serve(listener, Router::new().fallback(answer)).into_future());
        let outbound = Outbound::new(Some(stand_in));
        let follow = async |path: &str, max_redirects| {
            let url = format!("https://example.com/{path}").parse().unwrap();
            let (url, response) = outbound.follow(url, max_redirects, website, |request| request).await?;
            Ok((url.to_string(), response.text().await.unwrap()))
        };
        let arrived = ("https://www.example.com/end".to_owned(), "arrived".to_owned());
        assert_eq!(follow("start", 2).await, Ok(arrived));
        assert_eq!(follow("start", 1).await, Err(Astray::Unanswered));
        assert_eq!(follow("inside", 2).await, Err(Astray::Refused));
        assert_eq!(follow("nowhere", 2).await, Err(Astray::Unanswered));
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
