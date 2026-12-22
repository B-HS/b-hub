use axum::body::Bytes;
use lettre::{
    Message,
    message::{
        Attachment, Mailbox, MultiPart, MultiPartBuilder, SinglePart,
        header::{ContentType, ContentTypeErr},
    },
};
use uuid::Uuid;

use super::{remote::EmailAddress, text};

/// A message that is about to be sent.
#[derive(Default)]
pub struct OutgoingMessage {
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    /// The conversation on Gmail to which the message belongs.
    pub thread_id: Option<String>,
    pub files: Vec<OutgoingFile>,
}

pub struct OutgoingFile {
    pub content: Bytes,
    pub filename: String,
    pub mime_type: String,
    /// Set when the message shows the file itself.
    pub content_id: Option<String>,
}

/// Why a message cannot be sent in its current form.
#[derive(Debug, thiserror::Error)]
pub enum InvalidMessage {
    #[error("invalid address: {0}")]
    Address(#[from] lettre::address::AddressError),
    #[error("invalid type of a file: {0}")]
    FileType(#[from] ContentTypeErr),
    #[error("invalid message: {0}")]
    Message(#[from] lettre::error::Error),
}

/// Whether the recipients of blind copies are named in the message, from where only Gmail reads and removes them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BlindCopies {
    Named,
    Hidden,
}

enum Content {
    Single(SinglePart),
    Multi(MultiPart),
}

impl Content {
    fn inside(self, container: MultiPartBuilder) -> MultiPart {
        match self {
            Self::Single(part) => container.singlepart(part),
            Self::Multi(part) => container.multipart(part),
        }
    }

    /// Puts files next to the content.
    fn with_files(self, container: MultiPartBuilder, files: Vec<&OutgoingFile>) -> Result<Self, InvalidMessage> {
        if files.is_empty() {
            return Ok(self);
        }
        let parts = files.into_iter().map(OutgoingFile::part).collect::<Result<Vec<_>, _>>()?;
        Ok(Self::Multi(parts.into_iter().fold(self.inside(container), MultiPart::singlepart)))
    }
}

impl OutgoingFile {
    fn part(&self) -> Result<SinglePart, InvalidMessage> {
        let part = match &self.content_id {
            Some(id) => Attachment::new_inline_with_name(id.clone(), self.filename.clone()),
            None => Attachment::new(self.filename.clone()),
        };
        Ok(part.body(self.content.to_vec(), ContentType::parse(&self.mime_type)?))
    }
}

fn mailbox(address: &EmailAddress) -> Result<Mailbox, InvalidMessage> {
    let name = (!address.name.is_empty()).then(|| address.name.clone());
    Ok(Mailbox::new(name, address.address.parse()?))
}

impl OutgoingMessage {
    /// Writes the message in the format that mail servers exchange.
    pub fn compose(&self, sender: &str, blind_copies: BlindCopies) -> Result<Message, InvalidMessage> {
        let domain = sender.rsplit('@').next().unwrap_or_default();
        let mut message = Message::builder()
            .from(Mailbox::new(None, sender.parse()?))
            .subject(&self.subject)
            .date_now()
            .message_id(Some(format!("<{}@{domain}>", Uuid::new_v4())));
        for address in &self.to {
            message = message.to(mailbox(address)?);
        }
        for address in &self.cc {
            message = message.cc(mailbox(address)?);
        }
        for address in &self.bcc {
            message = message.bcc(mailbox(address)?);
        }
        if blind_copies == BlindCopies::Named {
            message = message.keep_bcc();
        }
        if let Some(id) = &self.in_reply_to {
            message = message.in_reply_to(id.clone());
        }
        if let Some(ids) = &self.references {
            message = message.references(ids.clone());
        }
        let (embedded, attached) = self.files.iter().partition(|file| file.content_id.is_some());
        let content = self
            .body()
            .with_files(MultiPart::related(), embedded)?
            .with_files(MultiPart::mixed(), attached)?;
        Ok(match content {
            Content::Single(part) => message.singlepart(part)?,
            Content::Multi(part) => message.multipart(part)?,
        })
    }

    fn body(&self) -> Content {
        let text = self.text.clone().or_else(|| self.html.as_deref().map(text::from_html));
        match (&self.html, text) {
            (Some(html), Some(text)) => Content::Multi(MultiPart::alternative_plain_html(text, html.clone())),
            (_, text) => Content::Single(SinglePart::plain(text.unwrap_or_default())),
        }
    }
}

#[cfg(test)]
mod tests {
    use mail_parser::MessageParser;

    use super::*;

    fn address(name: &str, address: &str) -> EmailAddress {
        EmailAddress {
            name: name.to_owned(),
            address: address.to_owned(),
        }
    }

    fn file(name: &str, mime_type: &str, content_id: Option<&str>) -> OutgoingFile {
        OutgoingFile {
            content: Bytes::from_static(b"file"),
            filename: name.to_owned(),
            mime_type: mime_type.to_owned(),
            content_id: content_id.map(str::to_owned),
        }
    }

    #[test]
    fn nests_text_and_files() {
        let message = OutgoingMessage {
            to: vec![address("받는 사람", "to@example.test")],
            bcc: vec![address("", "hidden@example.test")],
            subject: "제목".to_owned(),
            html: Some("<p>본문</p><img src=\"cid:logo\">".to_owned()),
            files: vec![
                file("문서.pdf", "application/pdf", None),
                file("logo.png", "image/png", Some("logo")),
            ],
            ..OutgoingMessage::default()
        };
        let composed = message.compose("me@example.test", BlindCopies::Hidden).unwrap();
        assert_eq!(composed.envelope().to().len(), 2);
        let named = message.compose("me@example.test", BlindCopies::Named).unwrap().formatted();
        assert!(MessageParser::new().parse(&named).unwrap().bcc().is_some());

        let source = composed.formatted();
        let parsed = MessageParser::new().parse(&source).unwrap();
        assert!(parsed.bcc().is_none());
        assert_eq!(parsed.subject(), Some("제목"));
        assert_eq!(parsed.body_text(0).unwrap(), "본문");
        let mixed: Vec<_> = parsed.root_part().children().collect();
        assert!(mixed[0].is_content_type("multipart", "related"));
        assert_eq!(mixed[1].attachment_name(), Some("문서.pdf"));
        let related: Vec<_> = mixed[0].children().collect();
        assert!(related[0].is_content_type("multipart", "alternative"));
        assert_eq!(related[1].content_id(), Some("logo"));
        assert_eq!(related[1].decoded().as_ref(), b"file");
    }

    #[test]
    fn sends_plain_text_alone() {
        let message = OutgoingMessage {
            to: vec![address("", "to@example.test")],
            text: Some("본문".to_owned()),
            ..OutgoingMessage::default()
        };
        let source = message.compose("me@example.test", BlindCopies::Hidden).unwrap().formatted();
        let parsed = MessageParser::new().parse(&source).unwrap();
        assert!(parsed.root_part().is_content_type("text", "plain"));
        assert_eq!(parsed.body_text(0).unwrap(), "본문");
    }

    #[test]
    fn refuses_invalid_addresses() {
        let message = OutgoingMessage {
            to: vec![address("", "nowhere")],
            ..OutgoingMessage::default()
        };
        let composed = message.compose("me@example.test", BlindCopies::Hidden);
        assert!(matches!(composed, Err(InvalidMessage::Address(_))));
    }
}
