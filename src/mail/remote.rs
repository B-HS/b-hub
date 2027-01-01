//! What mail servers tell about folders and messages, independent of how they are asked.

use std::{collections::HashSet, fmt::Write};

use axum::body::Bytes;
use base64::{Engine, prelude::BASE64_STANDARD};
use garde::Validate;
use mail_parser::{AddressList, Headers, Message, MessageParser, MessagePart, PartKind, TextList};
use serde::{Deserialize, Serialize};

use super::text;
use crate::{text::truncated, time::Timestamp};

const MAX_THREAD_ID_CHARS: usize = 255;
const MAX_SNIPPET_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
pub struct EmailAddress {
    #[serde(default)]
    #[garde(skip)]
    pub name: String,
    #[garde(email)]
    pub address: String,
}

/// Kinds of folders in the order in which they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum FolderKind {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Spam,
    Trash,
    Custom,
}

pub struct RemoteFolder {
    pub id: String,
    pub name: String,
    pub kind: FolderKind,
}

#[derive(Clone, Copy, Default)]
pub struct FolderCounts {
    pub messages: i32,
    pub unread: i32,
}

pub struct RemoteMessage {
    pub id: String,
    pub uid: Option<i32>,
    pub thread_id: Option<String>,
    pub envelope: Envelope,
    pub html: Option<String>,
    pub text: Option<String>,
    pub snippet: Option<String>,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_draft: bool,
    pub received_at: Option<Timestamp>,
    pub attachments: Vec<RemoteAttachment>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RemoteAttachment {
    pub id: String,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
    pub size_bytes: Option<i32>,
    pub content_id: Option<String>,
    /// Whether the message shows the file, so that it need not be listed.
    pub is_inline: bool,
    /// Whether the text shows the file, also when its sender calls it an attachment.
    pub is_shown: bool,
}

pub struct RemoteFile {
    pub content: Bytes,
    pub filename: Option<String>,
    pub mime_type: Option<String>,
}

/// What happened in a folder since it was last looked at.
#[derive(Default)]
pub struct Changes {
    pub messages: Vec<RemoteMessage>,
    pub deleted_ids: Vec<String>,
    pub moved_out: Vec<MovedOut>,
    /// Where to continue next time.
    pub cursor: Option<String>,
}

/// A message that still exists, but not in the folder that was looked at.
pub struct MovedOut {
    pub id: String,
    pub remaining_folder_ids: Vec<String>,
}

/// Some older messages of a folder.
pub struct Batch {
    pub messages: Vec<RemoteMessage>,
    /// Where even older messages continue. Missing when there are none.
    pub cursor: Option<String>,
    pub total_estimate: Option<i32>,
}

#[derive(Clone, Copy)]
pub enum Flag {
    Read,
    Starred,
}

/// The header fields of a message that the mailbox shows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Envelope {
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub from: Option<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: Option<String>,
    pub sent_at: Option<Timestamp>,
}

impl Envelope {
    /// Reads header fields that were already split into names and values.
    pub fn from_fields<'a>(fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut head = String::new();
        for (name, value) in fields {
            write!(head, "{name}: {value}\r\n").expect("writing to a string cannot fail");
        }
        head.push_str("\r\n");
        MessageParser::new()
            .parse_headers(&head)
            .map_or_default(|message| Self::read(message.root().headers()))
    }

    fn read(headers: Headers<'_>) -> Self {
        let addresses = |list: Option<AddressList<'_>>| list.map_or_default(email_addresses);
        Self {
            message_id: headers.message_id().map(|id| format!("<{id}>")),
            in_reply_to: headers.in_reply_to().and_then(message_ids),
            references: headers.references().and_then(message_ids),
            from: addresses(headers.from()).into_iter().next(),
            to: addresses(headers.to()),
            cc: addresses(headers.cc()),
            bcc: addresses(headers.bcc()),
            subject: headers.subject().filter(|subject| !subject.is_empty()).map(str::to_owned),
            sent_at: headers
                .date()
                .filter(mail_parser::DateTime::is_valid)
                .and_then(|date| Timestamp::from_millis(date.to_timestamp() * 1000)),
        }
    }

    /// Names a conversation after its first message.
    fn thread_id(&self) -> Option<String> {
        [&self.references, &self.in_reply_to, &self.message_id]
            .into_iter()
            .flatten()
            .find_map(|ids| ids.split(' ').next())
            .map(|id| truncated(id, MAX_THREAD_ID_CHARS))
    }
}

fn message_ids(ids: TextList<'_>) -> Option<String> {
    let ids: Vec<_> = ids.iter().map(|id| format!("<{id}>")).collect();
    (!ids.is_empty()).then(|| ids.join(" "))
}

fn email_addresses(list: AddressList<'_>) -> Vec<EmailAddress> {
    list.mailboxes()
        .filter_map(|mailbox| {
            Some(EmailAddress {
                name: mailbox.name().unwrap_or_default().trim().to_owned(),
                address: mailbox.address()?.trim().to_owned(),
            })
        })
        .collect()
}

/// The state of a message that is not part of the message itself.
#[derive(Clone, Copy)]
pub struct MessageState {
    pub uid: u32,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_draft: bool,
    pub received_at: Option<Timestamp>,
}

impl RemoteMessage {
    /// Reads a message as it was sent.
    pub fn parse(source: &[u8], state: MessageState) -> Self {
        let message = MessageParser::new().parse(source);
        let envelope = message.as_ref().map_or_default(|message| Envelope::read(message.root().headers()));
        let markup = message.as_ref().and_then(markup);
        let shown = markup.as_deref().map_or_default(text::referenced_content_ids);
        let html = message.as_ref().zip(markup).map(|(message, markup)| with_files(message, &markup));
        let text = message
            .as_ref()
            .and_then(text_body)
            .or_else(|| html.as_deref().map(text::from_html).filter(|text| !text.is_empty()));
        let mut attachments = Vec::new();
        if let Some(message) = &message {
            collect_attachments(message.root_part(), None, "", &shown, &mut attachments);
        }
        Self {
            id: state.uid.to_string(),
            uid: state.uid.try_into().ok(),
            thread_id: envelope.thread_id(),
            snippet: text.as_deref().map(|text| truncated(text, MAX_SNIPPET_CHARS)),
            envelope,
            html,
            text,
            is_read: state.is_read,
            is_starred: state.is_starred,
            is_draft: state.is_draft,
            received_at: state.received_at,
            attachments,
        }
    }
}

fn text_body(message: &Message<'_>) -> Option<String> {
    let texts: Vec<_> = message
        .text_body()
        .filter(|part| matches!(part.kind(), PartKind::Text))
        .filter_map(|part| part.text())
        .collect();
    Some(texts.join("\n").replace("\r\n", "\n")).filter(|text| !text.is_empty())
}

/// Joins the markup of a message.
fn markup(message: &Message<'_>) -> Option<String> {
    let parts: Vec<_> = message
        .html_body()
        .filter(|part| matches!(part.kind(), PartKind::Html))
        .filter_map(|part| part.text())
        .collect();
    (!parts.is_empty()).then(|| parts.join("<br/>\n").replace("\r\n", "\n"))
}

/// Embeds the files that markup shows, because they cannot be opened without the message.
fn with_files(message: &Message<'_>, markup: &str) -> String {
    let embedded = |reference: &regex::Captures<'_>| {
        let file = message.parts().find(|part| part.content_id() == Some(&reference[1]));
        file.map_or_else(
            || reference[0].to_owned(),
            |file| {
                let mime_type = mime_type(&file).unwrap_or_default();
                format!("data:{mime_type};base64,{}", BASE64_STANDARD.encode(file.decoded()))
            },
        )
    };
    text::replace_content_ids(markup, embedded)
}

fn mime_type(part: &MessagePart<'_>) -> Option<String> {
    let content_type = part.content_type()?;
    Some(format!("{}/{}", content_type.ctype(), content_type.subtype()?).to_lowercase())
}

/// Lists the files in a message under the numbers by which mail servers know them.
fn collect_attachments(
    part: MessagePart<'_>,
    parent: Option<&MessagePart<'_>>,
    number: &str,
    shown: &HashSet<String>,
    found: &mut Vec<RemoteAttachment>,
) {
    let below = |index: usize| {
        if number.is_empty() {
            index.to_string()
        } else {
            format!("{number}.{index}")
        }
    };
    let disposition = part.content_disposition();
    if !number.is_empty() && disposition.is_some_and(|disposition| disposition.is_attachment() || disposition.is_inline()) {
        let content_id = part.content_id().map(str::to_owned);
        found.push(RemoteAttachment {
            id: number.to_owned(),
            filename: part.attachment_name().map(str::to_owned),
            mime_type: mime_type(&part),
            size_bytes: part.raw_body().len().try_into().ok(),
            is_shown: content_id.as_ref().is_some_and(|id| shown.contains(id)),
            is_inline: content_id.is_some() && parent.is_some_and(|parent| parent.is_content_type("multipart", "related")),
            content_id,
        });
    }
    for (index, child) in part.children().enumerate() {
        collect_attachments(child, Some(&part), &below(index + 1), shown, found);
    }
    if let Some(nested) = part.nested() {
        let root = nested.root_part();
        let number = if root.is_multipart() { number.to_owned() } else { below(1) };
        collect_attachments(root, None, &number, shown, found);
    }
}

/// Decodes one part of a message, given its header and its body.
pub fn decode_part(head: &[u8], body: &[u8]) -> Option<RemoteFile> {
    let source = [head, body].concat();
    let message = MessageParser::new().parse(&source)?;
    let part = message.root_part();
    Some(RemoteFile {
        content: part.decoded().into_owned().into(),
        filename: part.attachment_name().map(str::to_owned),
        mime_type: mime_type(&part),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = concat!(
        "From: =?UTF-8?B?67O064K47IKs656M?= <from@example.test>\r\n",
        "To: \"Kim, A\" <a@example.test>, b@example.test\r\n",
        "Subject: =?UTF-8?B?7KCc66qp?=\r\n",
        "Date: Mon, 5 Jan 2026 09:00:00 +0900\r\n",
        "Message-ID: <3@example.test>\r\n",
        "In-Reply-To: <2@example.test>\r\n",
        "References: <1@example.test>\r\n <2@example.test>\r\n",
        "Content-Type: multipart/mixed; boundary=mixed\r\n\r\n",
        "--mixed\r\nContent-Type: multipart/related; boundary=related\r\n\r\n",
        "--related\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>본문</p><img src=\"cid:logo\"><img src=\"cid:none\">\r\n",
        "--related\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\nContent-Disposition: inline; filename=logo.png\r\n",
        "Content-Transfer-Encoding: base64\r\n\r\nbG9nbw==\r\n--related--\r\n",
        "--mixed\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*=UTF-8''%EB%AC%B8%EC%84%9C.pdf\r\n",
        "Content-Transfer-Encoding: base64\r\n\r\ncGRm\r\n--mixed--\r\n",
    );

    fn state() -> MessageState {
        MessageState {
            uid: 7,
            is_read: true,
            is_starred: false,
            is_draft: false,
            received_at: None,
        }
    }

    #[test]
    fn reads_a_message() {
        let message = RemoteMessage::parse(MESSAGE.as_bytes(), state());
        let address = |name: &str, address: &str| EmailAddress {
            name: name.to_owned(),
            address: address.to_owned(),
        };
        assert_eq!(message.envelope.from, Some(address("보낸사람", "from@example.test")));
        assert_eq!(
            message.envelope.to,
            [address("Kim, A", "a@example.test"), address("", "b@example.test")]
        );
        assert_eq!(message.envelope.subject.as_deref(), Some("제목"));
        assert_eq!(message.envelope.message_id.as_deref(), Some("<3@example.test>"));
        assert_eq!(message.envelope.references.as_deref(), Some("<1@example.test> <2@example.test>"));
        assert_eq!(message.envelope.sent_at.unwrap().to_string(), "2026-01-05T00:00:00.000Z");
        assert_eq!(message.thread_id.as_deref(), Some("<1@example.test>"));
        assert_eq!(
            message.html.as_deref(),
            Some("<p>본문</p><img src=\"data:image/png;base64,bG9nbw==\"><img src=\"cid:none\">")
        );
        assert_eq!(message.text.as_deref(), Some("본문"));
        assert_eq!(
            message.attachments,
            [
                RemoteAttachment {
                    id: "1.2".to_owned(),
                    filename: Some("logo.png".to_owned()),
                    mime_type: Some("image/png".to_owned()),
                    size_bytes: Some(8),
                    content_id: Some("logo".to_owned()),
                    is_inline: true,
                    is_shown: true,
                },
                RemoteAttachment {
                    id: "2".to_owned(),
                    filename: Some("문서.pdf".to_owned()),
                    mime_type: Some("application/pdf".to_owned()),
                    size_bytes: Some(4),
                    content_id: None,
                    is_inline: false,
                    is_shown: false,
                },
            ]
        );
    }

    #[test]
    fn reads_separate_header_fields() {
        let envelope = Envelope::from_fields([("From", "홍길동 <hong@example.test>"), ("message-id", "<a@b>"), ("Date", "never")]);
        assert_eq!(envelope.from.unwrap().name, "홍길동");
        assert_eq!(envelope.message_id.as_deref(), Some("<a@b>"));
        assert_eq!(envelope.sent_at, None);
        assert_eq!(envelope.to, []);
    }

    #[test]
    fn decodes_a_part() {
        let head = b"Content-Type: text/plain; charset=euc-kr; name=a.txt\r\nContent-Transfer-Encoding: base64\r\n\r\n";
        let file = decode_part(head, b"sKE=").unwrap();
        assert_eq!(file.content, b"\xb0\xa1".as_slice());
        assert_eq!(file.filename.as_deref(), Some("a.txt"));
        assert_eq!(file.mime_type.as_deref(), Some("text/plain"));
    }

    #[test]
    fn survives_damaged_messages() {
        for source in ["", "\r\n", "no header", "Content-Type: multipart/mixed; boundary=x\r\n\r\n--x"] {
            let message = RemoteMessage::parse(source.as_bytes(), state());
            assert!(message.attachments.is_empty(), "{source}");
        }
    }
}
