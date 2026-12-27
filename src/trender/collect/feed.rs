//! Reads RSS and Atom.

use std::sync::LazyLock;

use chrono::{DateTime, NaiveDateTime, TimeZone};
use chrono_tz::Tz;
use regex::{Captures, Regex};
use roxmltree::{Document, Node};

use super::Found;
use crate::time::Timestamp;

const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1/";
const CONTENT: &str = "http://purl.org/rss/1.0/modules/content/";
const OFFSET_FORMATS: [&str; 2] = ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%d %H:%M:%S%.f%z"];
const LOCAL_FORMATS: [&str; 3] = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M"];

static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("&(?:(amp|lt|gt|quot|apos|nbsp)|#[xX]([0-9a-fA-F]{1,6})|#([0-9]{1,7}));").expect("the pattern is valid"));

/// Reads when something was published. Times without an offset are those of the clocks where the site is.
pub fn publication_time(text: &str, zone: Tz) -> Option<Timestamp> {
    let text = text.trim();
    let named = DateTime::parse_from_rfc3339(text)
        .or_else(|_| DateTime::parse_from_rfc2822(text))
        .ok()
        .or_else(|| OFFSET_FORMATS.iter().find_map(|format| DateTime::parse_from_str(text, format).ok()));
    let instant = if let Some(instant) = named {
        instant.to_utc()
    } else {
        let local = LOCAL_FORMATS
            .iter()
            .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())?;
        zone.from_local_datetime(&local).earliest()?.to_utc()
    };
    Timestamp::checked(instant).ok()
}

/// Titles are often encoded once more than they have to be.
fn decode_entities(text: &str) -> String {
    let decode = |entity: &Captures<'_>| {
        let name = entity.get(1).and_then(|name| {
            Some(match name.as_str() {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => return None,
            })
        });
        let number = |group, radix| {
            let digits = entity.get(group)?;
            char::from_u32(u32::from_str_radix(digits.as_str(), radix).ok()?)
        };
        let decoded = name.or_else(|| number(2, 16)).or_else(|| number(3, 10));
        decoded.map_or_else(|| entity[0].to_owned(), String::from)
    };
    ENTITY.replace_all(text, decode).into_owned()
}

/// The text of the first element with a name, unless it is empty.
fn text(parent: Node<'_, '_>, namespace: Option<&str>, name: &str) -> Option<String> {
    let element = parent
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == name && child.tag_name().namespace() == namespace)?;
    let text: String = element.children().filter(Node::is_text).filter_map(|part| part.text()).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The address of the page of an entry, which can have others as well.
fn atom_link(entry: Node<'_, '_>) -> Option<String> {
    let mut links = entry
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == "link");
    let first = links.clone().next()?;
    let page = links.find(|link| link.attribute("rel").is_none_or(|relation| relation == "alternate"));
    page.unwrap_or(first).attribute("href").map(|address| address.trim().to_owned())
}

fn read_item(item: Node<'_, '_>, zone: Tz) -> Option<Found> {
    let own = item.tag_name().namespace();
    let published = text(item, own, "pubDate").or_else(|| text(item, Some(DUBLIN_CORE), "date"));
    Some(Found {
        url: text(item, own, "link")?,
        title: decode_entities(&text(item, own, "title")?),
        published_at: published.and_then(|time| publication_time(&time, zone)),
        summary: text(item, own, "description"),
        content: text(item, Some(CONTENT), "encoded"),
    })
}

fn read_entry(entry: Node<'_, '_>, zone: Tz) -> Option<Found> {
    let own = entry.tag_name().namespace();
    let published = text(entry, own, "published").or_else(|| text(entry, own, "updated"));
    Some(Found {
        url: atom_link(entry)?,
        title: decode_entities(&text(entry, own, "title")?),
        published_at: published.and_then(|time| publication_time(&time, zone)),
        summary: text(entry, own, "summary"),
        content: text(entry, own, "content"),
    })
}

/// Reads the articles of a feed. Missing when it is none.
pub fn read(feed: &str, zone: Tz) -> Option<Vec<Found>> {
    // One character that XML does not know would hold back the whole feed.
    let is_known = |character: char| !character.is_control() || matches!(character, '\t' | '\n' | '\r');
    let feed: String = feed
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .filter(|character| is_known(*character))
        .collect();
    let document = Document::parse(&feed).ok()?;
    let root = document.root_element();
    let children = |parent: Node<'_, '_>, name| -> Vec<_> {
        let children = parent
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == name);
        children.map(|child| child.id()).collect()
    };
    let (ids, read_one): (_, fn(Node<'_, '_>, Tz) -> Option<Found>) = match root.tag_name().name() {
        "rss" => {
            let channel = root.children().find(|child| child.tag_name().name() == "channel")?;
            (children(channel, "item"), read_item)
        }
        "RDF" => (children(root, "item"), read_item),
        "feed" => (children(root, "entry"), read_entry),
        _ => return None,
    };
    let articles = ids.into_iter().filter_map(|id| read_one(document.get_node(id)?, zone));
    Some(articles.map(with_content).collect())
}

/// Sources that put everything into the summary have no content.
fn with_content(article: Found) -> Found {
    Found {
        content: article.content.or_else(|| article.summary.clone()),
        ..article
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn reads_the_times_of_all_sources() {
        for (text, zone, expected) in [
            ("Sun, 27 Dec 2026 10:25:00 +0900", Tz::Asia__Tokyo, "2026-12-27T01:25:00Z"),
            ("Wed, 23 Dec 2026 00:00:00 GMT", Tz::UTC, "2026-12-23T00:00:00Z"),
            ("2026-12-27T09:20:02+09:00", Tz::Asia__Seoul, "2026-12-27T00:20:02Z"),
            ("2026-12-26T10:29:39Z", Tz::Asia__Tokyo, "2026-12-26T10:29:39Z"),
            ("2026-12-26T10:29:39.123+0000", Tz::Asia__Tokyo, "2026-12-26T10:29:39.123Z"),
            (" 2026-12-27 09:55:02 ", Tz::Asia__Seoul, "2026-12-27T00:55:02Z"),
            ("2026-12-27 09:55:02", Tz::UTC, "2026-12-27T09:55:02Z"),
        ] {
            assert_eq!(publication_time(text, zone), Some(time(expected)), "{text}");
        }
        for text in ["", "yesterday", "2026-12-27", "2026-13-27 09:55:02"] {
            assert_eq!(publication_time(text, Tz::UTC), None, "{text}");
        }
    }

    #[test]
    fn decodes_entities_once() {
        for (text, expected) in [
            ("A &amp; B &lt;C&gt; &quot;D&quot; &apos;E&apos;&nbsp;F", "A & B <C> \"D\" 'E' F"),
            ("&#8217;&#x2019;&#XAC00;", "\u{2019}\u{2019}가"),
            ("&amp;amp; &copy; &#xD800; &", "&amp; &copy; &#xD800; &"),
        ] {
            assert_eq!(decode_entities(text), expected);
        }
    }

    #[test]
    fn reads_rss() {
        let feed = "\u{feff}\n<?xml version=\"1.0\" encoding=\"utf-8\"?>
            <rss version=\"2.0\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"
                 xmlns:media=\"http://search.yahoo.com/mrss/\"><channel><title>Site</title><link>https://site.test</link>
            <item><media:title>Picture</media:title><title><![CDATA[A &amp; B]]> C</title><link> https://site.test/1 </link>
                  <pubDate>2026-12-27 09:00:00</pubDate><description>Short</description><content:encoded><![CDATA[<p>Long</p>]]></content:encoded></item>
            <item><title>\u{8}Second</title><link>https://site.test/2</link><dc:date>2026-12-27T00:00:00Z</dc:date>
                  <description>&lt;p&gt;Only&lt;/p&gt;</description></item>
            <item><title>Without address</title></item>
            </channel></rss>";
        let expected = [
            Found {
                url: "https://site.test/1".to_owned(),
                title: "A & B C".to_owned(),
                published_at: Some(time("2026-12-27T00:00:00Z")),
                summary: Some("Short".to_owned()),
                content: Some("<p>Long</p>".to_owned()),
            },
            Found {
                url: "https://site.test/2".to_owned(),
                title: "Second".to_owned(),
                published_at: Some(time("2026-12-27T00:00:00Z")),
                summary: Some("<p>Only</p>".to_owned()),
                content: Some("<p>Only</p>".to_owned()),
            },
        ];
        assert_eq!(read(feed, Tz::Asia__Seoul).unwrap(), expected);
    }

    #[test]
    fn reads_rss_as_rdf() {
        let feed = "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns=\"http://purl.org/rss/1.0/\"
                 xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><channel><title>Site</title></channel>
            <item rdf:about=\"https://site.test/1\"><title>First</title><link>https://site.test/1</link>
                  <dc:date>2026-12-26T10:29:39Z</dc:date></item></rdf:RDF>";
        let expected = Found {
            url: "https://site.test/1".to_owned(),
            title: "First".to_owned(),
            published_at: Some(time("2026-12-26T10:29:39Z")),
            ..Found::default()
        };
        assert_eq!(read(feed, Tz::Asia__Tokyo).unwrap(), [expected]);
    }

    #[test]
    fn reads_atom() {
        let feed = "<feed xmlns=\"http://www.w3.org/2005/Atom\"><title>Site</title><link href=\"https://site.test\"/>
            <entry><title type=\"html\">First</title><link rel=\"edit\" href=\"https://site.test/edit\"/>
                   <link rel=\"alternate\" href=\"https://site.test/1\"/><updated>2026-12-26T00:00:00Z</updated>
                   <published>2026-12-25T00:00:00Z</published><summary type=\"html\">&lt;p&gt;Short&lt;/p&gt;</summary></entry>
            <entry><title>Second</title><link href=\"https://site.test/2\"/><updated>2026-12-26T00:00:00Z</updated>
                   <content type=\"html\">Long</content></entry></feed>";
        let found = read(feed, Tz::UTC).unwrap();
        let summarized = |article: &Found| (article.url.clone(), article.published_at, article.content.clone());
        assert_eq!(
            found.iter().map(summarized).collect::<Vec<_>>(),
            [
                (
                    "https://site.test/1".to_owned(),
                    Some(time("2026-12-25T00:00:00Z")),
                    Some("<p>Short</p>".to_owned())
                ),
                (
                    "https://site.test/2".to_owned(),
                    Some(time("2026-12-26T00:00:00Z")),
                    Some("Long".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn refuses_what_is_no_feed() {
        for text in ["", "<html><body>Sorry</body></html>", "<rss></rss>", "<feed>", "{}"] {
            assert_eq!(read(text, Tz::UTC), None, "{text}");
        }
    }
}
