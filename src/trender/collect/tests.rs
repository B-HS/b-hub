use std::{collections::BTreeMap, net::Ipv4Addr, sync::Arc};

use axum::{
    Router,
    extract::State,
    http::{HeaderValue, StatusCode, Uri, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use tokio::net::TcpListener;

use super::*;
use crate::testing::TestServer;

const FEED: &str = "https://news.test/feed";
pub const SOURCES: &[Provider] = &[
    Provider {
        id: "news-test",
        lang: Lang::Ko,
        listing: Listing::Feed(FEED),
        body: Body::Within(&["article"]),
    },
    Provider {
        id: "gone-test",
        lang: Lang::En,
        listing: Listing::Feed("https://gone.test/feed"),
        body: Body::Listed,
    },
];

pub type Pages = BTreeMap<String, (StatusCode, &'static str, Vec<u8>)>;

/// Answers like the other sites would. Redirects have the address in their content.
async fn answer(State(pages): State<Arc<Pages>>, uri: Uri) -> Response {
    let Some((status, kind, content)) = pages.get(&uri.to_string()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if status.is_redirection() {
        return (*status, [(LOCATION, HeaderValue::from_bytes(content).unwrap())]).into_response();
    }
    (*status, [(CONTENT_TYPE, *kind)], content.clone()).into_response()
}

pub async fn start(name: &str, pages: Pages) -> TestServer {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(answer).with_state(Arc::new(pages));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let server = TestServer::start_configured(name, |config| config.stand_in = Some(address.parse().unwrap())).await;
    for source in SOURCES {
        let added = sqlx::query("INSERT INTO trender_sources (provider_key, value) VALUES (?, ?)");
        let added = added.bind(source.id).bind(source.listing.address());
        added.execute(&server.database).await.unwrap();
    }
    server
}

pub fn page(address: &str, content: impl Into<Vec<u8>>) -> (String, (StatusCode, &'static str, Vec<u8>)) {
    (format!("/{address}"), (StatusCode::OK, "text/html; charset=utf-8", content.into()))
}

fn redirect(address: &str, target: &str) -> (String, (StatusCode, &'static str, Vec<u8>)) {
    (format!("/{address}"), (StatusCode::FOUND, "", target.into()))
}

fn item(name: &str, age: TimeDelta) -> String {
    let published = (Timestamp::now() - age).utc().to_rfc2822();
    format!(
        "<item><title>{name}</title><link>https://news.test/{name}</link><pubDate>{published}</pubDate><description>Short {name}</description></item>"
    )
}

fn feed(items: &[String]) -> String {
    format!("<rss version=\"2.0\"><channel>{}</channel></rss>", items.concat())
}

async fn stored(server: &TestServer) -> Vec<(String, Option<String>, bool)> {
    let articles =
        "SELECT url, content_original, published_at IS NULL FROM trender_articles WHERE url LIKE 'https://news.test/%' ORDER BY url";
    sqlx::query_as(articles).fetch_all(&server.database).await.unwrap()
}

fn article(name: &str, content: &str) -> (String, Option<String>, bool) {
    (format!("https://news.test/{name}"), Some(content.to_owned()), false)
}

#[tokio::test]
async fn stores_only_what_is_new() {
    let hour = TimeDelta::hours(1);
    let items = [
        item("a", hour),
        item("a", hour),
        item("b", hour),
        item("moved", hour),
        item("missing", hour),
        item("inside", hour),
        item("old", TimeDelta::days(15)),
        item("ahead", -hour),
    ];
    let euc_kr = encoding_rs::EUC_KR
        .encode("<meta charset=euc-kr><article>한글</article>")
        .0
        .into_owned();
    let mut pages = Pages::from([
        page("news.test/feed", feed(&items)),
        page("news.test/a", "<article><p>Long a</p></article>"),
        redirect("news.test/moved", "/moved/here"),
        page("news.test/moved/here", "<article>Long moved</article>"),
        redirect("news.test/inside", "http://127.0.0.1/secret"),
        page("news.test/ahead", "<article>Long ahead</article>"),
    ]);
    pages.insert("/news.test/b".to_owned(), (StatusCode::OK, "text/html", euc_kr));
    let server = start("trender_collect", pages).await;
    let trender = &server.state.trender;

    let seen = |collected: &Collected| -> Vec<Value> {
        let sources = collected.sources.iter().map(|report| serde_json::to_value(report).unwrap());
        sources.collect()
    };
    let gone = json!({ "provider": "gone-test", "recent": 0, "new": 0, "inserted": 0, "rejected": 0, "unread": 0, "filled": 0, "failure": "unavailable" });
    let preview = trender.collect_from(SOURCES, true).await.unwrap();
    let expected =
        json!({ "provider": "news-test", "recent": 7, "new": 6, "inserted": 0, "rejected": 0, "unread": 0, "filled": 0, "failure": null });
    assert_eq!(seen(&preview), [expected, gone.clone()]);
    assert_eq!(stored(&server).await, []);

    let first = trender.collect_from(SOURCES, false).await.unwrap();
    let expected =
        json!({ "provider": "news-test", "recent": 7, "new": 6, "inserted": 6, "rejected": 0, "unread": 2, "filled": 0, "failure": null });
    assert_eq!((first.inserted, seen(&first)), (6, vec![expected, gone]));
    let mut ahead = article("ahead", "Long ahead");
    ahead.2 = true;
    let expected = [
        article("a", "<p>Long a</p>"),
        ahead,
        article("b", "한글"),
        // Whatever cannot be read is stored as the feed describes it.
        article("inside", "Short inside"),
        article("missing", "Short missing"),
        article("moved", "Long moved"),
    ];
    assert_eq!(stored(&server).await, expected);

    let second = trender.collect_from(SOURCES, false).await.unwrap();
    assert_eq!((second.inserted, second.sources[0].new), (0, 0));
    let received: Option<Timestamp> = sqlx::query_scalar("SELECT last_received_at FROM trender_sources WHERE provider_key = 'news-test'")
        .fetch_one(&server.database)
        .await
        .unwrap();
    assert!(received.unwrap() > Timestamp::now() - TimeDelta::minutes(1));
    server.stop().await;
}

#[tokio::test]
async fn keeps_what_the_list_says_while_the_site_refuses() {
    let published = Timestamp::now() - TimeDelta::hours(1);
    let entry = |name| {
        format!(
            "<entry><title>{name}</title><link rel=\"alternate\" href=\"https://news.test/{name}\"/><published>{published}</published>
             <content type=\"html\">&lt;p&gt;Short {name}&lt;/p&gt;</content></entry>"
        )
    };
    let entries = ["a", "b", "c", "d", "e"].map(entry).concat();
    let list = format!("<feed xmlns=\"http://www.w3.org/2005/Atom\">{entries}</feed>");
    let refusal = "<title>Are you a person?</title><main>Please wait</main>";
    let pages = Pages::from([
        page("news.test/feed", list),
        page("news.test/a", refusal),
        page("news.test/b", refusal),
        page("news.test/c", refusal),
        page("news.test/d", "<article><p>All of d</p></article>"),
        page("news.test/e", "<article><p>All of e</p></article>"),
    ]);
    let server = start("trender_collect_refused", pages).await;
    let collect = async || {
        let collected = server.state.trender.collect_from(SOURCES, false).await.unwrap();
        (collected.inserted, collected.sources[0].unread, collected.sources[0].filled)
    };
    let short = |name| article(name, &format!("<p>Short {name}</p>"));

    // The site is not asked for the last two anymore.
    assert_eq!(collect().await, (5, 5, 0));
    assert_eq!(stored(&server).await, ["a", "b", "c", "d", "e"].map(short));

    let forget = "UPDATE trender_articles SET content_original = NULL WHERE url = 'https://news.test/a'";
    sqlx::query(forget).execute(&server.database).await.unwrap();
    assert_eq!(collect().await, (0, 0, 3));
    let expected = [
        short("a"),
        short("b"),
        short("c"),
        article("d", "<p>All of d</p>"),
        article("e", "<p>All of e</p>"),
    ];
    assert_eq!(stored(&server).await, expected);
    assert_eq!(collect().await, (0, 0, 0));
    assert_eq!(stored(&server).await, expected);
    server.stop().await;
}

#[tokio::test]
async fn stores_a_few_at_a_time() {
    let items: Vec<_> = (10..30).map(|number| item(&number.to_string(), TimeDelta::hours(1))).collect();
    let server = start("trender_collect_many", Pages::from([page("news.test/feed", feed(&items))])).await;
    for (inserted, new) in [(15, 20), (5, 5), (0, 0)] {
        let collected = server.state.trender.collect_from(SOURCES, false).await.unwrap();
        assert_eq!((collected.inserted, collected.sources[0].new), (inserted, new));
    }
    server.stop().await;
}

#[tokio::test]
async fn fails_when_nothing_can_be_read() {
    let server = start("trender_collect_none", Pages::from([page("news.test/feed", "<html></html>")])).await;
    assert!(server.state.trender.collect_from(SOURCES, false).await.is_err());
    server.stop().await;
}

#[test]
fn describes_an_article_by_its_summary_first() {
    let found = |summary: Option<&str>, content: Option<&str>| Found {
        summary: summary.map(str::to_owned),
        content: content.map(str::to_owned),
        ..Found::default()
    };
    for (article, expected) in [
        (found(Some("Short"), Some("Buttons")), Some("Short")),
        (found(None, Some("Short")), Some("Short")),
        (found(None, None), None),
    ] {
        assert_eq!(article.description().map(String::as_str), expected);
    }
}

#[test]
fn reads_pages_in_their_encoding() {
    let text = "한글";
    let encoded = encoding_rs::EUC_KR.encode(text).0;
    assert_eq!(decode(&encoded, Some("text/html; charset=EUC-KR")), text);
    assert_eq!(decode(text.as_bytes(), Some("text/html; charset=unknown")), text);
    assert_eq!(decode(text.as_bytes(), None), text);
}

#[test]
fn unpacks_what_was_compressed_without_asking() {
    let packed = |content: &[u8]| {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut encoder, content).unwrap();
        encoder.finish().unwrap()
    };
    assert_eq!(unpack(b"<rss/>").unwrap(), b"<rss/>");
    assert_eq!(unpack(&packed(b"<rss/>")).unwrap(), b"<rss/>");
    assert_eq!(unpack(&packed(&vec![b' '; MAX_PAGE_BYTES])).unwrap().len(), MAX_PAGE_BYTES);
    assert_eq!(unpack(&packed(&vec![b' '; MAX_PAGE_BYTES + 1])), None);
    assert_eq!(unpack(&packed(b"<rss/>")[..8]), None);
}
