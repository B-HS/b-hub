use std::fmt::Write;

use roxmltree::{Document, Node};

use super::{CalendarEvent, Subscription, zone_component};

const EVENT_CONTENT_TYPE: &str = "text/calendar; component=vevent";
const SYNC_TOKEN_PREFIX: &str = "http://b-calendar/sync/";
const DEFAULT_NAME: &str = "B-Calendar";

/// What a client asks to know about the calendar.
#[derive(Debug, PartialEq, Eq)]
pub enum Properties {
    /// The client leaves the choice to the server.
    All,
    Named(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Report {
    /// The events at the given addresses.
    Events(Vec<String>),
    AllEvents,
    /// The changes since the token of an earlier answer.
    Changes(Option<String>),
    BusyTimes {
        from: String,
        to: String,
    },
    MissingTimeRange,
    Unknown,
}

fn is_named(node: Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

impl Properties {
    pub fn parse(xml: &str) -> Self {
        let Ok(document) = Document::parse(xml) else {
            return Self::All;
        };
        let requested = document.root_element().children().find(|node| is_named(*node, "prop"));
        let names: Vec<_> = requested
            .into_iter()
            .flat_map(|prop| prop.children())
            .filter(Node::is_element)
            .map(|node| node.tag_name().name().to_owned())
            .collect();
        if names.is_empty() { Self::All } else { Self::Named(names) }
    }
}

impl Report {
    pub fn parse(xml: &str) -> Self {
        let Ok(document) = Document::parse(xml) else {
            return Self::Unknown;
        };
        let root = document.root_element();
        let find = |name| root.descendants().find(move |node| is_named(*node, name));
        match root.tag_name().name() {
            "calendar-multiget" => {
                let addresses = root
                    .descendants()
                    .filter(|node| is_named(*node, "href"))
                    .filter_map(|node| node.text());
                Self::Events(addresses.map(|address| address.trim().to_owned()).collect())
            }
            "calendar-query" => Self::AllEvents,
            "sync-collection" => {
                let token = find("sync-token").and_then(|node| node.text());
                Self::Changes(
                    token
                        .and_then(|token| token.trim().strip_prefix(SYNC_TOKEN_PREFIX))
                        .map(str::to_owned),
                )
            }
            "free-busy-query" => {
                let range = find("time-range").and_then(|range| Some((range.attribute("start")?, range.attribute("end")?)));
                range.map_or(Self::MissingTimeRange, |(from, to)| Self::BusyTimes {
                    from: from.to_owned(),
                    to: to.to_owned(),
                })
            }
            _ => Self::Unknown,
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn sync_token(ctag: &str) -> String {
    format!("{SYNC_TOKEN_PREFIX}{ctag}")
}

/// Describes one property of a calendar. Unknown properties are left out of the answer.
fn property(name: &str, subscription: &Subscription, home: &str) -> Option<String> {
    let element = |prefix: &str, content: &str| format!("<{prefix}:{name}>{content}</{prefix}:{name}>");
    let home = format!("<D:href>{}</D:href>", escape(home));
    Some(match name {
        "resourcetype" => element("D", "<D:collection/><C:calendar/>"),
        "current-user-principal" | "principal-URL" | "owner" | "principal-collection-set" => element("D", &home),
        "calendar-home-set" => element("C", &home),
        "calendar-user-address-set" => element("C", "<D:href>mailto:user@b-calendar</D:href>"),
        "displayname" => element("D", &escape(subscription.name.as_deref().unwrap_or(DEFAULT_NAME))),
        "getctag" => element("CS", &escape(&subscription.ctag)),
        "sync-token" => element("D", &escape(&sync_token(&subscription.ctag))),
        "supported-calendar-component-set" => element("C", r#"<C:comp name="VEVENT"/>"#),
        "supported-calendar-data" => element("C", r#"<C:calendar-data content-type="text/calendar" version="2.0"/>"#),
        "current-user-privilege-set" => {
            let privileges = ["read", "write", "write-content", "bind", "unbind"];
            element(
                "D",
                &privileges.map(|name| format!("<D:privilege><D:{name}/></D:privilege>")).concat(),
            )
        }
        "supported-report-set" => {
            let reports = ["C:calendar-multiget", "C:calendar-query", "C:free-busy-query", "D:sync-collection"];
            let report = |name| format!("<D:supported-report><D:report><{name}/></D:report></D:supported-report>");
            element("D", &reports.map(report).concat())
        }
        "calendar-description" => element("C", ""),
        "calendar-color" => element("A", "#0E61B9FF"),
        "getcontenttype" => element("D", EVENT_CONTENT_TYPE),
        "calendar-timezone" => {
            let timezone = &subscription.timezone;
            let zone = zone_component(timezone).unwrap_or_else(|| format!("BEGIN:VTIMEZONE\r\nTZID:{timezone}\r\nEND:VTIMEZONE"));
            element("C", &escape(&zone))
        }
        _ => return None,
    })
}

/// An answer about several resources at once.
pub struct Multistatus(String);

impl Default for Multistatus {
    fn default() -> Self {
        Self(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?>"#,
                r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" "#,
                r#"xmlns:CS="http://calendarserver.org/ns/" xmlns:A="http://apple.com/ns/ical/">"#,
            )
            .to_owned(),
        )
    }
}

impl Multistatus {
    fn found(&mut self, address: &str, properties: &str) {
        write!(
            self.0,
            "<D:response><D:href>{}</D:href><D:propstat><D:prop>{properties}</D:prop><D:status>HTTP/1.1 200 OK</D:status>\
             </D:propstat></D:response>",
            escape(address)
        )
        .expect("writing to a string never fails");
    }

    pub fn not_found(&mut self, address: &str) {
        write!(
            self.0,
            "<D:response><D:href>{}</D:href><D:status>HTTP/1.1 404 Not Found</D:status></D:response>",
            escape(address)
        )
        .expect("writing to a string never fails");
    }

    pub fn calendar<'a>(&mut self, address: &str, properties: impl IntoIterator<Item = &'a str>, subscription: &Subscription, home: &str) {
        let properties: String = properties
            .into_iter()
            .filter_map(|name| property(name, subscription, home))
            .collect();
        self.found(address, &properties);
    }

    pub fn event(&mut self, address: &str, event: &CalendarEvent) {
        let properties = format!(
            "<D:getetag>&quot;{}&quot;</D:getetag><D:getcontenttype>{EVENT_CONTENT_TYPE}</D:getcontenttype>",
            escape(&event.etag())
        );
        self.found(address, &properties);
    }

    pub fn event_data(&mut self, address: &str, event: &CalendarEvent, ics: &str) {
        let properties = format!(
            "<D:getetag>&quot;{}&quot;</D:getetag><C:calendar-data>{}</C:calendar-data>",
            escape(&event.etag()),
            escape(ics)
        );
        self.found(address, &properties);
    }

    pub fn sync_token(&mut self, ctag: &str) {
        write!(self.0, "<D:sync-token>{}</D:sync-token>", escape(&sync_token(ctag))).expect("writing to a string never fails");
    }

    /// Accepts a change of properties without storing it, which satisfies clients that set colors and orders.
    pub fn accepted(address: &str) -> String {
        let mut answer = Self::default();
        answer.found(address, "");
        answer.finish()
    }

    pub fn finish(mut self) -> String {
        self.0.push_str("</D:multistatus>");
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_requested_properties() {
        let named =
            r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:x"><d:prop><d:displayname/><c:getctag/></d:prop></d:propfind>"#;
        assert_eq!(
            Properties::parse(named),
            Properties::Named(vec!["displayname".to_owned(), "getctag".to_owned()])
        );
        for xml in [
            "",
            "not xml",
            r#"<propfind xmlns="DAV:"><allprop/></propfind>"#,
            r#"<propfind xmlns="DAV:"><prop/></propfind>"#,
        ] {
            assert_eq!(Properties::parse(xml), Properties::All, "{xml}");
        }
    }

    #[test]
    fn reads_reports() {
        let report = |body: &str| Report::parse(&body.replace("NS", r#"xmlns="urn:ietf:params:xml:ns:caldav" xmlns:D="DAV:""#));
        assert_eq!(
            report("<calendar-multiget NS><D:prop/><D:href>/a.ics</D:href><D:href> /b.ics </D:href></calendar-multiget>"),
            Report::Events(vec!["/a.ics".to_owned(), "/b.ics".to_owned()])
        );
        assert_eq!(report("<calendar-query NS/>"), Report::AllEvents);
        assert_eq!(
            report("<D:sync-collection NS><D:sync-token>http://b-calendar/sync/abc</D:sync-token></D:sync-collection>"),
            Report::Changes(Some("abc".to_owned()))
        );
        assert_eq!(
            report("<D:sync-collection NS><D:sync-token/></D:sync-collection>"),
            Report::Changes(None)
        );
        assert_eq!(
            report(r#"<free-busy-query NS><time-range start="1" end="2"/></free-busy-query>"#),
            Report::BusyTimes {
                from: "1".to_owned(),
                to: "2".to_owned()
            }
        );
        assert_eq!(report("<free-busy-query NS/>"), Report::MissingTimeRange);
        assert_eq!(report("<other NS/>"), Report::Unknown);
        assert_eq!(report("broken"), Report::Unknown);
    }

    #[test]
    fn escapes_names() {
        let subscription = Subscription::for_test("a & <b>");
        let mut answer = Multistatus::default();
        answer.calendar("/caldav/t/", ["displayname", "unknown"], &subscription, "/caldav/t/");
        let xml = answer.finish();
        assert!(xml.contains("<D:displayname>a &amp; &lt;b&gt;</D:displayname>"));
        assert!(!xml.contains("unknown"));
        assert!(Document::parse(&xml).is_ok());
    }
}
