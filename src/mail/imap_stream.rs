//! Reads what IMAP servers send, and ends connections to those that announce more than they may send.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};

use async_imap::imap_proto::Response;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Enough for names, which are all that servers send as literals unless they are asked for a message.
pub const MAX_NAME_BYTES: usize = 64 * 1024;
/// Lines only take as much memory as was really sent. The longest ones list the numbers of all messages in a folder.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
/// Much more than the two parts of a message that are fetched at once. Each of them makes the response be read again.
const MAX_LITERALS_PER_RESPONSE: usize = 16;
const EMPTY_LITERAL: &[u8] = b"{0}\r\n";

/// A connection to an IMAP server.
///
/// Servers send some texts as literals, whose size they announce at the end of the line before, such as `{120}`. The IMAP library
/// reserves that much memory before anything of it has arrived. So whoever announces too much is not listened to any more, and the
/// library never gets to know.
#[derive(Debug)]
pub struct ImapStream<S> {
    stream: S,
    max_literal_bytes: usize,
    /// The response that is being received, without the content of its literals.
    response: Vec<u8>,
    literals: usize,
    /// How much of the current literal has not arrived yet.
    missing_bytes: usize,
}

/// Finds where the size of a literal is announced at the end of a line. Sizes that are too long to be read are the largest of all.
fn announcement(line: &[u8]) -> Option<(usize, usize)> {
    let line = line.strip_suffix(b"}\r\n")?;
    let start = line.iter().rposition(|byte| !byte.is_ascii_digit())?;
    let digits = str::from_utf8(&line[start + 1..]).ok()?;
    (line[start] == b'{' && !digits.is_empty()).then(|| (start, digits.parse().unwrap_or(usize::MAX)))
}

/// Whether the library takes an announcement for one after the given beginning of a response. It does not in the text of a status,
/// for example. The brackets are the content of a literal, after which the library waits for more. Otherwise they would end
/// whatever they belong to, and there are too many of them.
fn expects_literal(beginning: &[u8]) -> bool {
    let response = [beginning, b"{4}\r\n))))"].concat();
    Response::parse(&response).is_err_and(|error| error.is_incomplete())
}

impl<S> ImapStream<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            max_literal_bytes: MAX_NAME_BYTES,
            response: Vec::new(),
            literals: 0,
            missing_bytes: 0,
        }
    }

    pub fn into_inner(self) -> S {
        self.stream
    }

    pub fn allow_literals_of(&mut self, max_bytes: usize) {
        self.max_literal_bytes = max_bytes;
    }

    /// Follows what the server sends in the same way as the library will.
    fn follow(&mut self, mut received: &[u8]) -> io::Result<()> {
        loop {
            let (content, rest) = received.split_at(self.missing_bytes.min(received.len()));
            self.missing_bytes -= content.len();
            let line_end = rest.iter().position(|byte| *byte == b'\n').map(|position| position + 1);
            let (line, rest) = rest.split_at(line_end.unwrap_or(rest.len()));
            self.response.extend_from_slice(line);
            if self.response.len() > MAX_LINE_BYTES {
                return Err(io::Error::other("the mail server sends a line without an end"));
            }
            if line_end.is_none() {
                return Ok(());
            }
            self.end_line()?;
            received = rest;
        }
    }

    fn end_line(&mut self) -> io::Result<()> {
        if let Some((start, size)) = announcement(&self.response) {
            if size > self.max_literal_bytes || start > MAX_NAME_BYTES || self.literals == MAX_LITERALS_PER_RESPONSE {
                return Err(io::Error::other("the mail server announces too much"));
            }
            self.response.truncate(start);
            if expects_literal(&self.response) {
                self.response.extend_from_slice(EMPTY_LITERAL);
                self.literals += 1;
                self.missing_bytes = size;
                return Ok(());
            }
        }
        self.response.clear();
        self.literals = 0;
        Ok(())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for ImapStream<S> {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let known_bytes = buffer.filled().len();
        ready!(Pin::new(&mut this.stream).poll_read(context, buffer))?;
        Poll::Ready(this.follow(&buffer.filled()[known_bytes..]))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for ImapStream<S> {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(context, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = 100;

    /// Whether everything may be sent, no matter how it is cut into pieces.
    fn is_allowed(sent: &str) -> bool {
        let follow = |piece_bytes: usize| {
            let mut stream = ImapStream::new(());
            stream.allow_literals_of(MAX);
            sent.as_bytes()
                .chunks(piece_bytes)
                .try_for_each(|piece| stream.follow(piece))
                .is_ok()
        };
        let is_allowed = follow(sent.len());
        for piece_bytes in [1, 2, 7] {
            assert_eq!(follow(piece_bytes), is_allowed, "{piece_bytes} {sent:?}");
        }
        is_allowed
    }

    fn literal(content: &str) -> String {
        format!("{{{}}}\r\n{content}", content.len())
    }

    #[test]
    fn finds_announced_sizes() {
        assert_eq!(announcement(b"* LIST () \"/\" {12}\r\n"), Some((14, 12)));
        assert_eq!(announcement(b"{99999999999999999999999999}\r\n"), Some((0, usize::MAX)));
        for line in ["{}\r\n", "12}\r\n", "{12}\n", "{12} \r\n", "{1a}\r\n", "{12}", "\r\n", ""] {
            assert_eq!(announcement(line.as_bytes()), None, "{line:?}");
        }
    }

    #[test]
    fn refuses_literals_that_are_too_large() {
        for sent in [
            "* LIST () \"/\" {101}\r\n",
            "* OK ready\r\n* LIST () \"/\" {500000000}\r\n",
            "* 1 FETCH (UID 1 BODY[] {4294967296}\r\n",
            "* OK [BADCHARSET ({101}\r\n",
        ] {
            assert!(!is_allowed(sent), "{sent:?}");
        }
        assert!(is_allowed("* LIST () \"/\" {100}\r\n"));
    }

    /// Mails may contain anything, also what would be an announcement elsewhere.
    #[test]
    fn does_not_look_into_literals() {
        let content = "a {999}\r\n* LIST () \"/\" {999}\r\n";
        let fetched = format!(
            "* 1 FETCH (BODY[1.MIME] {} BODY[1] {} UID 1)\r\n",
            literal(content),
            literal(content)
        );
        assert!(is_allowed(&fetched));
        assert!(is_allowed(&fetched.repeat(20)));
        assert!(!is_allowed(&format!("{fetched}* LIST () \"/\" {{999}}\r\n")));
    }

    /// Otherwise a server could hide an announcement where only the library finds it.
    #[test]
    fn is_not_misled_by_what_the_library_takes_for_text() {
        for beginning in [
            "* OK ready",
            "+ go on",
            "A1 NO [ALERT] full",
            "* 1 FETCH (XTEXT (",
            "* 1 FETCH (UID 1 XTEXT a",
            "* 1 FETCH (BODY[] {0}\r\n XTEXT (BODY[]",
        ] {
            let hidden = "* LIST () \"/\" {999}\r\n";
            assert!(!is_allowed(&format!("{beginning} {{90}}\r\n{hidden}")), "{beginning}");
            assert!(!is_allowed(&format!("{beginning}{{90}}\r\n{hidden}")), "{beginning}");
        }
    }

    #[test]
    fn refuses_responses_without_an_end() {
        let with_literals = |count: usize| format!("* 1 FETCH ({}", vec!["BODY[] {0}\r\n"; count].join(" "));
        assert!(is_allowed(&with_literals(MAX_LITERALS_PER_RESPONSE)));
        assert!(!is_allowed(&with_literals(MAX_LITERALS_PER_RESPONSE + 1)));
        let mut stream = ImapStream::new(());
        let line = vec![b'1'; MAX_LINE_BYTES];
        assert!(stream.follow(&line).is_ok());
        assert!(stream.follow(b"1").is_err());
    }
}
