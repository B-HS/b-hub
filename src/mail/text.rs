use std::{cmp::Reverse, collections::HashSet, net::Ipv6Addr, sync::LazyLock};

use percent_encoding::percent_decode_str;
use regex::{Captures, Regex, Replacer};

const SNIPPET_CHARS: usize = 200;
/// Stands for an address that was left out.
const REDACTED: &str = "[redacted]";
/// Stands for failures of the database, which concern nobody outside of the hub.
pub const DATABASE_FAILURE: &str = "the messages could not be stored";
/// Parts of what older records say about such failures. The previous server wrote the statement and its values after the reason.
const DATABASE_ERRORS: [&str; 2] = ["error returned from database", "Failed query:"];

fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is valid")
}

/// Leaves out scripts and styles with everything in them. Those that never end are tags like any other.
///
/// Markup may begin very many that never end. Once a kind has no end any more, it is not looked for again.
fn without_code(html: &str) -> String {
    static BEGINNING: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i-u)<(?:script|style)"));
    static ENDS: LazyLock<[Regex; 2]> = LazyLock::new(|| [r"(?i-u)</script>", r"(?i-u)</style>"].map(pattern));

    let mut text = String::with_capacity(html.len());
    let mut has_end = [true; 2];
    let (mut position, mut copied) = (0, 0);
    while has_end.contains(&true)
        && let Some(beginning) = BEGINNING.find_at(html, position)
    {
        let kind = usize::from(beginning.as_str().eq_ignore_ascii_case("<style"));
        position = beginning.end();
        if !has_end[kind] {
            continue;
        }
        if let Some(end) = ENDS[kind].find_at(html, position) {
            text.push_str(&html[copied..beginning.start()]);
            position = end.end();
            copied = position;
        } else {
            has_end[kind] = false;
        }
    }
    text.push_str(&html[copied..]);
    text
}

/// Turns markup into text that can be read without a browser.
pub fn from_html(html: &str) -> String {
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)<!--.*?-->"));
    static REPLACEMENTS: LazyLock<[(Regex, &str); 10]> = LazyLock::new(|| {
        [
            (pattern(r"(?i)<br\s*/?>"), "\n"),
            (pattern(r"(?i)<li[^>]*>"), "\n- "),
            (pattern(r"(?i)</(?:p|div|li|tr|h[1-6]|table|blockquote|ul|ol)>"), "\n"),
            (pattern(r"<[^>]+>"), ""),
            (pattern(r"(?i)&nbsp;"), " "),
            (pattern(r"(?i)&lt;"), "<"),
            (pattern(r"(?i)&gt;"), ">"),
            (pattern(r"(?i)&quot;"), "\""),
            (pattern(r"&#39;"), "'"),
            (pattern(r"(?i)&amp;"), "&"),
        ]
    });
    static SPACES: LazyLock<Regex> = LazyLock::new(|| pattern(r"[ \t]+"));
    static LINE_BREAKS: LazyLock<Regex> = LazyLock::new(|| pattern(r" ?\n ?"));
    static EMPTY_LINES: LazyLock<Regex> = LazyLock::new(|| pattern(r"\n{3,}"));

    let text = REPLACEMENTS
        .iter()
        .map(|(pattern, replacement)| (pattern, *replacement))
        .chain([(&*SPACES, " "), (&*LINE_BREAKS, "\n"), (&*EMPTY_LINES, "\n\n")])
        .fold(without_code(&COMMENT.replace_all(html, "")), |text, (pattern, replacement)| {
            pattern.replace_all(&text, replacement).into_owned()
        });
    text.trim().to_owned()
}

/// The beginning of a message, which lists show below the subject.
pub fn snippet(text: Option<&str>, html: Option<&str>) -> Option<String> {
    let source = match text.filter(|text| !text.trim().is_empty()) {
        Some(text) => text.to_owned(),
        None => from_html(html?),
    };
    let trimmed = source.trim();
    (!trimmed.is_empty()).then(|| truncated(trimmed, SNIPPET_CHARS))
}

pub fn truncated(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Turns text that somebody typed into markup, which would otherwise show it in one line.
pub fn to_html(text: &str) -> String {
    escape_html(text).replace("\r\n", "<br/>").replace('\n', "<br/>")
}

/// Whether markup shows nothing. Editors also write some when nothing was typed.
pub fn is_blank_html(html: &str) -> bool {
    static PICTURE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)<img\b"));
    from_html(html).is_empty() && !PICTURE.is_match(html)
}

/// Finds the embedded files that markup shows by their `cid:` address.
pub fn referenced_content_ids(html: &str) -> HashSet<String> {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"(?i)cid:([^\s"'<>)]+)"#));
    REFERENCE
        .captures_iter(html)
        .flat_map(|reference| {
            let id = &reference[1];
            let decoded = percent_decode_str(id).decode_utf8().map(String::from).ok();
            [Some(id.to_owned()), decoded]
        })
        .flatten()
        .collect()
}

/// Replaces the `cid:` addresses in markup with the result of the given function.
pub fn replace_content_ids(html: &str, replacer: impl Replacer) -> String {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"\bcid:([^'"\s]{1,256})"#));
    REFERENCE.replace_all(html, replacer).into_owned()
}

/// Hides addresses of internal machines in the message of a mail server.
pub fn without_hosts(message: &str) -> String {
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b\d{1,3}(?:\.\d{1,3}){3}\b|\b[a-zA-Z0-9-]+\.(?:internal|local|localdomain|corp|lan)\b"));
    HOST.replace_all(message, REDACTED).into_owned()
}

/// Shows the owner of an account why something failed that was recorded earlier. What a mail server said stays as it is.
pub fn past_failure(description: &str) -> String {
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| pattern(r" for url \(\S*\)"));
    if DATABASE_ERRORS.iter().any(|error| description.contains(error)) {
        return DATABASE_FAILURE.to_owned();
    }
    without_hosts(&REQUEST.replace_all(description, ""))
}

/// Hides IPv6 addresses, with the port that may follow them.
fn without_long_addresses(message: &str) -> String {
    static CANDIDATE: LazyLock<Regex> = LazyLock::new(|| pattern(r"[\w.:]*:[\w.:]*"));
    let is_address = |text: &str| text.parse::<Ipv6Addr>().is_ok();
    let shown = CANDIDATE.replace_all(message, |found: &Captures<'_>| {
        let word = found[0].trim_end_matches('.');
        let host = word.rsplit_once(':').map_or(word, |(host, _)| host);
        if [word, word.trim_end_matches(':'), host].into_iter().any(is_address) {
            REDACTED.to_owned()
        } else {
            found[0].to_owned()
        }
    });
    shown.into_owned()
}

/// Shows such a failure to those who may not know where somebody else has their mailbox. Servers may also have other names than
/// those of the account, for example in their certificate, so everything that looks like one is left out.
pub fn past_failure_elsewhere<'a>(description: &str, servers: impl IntoIterator<Item = &'a str>) -> String {
    static NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?:\*\.)?\b(?:[\w-]+\.)+[[:alpha:]][\w-]*[[:alnum:]]\b"));
    let shown = without_long_addresses(&past_failure(description));
    let shown = NAME.replace_all(&shown, REDACTED);
    // What is left are addresses and names without a dot.
    let names = servers.into_iter().map(|name| name.trim_matches(['[', ']', ' ']));
    let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
    if names.is_empty() {
        return shown.into_owned();
    }
    // The longest name goes first, since a shorter one would leave the rest of it.
    names.sort_unstable_by_key(|name| Reverse(name.len()));
    let names: Vec<_> = names.into_iter().map(regex::escape).collect();
    let server = pattern(&format!(r"(?i)\b(?:{})\b", names.join("|")));
    server.replace_all(&shown, REDACTED).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_markup_as_text() {
        let html = "<style>p{}</style><p>안녕&nbsp; <b>하세요</b></p><!-- 숨김 --><ul><li>하나</li><li>둘 &lt;3</li></ul><br><br/><br />끝 &amp;lt;";
        assert_eq!(from_html(html), "안녕 하세요\n\n- 하나\n\n- 둘 <3\n\n끝 &lt;");
    }

    #[test]
    fn leaves_out_code_that_ends() {
        for (html, expected) in [
            ("a<script>b</script>c<STYLE type=x>d</Style>e", "ace"),
            ("a<script><style>b</script>c</style>d", "acd"),
            ("a<style><script>b</style>c</script>d", "acd"),
            ("a<script>b<style>c</style>d", "abd"),
            ("a</script>b<script>c", "abc"),
            ("가<script>나</script>다<style>라", "가다라"),
            ("<script>a</script><script>b</script>", ""),
            ("<scripts>a</scripts>b", "ab"),
        ] {
            assert_eq!(from_html(html), expected, "{html}");
        }
    }

    /// Users may send this much. It took minutes when every tag without an end was followed to the end of the text.
    #[test]
    fn reads_long_markup_once() {
        for part in [
            "<script<style></style>",
            "<style<script></script>",
            "<script",
            "<!--<script",
            "<li",
            "< ",
            "&lt;",
            " \n",
        ] {
            let html = part.repeat(1_000_000 / part.len());
            let start = std::time::Instant::now();
            from_html(&html);
            assert!(
                start.elapsed() < std::time::Duration::from_secs(20),
                "{part:?} took {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn prefers_text_for_snippets() {
        assert_eq!(snippet(Some(" 본문 "), Some("<p>마크업</p>")).as_deref(), Some("본문"));
        assert_eq!(snippet(Some("  "), Some("<p>마크업</p>")).as_deref(), Some("마크업"));
        assert_eq!(snippet(None, Some("<p> </p>")), None);
        assert_eq!(snippet(Some(&"가".repeat(300)), None).unwrap().chars().count(), SNIPPET_CHARS);
    }

    #[test]
    fn finds_embedded_files() {
        let ids = referenced_content_ids(r#"<img src="cid:a%40b"><img src='CID:logo'>"#);
        assert_eq!(ids, ["a%40b", "a@b", "logo"].map(str::to_owned).into());
    }

    #[test]
    fn hides_internal_hosts() {
        assert_eq!(
            without_hosts("connect 10.0.0.1:993 on db.internal"),
            "connect [redacted]:993 on [redacted]"
        );
        assert_eq!(without_hosts("imap.naver.com refused"), "imap.naver.com refused");
    }

    #[test]
    fn hides_what_only_concerns_the_hub() {
        for (description, expected) in [
            (
                "error returned from database: 1292 (22007): Incorrect datetime value: '2150-06-01' for column 'sent_at' at row 1",
                DATABASE_FAILURE,
            ),
            (
                "Lock wait timeout exceeded; try restarting transaction: Failed query: insert into `mail_messages` (`subject`) values (?)\n\
                 params: 2,6,인사 평가 결과,<p>비밀 본문</p>,boss@example.com",
                DATABASE_FAILURE,
            ),
            ("Failed query: delete from `mail_messages` where `id` = ?", DATABASE_FAILURE),
            (
                "error sending request for url (http://gateway.example:1/gmail.googleapis.com/gmail/v1/users/me/labels)",
                "error sending request",
            ),
            (
                "HTTP status client error (400 Bad Request) for url (https://oauth2.googleapis.com/token?a=(b))",
                "HTTP status client error (400 Bad Request)",
            ),
            (
                "[ALERT] Sign in with a browser: https://mail.example.com/help (Failure)",
                "[ALERT] Sign in with a browser: https://mail.example.com/help (Failure)",
            ),
            ("closed by 10.0.0.1", "closed by [redacted]"),
        ] {
            assert_eq!(past_failure(description), expected);
        }
    }

    #[test]
    fn hides_the_servers_of_an_account() {
        let hide = |message: &str| past_failure_elsewhere(message, ["mail.example.com", "", "relay", "2606:4700::1111", " "]);
        for (message, expected) in [
            ("MAIL.Example.com:993 refused", "[redacted]:993 refused"),
            ("mx1.mail.example.com, example.com", "[redacted], [redacted]"),
            ("https://example.com/help", "https://[redacted]/help"),
            ("[2606:4700::1111]:993 on 10.0.0.1", "[[redacted]]:993 on [redacted]"),
            ("relay refused, relayed not", "[redacted] refused, relayed not"),
            (
                "[AUTH] 5.7.8 Gmail API error 403. Try again",
                "[AUTH] 5.7.8 Gmail API error 403. Try again",
            ),
            ("the mail server does not answer", "the mail server does not answer"),
            (
                "certificate not valid for name \"mail.example.com\"; certificate is only valid for DnsName(\"*.shared-hosting.net\") or \
                 DnsName(\"mx7.shared-hosting.net\")",
                "certificate not valid for name \"[redacted]\"; certificate is only valid for DnsName(\"[redacted]\") or \
                 DnsName(\"[redacted]\")",
            ),
            ("error returned from database: 1292: mail.example.com", DATABASE_FAILURE),
            ("Deadlock found: Failed query: select 1\nparams: 2,비밀", DATABASE_FAILURE),
            ("connect ECONNREFUSED 2606:4700::1111:993", "connect ECONNREFUSED [redacted]"),
            (
                "connect ETIMEDOUT 2001:db8:1:2:3:4:5:6:993 - Local (::ffff:10.0.0.3:51234)",
                "connect ETIMEDOUT [redacted] - Local ([redacted][redacted]:51234)",
            ),
            ("closed by 2001:db8::.", "closed by [redacted]"),
            ("closed at 12:30:45: a1:b2 std::io", "closed at 12:30:45: a1:b2 std::io"),
        ] {
            assert_eq!(hide(message), expected);
        }
        assert_eq!(past_failure_elsewhere("a.b(c) on db.internal", []), "a.b(c) on [redacted]");
        assert_eq!(past_failure_elsewhere("aXb (", ["a.b", "("]), "aXb (", "names are no patterns");
    }

    #[test]
    fn keeps_lines_and_symbols_of_text_in_markup() {
        assert_eq!(to_html("a\r\nb\n\n<c> & \"d\""), "a<br/>b<br/><br/>&lt;c&gt; &amp; &quot;d&quot;");
        assert_eq!(from_html(&to_html("a\n<b> & 'c'")), "a\n<b> & 'c'");
    }

    #[test]
    fn recognizes_markup_that_shows_nothing() {
        for html in ["", " \n", "<p></p>", "<div><br></div>&nbsp;\u{a0}", "<style>p{}</style><!-- a -->"] {
            assert!(is_blank_html(html), "{html}");
        }
        for html in ["a", "<p>&lt;</p>", "<p><img src=\"cid:a\"></p>", "<IMG src=a>"] {
            assert!(!is_blank_html(html), "{html}");
        }
        assert!(is_blank_html("<imgs></imgs>"));
    }
}
