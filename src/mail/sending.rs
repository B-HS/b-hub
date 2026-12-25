use std::sync::LazyLock;

use garde::Validate;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{
    MAX_FILE_BYTES, Mail,
    message::Message,
    outgoing::{OutgoingFile, OutgoingMessage},
    remote::EmailAddress,
    text::{self, escape_html},
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewMail {
    #[garde(range(min = 1))]
    account_id: i32,
    #[garde(length(min = 1), dive)]
    to: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    cc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    bcc: Vec<EmailAddress>,
    #[garde(length(chars, max = 1000), custom(single_line))]
    subject: String,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_html: Option<String>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_text: Option<String>,
    #[serde(default)]
    #[garde(inner(range(min = 1)))]
    attachment_ids: Vec<i32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_html: Option<String>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_text: Option<String>,
    /// Defaults to the sender of the original message.
    #[garde(dive)]
    to: Option<Vec<EmailAddress>>,
    #[serde(default)]
    #[garde(dive)]
    cc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    bcc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(inner(range(min = 1)))]
    attachment_ids: Vec<i32>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct Forwarding {
    #[garde(length(min = 1), dive)]
    to: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    cc: Vec<EmailAddress>,
    #[serde(default)]
    #[garde(dive)]
    bcc: Vec<EmailAddress>,
    #[garde(inner(length(chars, max = 1_000_000)))]
    body_html: Option<String>,
    #[serde(default)]
    #[garde(inner(range(min = 1)))]
    attachment_ids: Vec<i32>,
}

/// The identifier that the mail server gave to a message.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    message_id: String,
}

pub fn single_line(text: &str, _: &()) -> garde::Result {
    if text.contains(['\r', '\n']) {
        return Err(Reason::InvalidFormat.into());
    }
    Ok(())
}

/// Puts a prefix before a subject, unless it already has one of the same meaning.
fn prefixed(subject: Option<&str>, prefix: &str, existing: &Regex) -> String {
    let subject = subject.unwrap_or_default();
    let prefixed = if existing.is_match(subject) {
        subject.to_owned()
    } else {
        format!("{prefix} {subject}")
    };
    prefixed.chars().filter(|char| !char.is_ascii_control()).collect()
}

fn reply_subject(subject: Option<&str>) -> String {
    static EXISTING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:re|회신|답장)\s*:").expect("the pattern is valid"));
    prefixed(subject, "Re:", &EXISTING)
}

fn forwarding_subject(subject: Option<&str>) -> String {
    static EXISTING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:fwd?|전달)\s*:").expect("the pattern is valid"));
    prefixed(subject, "Fwd:", &EXISTING)
}

/// Names the message being answered after those that it answered itself.
pub fn references(earlier: Option<&str>, message_id: Option<&str>) -> Option<String> {
    let ids: Vec<_> = [earlier, message_id].into_iter().flatten().filter(|ids| !ids.is_empty()).collect();
    (!ids.is_empty()).then(|| ids.join(" "))
}

fn forwarded_body(comment: Option<&str>, original: &Message) -> String {
    let sender = original.summary.from_address.as_ref().map_or("", |sender| sender.address.as_str());
    let body = match (&original.body_html, &original.body_text) {
        (Some(html), _) => html.clone(),
        (None, Some(text)) => escape_html(text).replace("\r\n", "<br/>").replace('\n', "<br/>"),
        (None, None) => String::new(),
    };
    format!(
        "{}<br/><br/>---------- Forwarded message ----------<br/>From: {}<br/>Subject: {}<br/><br/>{body}",
        comment.unwrap_or_default(),
        escape_html(sender),
        escape_html(original.summary.subject.as_deref().unwrap_or_default()),
    )
}

impl Mail {
    pub async fn send(&self, user_id: &str, mail: NewMail) -> Result<Sent> {
        let message = OutgoingMessage {
            files: self.uploads(user_id, &mail.attachment_ids).await?,
            to: mail.to,
            cc: mail.cc,
            bcc: mail.bcc,
            subject: mail.subject,
            html: mail.body_html,
            text: mail.body_text,
            ..OutgoingMessage::default()
        };
        self.deliver(user_id, mail.account_id, &message).await
    }

    pub async fn reply(&self, user_id: &str, message_id: i32, reply: Reply) -> Result<Sent> {
        let (original, files) = tokio::try_join!(
            self.open_message(user_id, message_id, true),
            self.uploads(user_id, &reply.attachment_ids)
        )?;
        let original = original.summary;
        let sender = || original.from_address.iter().map(|sender| sender.0.clone()).collect();
        let message = OutgoingMessage {
            to: reply.to.unwrap_or_else(sender),
            cc: reply.cc,
            bcc: reply.bcc,
            subject: reply_subject(original.subject.as_deref()),
            html: reply.body_html,
            text: reply.body_text,
            references: references(original.references_header.as_deref(), original.message_id_header.as_deref()),
            in_reply_to: original.message_id_header,
            thread_id: original.thread_id,
            files,
        };
        self.deliver(user_id, original.account_id, &message).await
    }

    pub async fn forward(&self, user_id: &str, message_id: i32, forwarding: Forwarding) -> Result<Sent> {
        let (original, uploads) = tokio::try_join!(
            self.open_message(user_id, message_id, true),
            self.uploads(user_id, &forwarding.attachment_ids)
        )?;
        let body = forwarded_body(forwarding.body_html.as_deref(), &original);
        let mut total_bytes = body.len() + uploads.iter().map(|file| file.content.len()).sum::<usize>();
        let shown = original.body_html.as_deref().map_or_default(text::referenced_content_ids);
        let mut files = Vec::with_capacity(original.attachments.len() + uploads.len());
        for attachment in &original.attachments {
            if total_bytes > MAX_FILE_BYTES {
                break;
            }
            let file = self.load_attachment(user_id, &original, attachment).await?;
            total_bytes += file.content.len();
            files.push(OutgoingFile {
                content: file.content,
                filename: file.filename,
                mime_type: file.mime_type,
                content_id: attachment.content_id.clone().filter(|id| shown.contains(id)),
            });
        }
        if total_bytes > MAX_FILE_BYTES {
            return Err(AppError::MailUploadTooLarge);
        }
        files.extend(uploads);
        let message = OutgoingMessage {
            to: forwarding.to,
            cc: forwarding.cc,
            bcc: forwarding.bcc,
            subject: forwarding_subject(original.summary.subject.as_deref()),
            html: Some(body),
            files,
            ..OutgoingMessage::default()
        };
        self.deliver(user_id, original.summary.account_id, &message).await
    }

    async fn deliver(&self, user_id: &str, account_id: i32, message: &OutgoingMessage) -> Result<Sent> {
        let access = self.access(account_id, user_id).await?;
        let sent = access.send(message).await;
        let message_id = sent.map_err(|error| AppError::MailSendFailed(text::without_hosts(&error.to_string())))?;
        Ok(Sent { message_id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_prefix_once() {
        assert_eq!(reply_subject(Some("안내")), "Re: 안내");
        assert_eq!(reply_subject(Some("RE : 안내")), "RE : 안내");
        assert_eq!(reply_subject(Some("답장: 안내")), "답장: 안내");
        assert_eq!(reply_subject(None), "Re: ");
        assert_eq!(forwarding_subject(Some("Fw: 안내")), "Fw: 안내");
        assert_eq!(forwarding_subject(Some("Re: 안\r\n내")), "Fwd: Re: 안내");
    }

    #[test]
    fn continues_a_conversation() {
        assert_eq!(references(Some("<1>"), Some("<2>")).as_deref(), Some("<1> <2>"));
        assert_eq!(references(None, Some("<2>")).as_deref(), Some("<2>"));
        assert_eq!(references(Some(""), None), None);
    }
}
