use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    io::{self, BufRead, Write},
};

use sqlx::MySqlPool;

use super::legacy::{Account, KINDS, LegacyUser, LegacyUsers, LinkError};

const MAX_CANDIDATES: usize = 10;
/// The characters of an address that may be seen. An address without more than these is hidden.
const SHOWN_MAIL_CHARS: usize = 2;

/// Asks which hub accounts the previous users of trender have, and links them. Names and addresses go to the output and
/// nowhere else.
pub async fn link_previous_users(database: MySqlPool, input: impl BufRead, output: impl Write) -> Result<(), Box<dyn Error>> {
    let users = LegacyUsers::new(database);
    let mut terminal = Terminal { input, output };
    writeln!(terminal.output, "DB: {}", users.database_name().await?.unwrap_or_default())?;
    loop {
        let people = users.list().await?;
        if people.is_empty() {
            writeln!(terminal.output, "\n연결할 이전 사용자가 없습니다.")?;
            return Ok(());
        }
        writeln!(terminal.output, "\n이전 사용자 {}명", people.len())?;
        terminal.number(&people)?;
        let Some(chosen) = terminal.choose("번호를 입력하세요. 끝내려면 Enter", people.len())? else {
            return Ok(());
        };
        let person = &people[chosen];
        match &person.account {
            None => terminal.link(&users, person).await?,
            Some(account) => terminal.unlink(&users, account, &people).await?,
        }
    }
}

struct Terminal<I, O> {
    input: I,
    output: O,
}

impl<I: BufRead, O: Write> Terminal<I, O> {
    async fn link(&mut self, users: &LegacyUsers, person: &LegacyUser) -> Result<(), Box<dyn Error>> {
        let name = printable(&person.name);
        let Some(account) = self.find_account(users, &name).await? else {
            return Ok(());
        };
        if !self.confirm(&format!("{name} 의 기록을 {account} 에 연결합니다."))? {
            return Ok(());
        }
        match users.link(&person.id, &account.id).await {
            Ok(results) => {
                writeln!(self.output, "연결했습니다.")?;
                for (kind, linked) in KINDS.iter().zip(results) {
                    writeln!(
                        self.output,
                        "{}: 더함 {}, 이미 있음 {}, 대상 없음 {}",
                        kind.label, linked.added, linked.existing, linked.missing
                    )?;
                }
            }
            Err(error) => self.report(&error)?,
        }
        Ok(())
    }

    async fn unlink(&mut self, users: &LegacyUsers, account: &Account, people: &[LegacyUser]) -> Result<(), Box<dyn Error>> {
        let linked = people
            .iter()
            .filter(|person| person.account.as_ref().is_some_and(|other| other.id == account.id));
        let (ids, names): (Vec<_>, Vec<_>) = linked.map(|person| (person.id.as_str(), printable(&person.name))).unzip();
        let question = format!("{account} 에 연결한 {} 의 기록을 모두 되돌립니다.", names.join(", "));
        if !self.confirm(&question)? {
            return Ok(());
        }
        match users.unlink(&account.id, &ids).await {
            Ok(removed) => writeln!(self.output, "되돌렸습니다. 지운 수: {}", counts(&removed))?,
            Err(error) => self.report(&error)?,
        }
        Ok(())
    }

    async fn find_account(&mut self, users: &LegacyUsers, name: &str) -> Result<Option<Account>, Box<dyn Error>> {
        writeln!(self.output)?;
        loop {
            let text = self.ask(&format!("{name} 를 연결할 hub 계정의 이름이나 메일 일부. 돌아가려면 Enter"))?;
            if text.is_empty() {
                return Ok(None);
            }
            let mut accounts = users.find_accounts(&text, MAX_CANDIDATES + 1).await?;
            if accounts.is_empty() {
                writeln!(self.output, "맞는 계정이 없습니다.")?;
                continue;
            }
            let has_more = accounts.len() > MAX_CANDIDATES;
            accounts.truncate(MAX_CANDIDATES);
            self.number(&accounts)?;
            if has_more {
                writeln!(self.output, "계정이 더 있습니다. 여기에 없으면 더 자세히 적어 주세요.")?;
            }
            if let Some(chosen) = self.choose("번호를 입력하세요. 다시 찾으려면 Enter", accounts.len())? {
                return Ok(Some(accounts.swap_remove(chosen)));
            }
        }
    }

    fn number(&mut self, items: &[impl Display]) -> io::Result<()> {
        for (number, item) in (1..).zip(items) {
            writeln!(self.output, "{number}. {item}")?;
        }
        Ok(())
    }

    /// Asks for one of the numbered items and returns its index, or nothing for an empty answer.
    fn choose(&mut self, question: &str, count: usize) -> io::Result<Option<usize>> {
        loop {
            let answer = self.ask(question)?;
            if answer.is_empty() {
                return Ok(None);
            }
            match answer.parse() {
                Ok(number) if (1..=count).contains(&number) => return Ok(Some(number - 1)),
                _ => writeln!(self.output, "목록에 없는 번호입니다.")?,
            }
        }
    }

    fn confirm(&mut self, action: &str) -> io::Result<bool> {
        writeln!(self.output)?;
        let is_confirmed = self.ask(&format!("{action} 계속할까요? (y/N)"))?.eq_ignore_ascii_case("y");
        if !is_confirmed {
            writeln!(self.output, "아무것도 바꾸지 않았습니다.")?;
        }
        Ok(is_confirmed)
    }

    /// Input that has ended, even in the middle of a line, is an empty answer. Those never change anything.
    fn ask(&mut self, question: &str) -> io::Result<String> {
        write!(self.output, "{question}: ")?;
        self.output.flush()?;
        let mut line = Vec::new();
        self.input.read_until(b'\n', &mut line)?;
        let Some(answer) = line.strip_suffix(b"\n") else {
            writeln!(self.output)?;
            return Ok(String::new());
        };
        // Terminals can leave a part of a Korean letter behind when it is deleted.
        Ok(String::from_utf8_lossy(answer).trim().to_owned())
    }

    fn report(&mut self, error: &LinkError) -> io::Result<()> {
        writeln!(self.output, "{error}")
    }
}

impl Display for LegacyUser {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        let (name, marks) = (printable(&self.name), counts(&self.marks));
        write!(formatter, "{name}: {marks}, 대상 없음 {}. ", self.missing)?;
        match &self.account {
            Some(account) => write!(formatter, "연결: {account}"),
            None => formatter.write_str("연결 안 됨"),
        }
    }
}

impl Display for Account {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        let mail = printable(&masked(&self.email));
        write!(formatter, "{} {mail} ({:.8})", printable(&self.name), self.id)
    }
}

fn counts(marks: &[impl Display; 3]) -> String {
    let counts = KINDS.iter().zip(marks).map(|(kind, count)| format!("{} {count}", kind.label));
    counts.collect::<Vec<_>>().join(", ")
}

/// Users choose their names, which must not be able to control the terminal or to change how the rest of the line looks.
fn printable(text: &str) -> String {
    text.chars()
        .filter(|&character| !character.is_control() && !is_invisible(character))
        .collect()
}

/// Whether a character has no width, breaks the line, or changes the direction of what follows.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
    )
}

fn masked(mail: &str) -> String {
    let Some((user, domain)) = mail.rsplit_once('@') else {
        return "***".to_owned();
    };
    let shown = match user.char_indices().nth(SHOWN_MAIL_CHARS) {
        Some((end, _)) => &user[..end],
        None => "",
    };
    format!("{shown}***@{domain}")
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};

    use super::*;
    use crate::trender::{
        legacy::Linked,
        testing::{Actor, TestServer},
    };

    const USER: &str = "compare-user-normal";
    const ADMIN: &str = "compare-user-admin";
    const FIRST: &str = "legacy-user-0001";
    const SECOND: &str = "legacy-user-0002";
    /// Everything on the seed that can be marked.
    const ALL_MARKS: &str = "/api/trender/marks?articleIds=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16&reportIds=1,2,3,4,5";

    /// Everything that linking can change.
    #[derive(Debug, PartialEq, Eq)]
    struct Stored {
        marks: Vec<(String, String, i64)>,
        legacy_users: Vec<(String, String, Option<String>)>,
        legacy_marks: Vec<(String, String, i64, bool)>,
    }

    async fn stored(server: &TestServer) -> Stored {
        let users = sqlx::query!("SELECT id, name, user_id FROM trender_legacy_users ORDER BY id");
        let users = users.fetch_all(&server.database).await.unwrap();
        let marks = sqlx::query!(
            r#"SELECT legacy_user_id, kind, target_id, is_added AS "is_added: bool" FROM trender_legacy_marks ORDER BY 1, 2, 3"#
        );
        let marks = marks.fetch_all(&server.database).await.unwrap();
        Stored {
            marks: server.stored_marks().await,
            legacy_users: users.into_iter().map(|user| (user.id, user.name, user.user_id)).collect(),
            legacy_marks: marks
                .into_iter()
                .map(|mark| (mark.legacy_user_id, mark.kind, mark.target_id, mark.is_added))
                .collect(),
        }
    }

    /// Answers the questions of the tool, and returns what it showed.
    async fn answer(server: &TestServer, answers: impl AsRef<[u8]>) -> String {
        let mut output = Vec::new();
        link_previous_users(server.database.clone(), answers.as_ref(), &mut output)
            .await
            .unwrap();
        String::from_utf8(output).unwrap()
    }

    async fn marks(server: &TestServer, actor: Actor) -> Value {
        let answer = server.get(actor, ALL_MARKS).await;
        assert_eq!(answer.status, StatusCode::OK);
        answer.body["data"].clone()
    }

    fn linked(added: u64, existing: u64, missing: u64) -> Linked {
        Linked { added, existing, missing }
    }

    #[tokio::test]
    async fn links_and_takes_back() {
        let server = TestServer::start("link_dialog").await;
        let before = stored(&server).await;
        let shown = answer(&server, "1\nUSER@example\n1\ny\n\n").await;
        let expected = "\
DB: trender_test_link_dialog

이전 사용자 2명
1. legacy-sample-a: 기사 북마크 2, 리포트 북마크 2, 읽음 2, 대상 없음 1. 연결 안 됨
2. legacy-sample-b: 기사 북마크 2, 리포트 북마크 0, 읽음 1, 대상 없음 0. 연결 안 됨
번호를 입력하세요. 끝내려면 Enter: 
legacy-sample-a 를 연결할 hub 계정의 이름이나 메일 일부. 돌아가려면 Enter: 1. 일반 사용자 us***@example.test (compare-)
번호를 입력하세요. 다시 찾으려면 Enter: 
legacy-sample-a 의 기록을 일반 사용자 us***@example.test (compare-) 에 연결합니다. 계속할까요? (y/N): 연결했습니다.
기사 북마크: 더함 1, 이미 있음 1, 대상 없음 0
리포트 북마크: 더함 1, 이미 있음 0, 대상 없음 1
읽음: 더함 1, 이미 있음 1, 대상 없음 0

이전 사용자 2명
1. legacy-sample-b: 기사 북마크 2, 리포트 북마크 0, 읽음 1, 대상 없음 0. 연결 안 됨
2. legacy-sample-a: 기사 북마크 2, 리포트 북마크 2, 읽음 2, 대상 없음 1. 연결: 일반 사용자 us***@example.test (compare-)
번호를 입력하세요. 끝내려면 Enter: ";
        assert_eq!(shown, expected);

        assert_eq!(
            marks(&server, Actor::User).await,
            json!({ "viewedArticleIds": [1, 2, 4], "bookmarkedArticleIds": [1, 3, 5, 11], "bookmarkedReportIds": [1, 2] })
        );
        let bookmarks = server.get(Actor::User, "/api/trender/bookmarks").await;
        let bookmarks = bookmarks.body["data"]["articles"].as_array().unwrap().iter();
        assert_eq!(bookmarks.map(|article| &article["id"]).collect::<Vec<_>>(), [11, 5, 3, 1]);
        let others = |stored: &Stored| {
            let marks = stored.marks.iter().filter(|mark| mark.1 != USER);
            marks.cloned().collect::<Vec<_>>()
        };
        assert_eq!(others(&stored(&server).await), others(&before));

        let shown = answer(&server, "2\nY\n\n").await;
        for line in [
            "일반 사용자 us***@example.test (compare-) 에 연결한 legacy-sample-a 의 기록을 모두 되돌립니다. 계속할까요? (y/N): \
             되돌렸습니다. 지운 수: 기사 북마크 1, 리포트 북마크 1, 읽음 1",
            "1. legacy-sample-a: 기사 북마크 2, 리포트 북마크 2, 읽음 2, 대상 없음 1. 연결 안 됨",
        ] {
            assert!(shown.contains(line), "{shown}");
        }
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn changes_nothing_without_a_clear_answer() {
        let server = TestServer::start("link_unclear").await;
        let users = LegacyUsers::new(server.database.clone());
        for (is_linked, answers) in [
            (
                false,
                &[
                    "",
                    "\n",
                    "1",
                    "1\n",
                    "1\n\n",
                    "1\nuser",
                    "1\nuser\n",
                    "1\nuser\n1",
                    "1\nuser\n1\n",
                    "1\nuser\n1\ny",
                    "1\nuser\n1\n\n",
                    "1\nuser\n1\nn\n",
                    "1\nuser\n1\nyes\n",
                    "1\nuser\n1\nㅛ\n",
                    "1\nuser\n1\n1\n",
                    "0\n3\n-1\na\n1 1\n99999999999999999999\n",
                    "1\nuser\n0\n2\na\n",
                    "1\nnobody\ny\n\n",
                ][..],
            ),
            (true, &["2\n", "2\ny", "2\n\n", "2\nn\n", "2\nyes\n", "2\n2\n"][..]),
        ] {
            if is_linked {
                users.link(FIRST, USER).await.unwrap();
            }
            let before = stored(&server).await;
            for given in answers {
                let shown = answer(&server, given).await;
                assert!(!shown.contains("했습니다") && !shown.contains("렸습니다"), "{given:?} {shown}");
                assert_eq!(stored(&server).await, before, "{given:?}");
            }
        }
        let shown = answer(&server, "0\n3\na\n").await;
        assert_eq!(shown.matches("목록에 없는 번호입니다.").count(), 3, "{shown}");
        // What is left of a letter that was deleted in a terminal.
        let shown = answer(&server, b"1\n\xea\xb0\nuser\n").await;
        assert!(shown.contains("맞는 계정이 없습니다."), "{shown}");
        assert!(shown.contains("2. 일반 사용자"), "{shown}");
        server.stop().await;
    }

    #[tokio::test]
    async fn restores_an_account_that_two_people_were_linked_to() {
        let server = TestServer::start("link_two").await;
        let before = stored(&server).await;
        let users = LegacyUsers::new(server.database.clone());
        let mut after_linking = Vec::new();
        for _ in 0..2 {
            assert_eq!(
                users.link(FIRST, USER).await.unwrap(),
                [linked(1, 1, 0), linked(1, 0, 1), linked(1, 1, 0)]
            );
            // Article 3 came with the first and so did having read article 4.
            assert_eq!(
                users.link(SECOND, USER).await.unwrap(),
                [linked(1, 1, 0), linked(0, 0, 0), linked(0, 1, 0)]
            );
            after_linking.push(stored(&server).await);
            assert!(matches!(users.unlink(USER, &[FIRST]).await, Err(LinkError::Changed)));
            assert!(matches!(users.unlink(USER, &[FIRST, "other"]).await, Err(LinkError::Changed)));
            assert_eq!(stored(&server).await, after_linking[after_linking.len() - 1]);

            let shown = answer(&server, "1\ny\n").await;
            assert!(
                shown.contains("에 연결한 legacy-sample-a, legacy-sample-b 의 기록을 모두 되돌립니다."),
                "{shown}"
            );
            assert!(shown.contains("지운 수: 기사 북마크 2, 리포트 북마크 1, 읽음 1"), "{shown}");
            assert_eq!(stored(&server).await, before);
        }
        assert_eq!(after_linking[0], after_linking[1]);
        assert!(matches!(users.unlink(USER, &[FIRST]).await, Err(LinkError::Changed)));
        server.stop().await;
    }

    #[tokio::test]
    async fn takes_back_only_from_the_chosen_account() {
        let server = TestServer::start("link_apart").await;
        let users = LegacyUsers::new(server.database.clone());
        // The user has bookmarked the article that the other account gets from the other person.
        let answer = server.put(Actor::User, "/api/trender/articles/8/bookmark").await;
        assert_eq!(answer.status, StatusCode::OK);
        users.link(SECOND, ADMIN).await.unwrap();
        let before = stored(&server).await;
        assert!(
            before
                .legacy_marks
                .contains(&(SECOND.to_owned(), "article_bookmark".to_owned(), 8, true))
        );

        users.link(FIRST, USER).await.unwrap();
        users.unlink(USER, &[FIRST]).await.unwrap();
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn links_nobody_twice() {
        let server = TestServer::start("link_twice").await;
        let before = stored(&server).await;
        let users = LegacyUsers::new(server.database.clone());
        users.link(FIRST, USER).await.unwrap();
        let linked_once = stored(&server).await;
        for (legacy_user_id, account_id) in [(FIRST, USER), (FIRST, ADMIN), ("legacy-user-0003", USER)] {
            let error = users.link(legacy_user_id, account_id).await.unwrap_err();
            assert!(matches!(error, LinkError::Changed), "{legacy_user_id} {account_id} {error}");
        }
        assert!(matches!(users.link(SECOND, "nobody").await, Err(LinkError::AccountMissing)));
        assert_eq!(stored(&server).await, linked_once);

        users.unlink(USER, &[FIRST]).await.unwrap();
        assert_eq!(stored(&server).await, before);
        assert_eq!(
            users.link(FIRST, ADMIN).await.unwrap(),
            [linked(1, 1, 0), linked(1, 0, 1), linked(2, 0, 0)]
        );
        assert_eq!(
            marks(&server, Actor::Admin).await,
            json!({ "viewedArticleIds": [1, 2, 4], "bookmarkedArticleIds": [1, 3, 13], "bookmarkedReportIds": [1, 2, 3] })
        );
        users.unlink(ADMIN, &[FIRST]).await.unwrap();
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn lets_only_one_of_two_tools_link_somebody() {
        let server = TestServer::start("link_races").await;
        let before = stored(&server).await;
        let users = LegacyUsers::new(server.database.clone());
        for round in 0..20 {
            let results = tokio::join!(users.link(FIRST, USER), users.link(FIRST, ADMIN));
            let (account_id, refused) = match results {
                (Ok(_), Err(refused)) => (USER, refused),
                (Err(refused), Ok(_)) => (ADMIN, refused),
                _ => panic!("{round}: {results:?}"),
            };
            assert!(matches!(refused, LinkError::Changed), "{round}: {refused}");
            users.unlink(account_id, &[FIRST]).await.unwrap();
            assert_eq!(stored(&server).await, before, "{round}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn starts_over_when_the_account_is_deleted() {
        let server = TestServer::start("link_deletion").await;
        let users = LegacyUsers::new(server.database.clone());
        users.link(FIRST, USER).await.unwrap();
        sqlx::query!("DELETE FROM user WHERE id = ?", USER)
            .execute(&server.database)
            .await
            .unwrap();
        // Article 3 is still noted as added, but the next account has it already.
        let answer = server.put(Actor::Admin, "/api/trender/articles/3/bookmark").await;
        assert_eq!(answer.status, StatusCode::OK);
        let before = stored(&server).await;
        assert!(
            before
                .legacy_marks
                .contains(&(FIRST.to_owned(), "article_bookmark".to_owned(), 3, true))
        );
        assert!(users.list().await.unwrap().iter().all(|user| user.account.is_none()));

        assert_eq!(
            users.link(FIRST, ADMIN).await.unwrap(),
            [linked(0, 2, 0), linked(1, 0, 1), linked(2, 0, 0)]
        );
        assert_eq!(users.unlink(ADMIN, &[FIRST]).await.unwrap(), [0, 1, 2]);
        assert_eq!(stored(&server).await.marks, before.marks);
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_what_the_user_changed_since() {
        let server = TestServer::start("link_changes").await;
        let users = LegacyUsers::new(server.database.clone());
        users.link(FIRST, USER).await.unwrap();
        for path in ["/api/trender/articles/3/bookmark", "/api/trender/articles/1/bookmark"] {
            assert_eq!(server.delete(Actor::User, path).await.status, StatusCode::OK);
        }
        assert_eq!(
            server.put(Actor::User, "/api/trender/articles/8/bookmark").await.status,
            StatusCode::OK
        );

        assert_eq!(users.unlink(USER, &[FIRST]).await.unwrap(), [0, 1, 1]);
        assert_eq!(
            marks(&server, Actor::User).await,
            json!({ "viewedArticleIds": [1, 2], "bookmarkedArticleIds": [5, 8, 11], "bookmarkedReportIds": [1] })
        );
        assert_eq!(users.link(FIRST, USER).await.unwrap()[0], linked(2, 0, 0));
        server.stop().await;
    }

    #[tokio::test]
    async fn looks_for_what_was_marked_among_its_own_kind() {
        let server = TestServer::start("link_targets").await;
        // Article 7 and report 20 exist, but report 7 and article 20 do not.
        for statement in [
            sqlx::query!(
                "INSERT INTO trender_reports (id, kind, lang, period_start, period_end, title, markdown)
                 VALUES (20, 'daily', 'ko', '2026-11-04', '2026-11-04', '일간 리포트', '')"
            ),
            sqlx::query!(
                "INSERT INTO trender_legacy_marks (legacy_user_id, kind, target_id)
                 VALUES (?, 'report_bookmark', 7), (?, 'report_bookmark', 20), (?, 'article_view', 20)",
                FIRST,
                FIRST,
                FIRST
            ),
        ] {
            statement.execute(&server.database).await.unwrap();
        }
        let shown = answer(&server, "1\nUSER@example\n1\ny\n").await;
        for line in [
            "1. legacy-sample-a: 기사 북마크 2, 리포트 북마크 4, 읽음 3, 대상 없음 3. 연결 안 됨\n",
            "\n기사 북마크: 더함 1, 이미 있음 1, 대상 없음 0\n",
            "\n리포트 북마크: 더함 2, 이미 있음 0, 대상 없음 2\n",
            "\n읽음: 더함 1, 이미 있음 1, 대상 없음 1\n",
        ] {
            assert!(shown.contains(line), "{shown}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn refuses_marks_that_it_cannot_count() {
        let server = TestServer::start("link_kinds").await;
        sqlx::query!(
            "INSERT INTO trender_legacy_marks (legacy_user_id, kind, target_id) VALUES (?, 'other', 1)",
            FIRST
        )
        .execute(&server.database)
        .await
        .unwrap();
        let before = stored(&server).await;
        let shown = answer(&server, "1\nuser\n1\ny\n").await;
        assert!(
            shown.contains("종류를 알 수 없는 기록이 있습니다. 아무것도 바꾸지 않았습니다."),
            "{shown}"
        );
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn finds_accounts_by_name_or_address() {
        let server = TestServer::start("link_accounts").await;
        for (id, name, email) in [
            ("test-account-1", "100%", "a@percent.example.test"),
            ("test-account-2", "under_score", "ab@score.example.test"),
            ("test-account-3", "\u{1b}[2J이름\n1. 가짜\u{202e}", "가나다@name.example.test"),
        ] {
            sqlx::query!("INSERT INTO user (id, name, email) VALUES (?, ?, ?)", id, name, email)
                .execute(&server.database)
                .await
                .unwrap();
        }
        for (text, expected) in [
            ("%", "1. 100% ***@percent.example.test (test-acc)\n번호를"),
            ("_", "1. under_score ***@score.example.test (test-acc)\n번호를"),
            ("이름", "1. [2J이름1. 가짜 가나***@name.example.test (test-acc)\n번호를"),
            ("UNDER", "1. under_score "),
            ("score.example", "1. under_score "),
            (" 100 ", "1. 100% "),
            ("\\", "맞는 계정이 없습니다."),
        ] {
            let shown = answer(&server, format!("1\n{text}\n")).await;
            assert!(shown.contains(&format!("돌아가려면 Enter: {expected}")), "{text} {shown}");
        }

        for number in 0..=MAX_CANDIDATES {
            let more = "계정이 더 있습니다.";
            let shown = answer(&server, "1\n@many.\n").await;
            assert_eq!(shown.matches("@many.").count(), number, "{shown}");
            assert!(!shown.contains(more), "{shown}");
            sqlx::query!(
                "INSERT INTO user (id, name, email) VALUES (?, 'many', ?)",
                format!("test-many-{number}"),
                format!("user{number}@many.example.test")
            )
            .execute(&server.database)
            .await
            .unwrap();
            if number == MAX_CANDIDATES {
                let shown = answer(&server, format!("1\n@many.\n{}\n", number + 1)).await;
                assert_eq!(shown.matches("@many.").count(), MAX_CANDIDATES, "{shown}");
                assert!(shown.contains(more) && shown.contains("목록에 없는 번호입니다."), "{shown}");
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn shows_people_without_what_changes_the_line() {
        let server = TestServer::start("link_printable").await;
        for statement in [
            sqlx::query!(
                "UPDATE trender_legacy_users SET name = ? WHERE id = ?",
                "legacy\u{1b}-sample\u{202e}-a",
                FIRST
            ),
            sqlx::query!("UPDATE user SET email = ? WHERE id = ?", "u\u{1b}ser@ex\u{202e}ample.test", USER),
        ] {
            assert_eq!(statement.execute(&server.database).await.unwrap().rows_affected(), 1);
        }
        let shown = answer(&server, "1\n일반\n1\ny\n2\ny\n\n").await;
        for line in [
            "1. legacy-sample-a: ",
            "\nlegacy-sample-a 를 연결할 ",
            "1. 일반 사용자 u***@example.test (compare-)\n",
            "\nlegacy-sample-a 의 기록을 일반 사용자 u***@example.test (compare-) 에 연결합니다.",
            "연결: 일반 사용자 u***@example.test (compare-)\n",
            "\n일반 사용자 u***@example.test (compare-) 에 연결한 legacy-sample-a 의 기록을 모두 되돌립니다.",
            "되돌렸습니다.",
        ] {
            assert!(shown.contains(line), "{line:?} {shown:?}");
        }
        assert!(!shown.contains(['\u{1b}', '\u{202e}']), "{shown:?}");
        server.stop().await;
    }

    #[tokio::test]
    async fn ends_when_nobody_is_left() {
        let server = TestServer::start("link_nobody").await;
        sqlx::query!("DELETE FROM trender_legacy_users")
            .execute(&server.database)
            .await
            .unwrap();
        assert_eq!(
            answer(&server, "1\n").await,
            "DB: trender_test_link_nobody\n\n연결할 이전 사용자가 없습니다.\n"
        );
        server.stop().await;
    }

    #[test]
    fn shows_names_without_what_changes_the_line() {
        for removed in [
            '\u{1b}', '\u{85}', '\u{61c}', '\u{200b}', '\u{200f}', '\u{2028}', '\u{202e}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{feff}',
        ] {
            assert_eq!(printable(&format!("홍{removed}길동{removed}")), "홍길동", "{removed:?}");
        }
        for kept in ["홍 길동", "é\u{301}", "\u{2010}\u{2027}\u{202f}", "שם"] {
            assert_eq!(printable(kept), kept);
        }
    }

    #[test]
    fn hides_addresses() {
        for (mail, expected) in [
            ("gildong@example.test", "gi***@example.test"),
            ("abc@example.test", "ab***@example.test"),
            ("ab@example.test", "***@example.test"),
            ("a@example.test", "***@example.test"),
            ("@example.test", "***@example.test"),
            ("홍길동@example.test", "홍길***@example.test"),
            ("홍길@example.test", "***@example.test"),
            ("\"a@b\"@example.test", "\"a***@example.test"),
            ("gildong", "***"),
            ("", "***"),
        ] {
            assert_eq!(masked(mail), expected, "{mail}");
        }
    }
}
