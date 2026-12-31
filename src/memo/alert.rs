//! What an application on a phone or a computer from Apple shows while it is closed. The words are in the application, so it gets their keys.
//! Apple can read all of it, so nothing of what is written in a page is in it. That way nothing of a locked one gets there either.

use pulldown_cmark::{Event, Parser, TagEnd};
use serde_json::{Value, json};

use super::notification::{Kind, Notification};
use crate::text::{one_line, truncated};

const MAX_TITLE_CHARS: usize = 200;
const MAX_NAME_CHARS: usize = 100;

/// What there is to say about something, and with which key.
struct Saying {
    key: &'static str,
    /// Who, or what.
    name: String,
    /// Missing where nothing is ever quoted.
    text: Option<String>,
    emoji: String,
}

/// Tells of a notification. `title` is missing when the user does not want to see any, and empty when the page has none.
pub fn message_of(notification: &Notification, title: Option<&str>, unread: i64) -> Value {
    let mut alert = if title.is_some() {
        let Saying { key, name, text, emoji } = Saying::of(notification);
        let key = match &text {
            Some(text) if text.is_empty() => format!("push.short.{key}"),
            _ => format!("push.{key}"),
        };
        json!({ "loc-key": key, "loc-args": [name, text.unwrap_or_default(), emoji] })
    } else {
        json!({ "loc-key": format!("push.kind.{}", plain_key(notification.kind)) })
    };
    match title {
        None => alert["title-loc-key"] = json!("push.app"),
        Some("") => alert["title-loc-key"] = json!("push.nameless"),
        Some(title) => alert["title"] = json!(truncated(title, MAX_TITLE_CHARS)),
    }
    let mut aps = json!({ "alert": alert, "sound": "default", "badge": unread });
    if let Some(page_id) = &notification.page_id {
        aps["thread-id"] = json!(page_id);
    }
    if notification.kind == Kind::Reminder {
        aps["category"] = json!("reminder");
    }
    json!({
        "aps": aps,
        "notificationId": notification.id,
        "scheduleId": notification.schedule_id,
        "pageId": notification.page_id,
    })
}

/// Lets a device show something, so that the user sees whether it arrives.
pub fn trial() -> Value {
    json!({ "aps": { "alert": { "title-loc-key": "push.app", "loc-key": "push.test" }, "sound": "default" } })
}

/// Lets an application look for what is new without showing anything.
pub fn silent() -> Value {
    json!({ "aps": { "content-available": 1 } })
}

fn plain_key(kind: Kind) -> &'static str {
    match kind {
        Kind::Reminder => "reminder",
        Kind::Mention => "mention",
        Kind::Comment => "comment",
        Kind::Reply => "reply",
        Kind::Reaction => "reaction",
        Kind::Invite => "invite",
        Kind::AccessRequest => "access_request",
        Kind::Suggestion => "suggestion",
        Kind::Assigned => "assigned",
        Kind::Automation => "automation",
        Kind::Webhook | Kind::Transfer => "other",
    }
}

impl Saying {
    fn of(notification: &Notification) -> Self {
        let nothing = Value::Null;
        let data = notification.data.as_ref().map_or(&nothing, |data| &data.0);
        let said = |name: &str| data[name].as_str().unwrap_or_default();
        let is_comment = !data["threadId"].is_null();
        let (key, has_text) = match notification.kind {
            Kind::Reminder => ("reminder", false),
            // Without a thread it was in the page itself, and what stands there stays there.
            Kind::Mention => ("mention", true),
            Kind::Comment => ("comment", true),
            Kind::Reply => ("reply", true),
            Kind::Reaction => ("reaction", true),
            Kind::Assigned => ("assigned", true),
            Kind::Invite => ("invite", false),
            Kind::AccessRequest if data["isGranted"] == true => ("accessGranted", false),
            Kind::AccessRequest => ("accessRequest", false),
            Kind::Suggestion if data["outcome"].is_null() => ("suggestion", true),
            Kind::Suggestion if data["outcome"] == "accepted" => ("suggestionTaken", false),
            Kind::Suggestion => ("suggestionLeft", false),
            Kind::Automation if data["failure"].is_null() => ("automation", true),
            Kind::Automation => ("automationFailed", false),
            Kind::Webhook | Kind::Transfer => ("other", false),
        };
        let name = match notification.kind {
            Kind::Automation => said("name"),
            _ => notification.actor_name().unwrap_or_else(|| said("from")),
        };
        let text = match notification.kind {
            Kind::Mention if !is_comment => String::new(),
            Kind::Assigned | Kind::Automation => one_line(said("text")),
            _ => words_of(said("text")),
        };
        Self {
            key,
            name: truncated(name, MAX_NAME_CHARS),
            text: has_text.then_some(text),
            emoji: said("emoji").to_owned(),
        }
    }
}

/// The words of a comment without its marks. Of files and people, their names are left.
fn words_of(comment: &str) -> String {
    // The end may have been cut off in the middle of an address.
    let is_cut = comment.rsplit_once("](").is_some_and(|(_, address)| !address.contains(')'));
    let whole = if is_cut { format!("{comment})") } else { comment.to_owned() };
    let words = Parser::new(&whole).map(|event| match event {
        Event::Text(text) | Event::Code(text) => text.into_string(),
        Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock) => {
            " ".to_owned()
        }
        _ => String::new(),
    });
    one_line(&words.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(kind: Kind, data: Value) -> Value {
        let notification = Notification::for_test(kind, data);
        message_of(&notification, Some("여행"), 3)["aps"]["alert"].clone()
    }

    #[test]
    fn says_with_the_keys_of_the_application() {
        let comment = |text: &str| json!({ "threadId": "a", "text": text });
        for (kind, data, key, text) in [
            (Kind::Comment, comment("좋아요"), "push.comment", "좋아요"),
            (Kind::Comment, comment(""), "push.short.comment", ""),
            (Kind::Reply, comment("**둘째** 줄\n\n셋째"), "push.reply", "둘째 줄 셋째"),
            (Kind::Mention, comment("[@하나](/app/u/1) 봐 줘"), "push.mention", "@하나 봐 줘"),
            (
                Kind::Mention,
                json!({ "blockId": "a", "text": "본문의 글" }),
                "push.short.mention",
                "",
            ),
            (Kind::Assigned, json!({ "text": "담당" }), "push.assigned", "담당"),
            (Kind::Suggestion, comment("이렇게"), "push.suggestion", "이렇게"),
            (Kind::Suggestion, json!({ "outcome": "accepted" }), "push.suggestionTaken", ""),
            (Kind::Suggestion, json!({ "outcome": "rejected" }), "push.suggestionLeft", ""),
            (Kind::Invite, json!({ "from": "하나" }), "push.invite", ""),
            (Kind::AccessRequest, json!({}), "push.accessRequest", ""),
            (Kind::AccessRequest, json!({ "isGranted": true }), "push.accessGranted", ""),
            (Kind::Reminder, json!({ "at": "2026-12-31T00:00:00Z" }), "push.reminder", ""),
            (Kind::Webhook, json!({}), "push.other", ""),
        ] {
            let alert = told(kind, data);
            assert_eq!((&alert["loc-key"], &alert["title"]), (&json!(key), &json!("여행")));
            assert_eq!(alert["loc-args"], json!(["하나", text, ""]), "{key}");
        }
        let reaction = told(Kind::Reaction, json!({ "threadId": "a", "text": "좋아요", "emoji": "👍" }));
        assert_eq!(reaction["loc-args"], json!(["하나", "좋아요", "👍"]));
        let automation = told(Kind::Automation, json!({ "name": "마감", "text": "내일까지" }));
        assert_eq!(automation["loc-args"], json!(["마감", "내일까지", ""]));
        let failed = told(Kind::Automation, json!({ "name": "마감", "failure": { "code": "A" } }));
        assert_eq!(failed["loc-key"], "push.automationFailed");
    }

    #[test]
    fn says_little_when_titles_are_hidden() {
        let notification = Notification::for_test(Kind::AccessRequest, json!({ "title": "비밀", "text": "비밀" }));
        let message = message_of(&notification, None, 1);
        assert_eq!(
            message["aps"]["alert"],
            json!({ "title-loc-key": "push.app", "loc-key": "push.kind.access_request" })
        );
        assert!(!message.to_string().contains("비밀") && !message.to_string().contains("하나"));
        let nameless = message_of(&notification, Some(""), 1);
        assert_eq!(nameless["aps"]["alert"]["title-loc-key"], "push.nameless");
        assert!(nameless["aps"]["alert"]["title"].is_null());
    }

    #[test]
    fn keeps_the_words_of_comments() {
        assert_eq!(words_of("[지도.png](/app/f/1)\n[표.csv](/app/f/2)"), "지도.png 표.csv");
        assert_eq!(words_of("보기 [지도.png](/app/f/12"), "보기 지도.png");
        assert_eq!(words_of("![그림](/app/f/1)"), "그림");
        assert_eq!(words_of("**하나**의 글"), "하나의 글");
        assert_eq!(words_of("`x` < 3 & 하나"), "x < 3 & 하나");
        assert_eq!(words_of("  \n"), "");
    }

    #[test]
    fn stays_small_enough() {
        let long = "\u{1f600}".repeat(200);
        let data = json!({ "threadId": "a", "text": long, "emoji": "👍" });
        let notification = Notification::for_test(Kind::Reaction, data);
        let message = message_of(&notification, Some(&long), 1_000_000);
        assert!(message.to_string().len() < crate::apns::MAX_MESSAGE_BYTES);
    }
}
