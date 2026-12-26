//! What an administrator does on the server for somebody who cannot do it themselves, or whose account somebody else has.

use std::{
    error::Error,
    io::{BufRead, Write},
    sync::Arc,
};

use sqlx::MySqlPool;

use super::{
    Accounts,
    delete::{delete_files, delete_rows, is_shown_by_others},
    link::{Linking, Proof, is_empty},
};
use crate::{
    error::retry_locked,
    iidx::IidxConfig,
    mask::{masked, printable},
    outbound::Outbound,
    site::Site,
    site_session::end_all_of_account,
    storage::Storage,
    time::Timestamp,
};

const HAS_ACCOUNT: &str =
    "그 hub 사용자에게 자료가 있는 다른 계정이 있습니다. 어느 쪽을 남길지 정하고 버릴 쪽을 delete 로 지운 뒤 다시 하세요.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "kebab-case")]
enum Operation {
    /// Shows what belongs to an account.
    Audit,
    Delete,
    /// Links an account that is linked to nobody.
    Link,
    /// Takes an account from whom it is linked to.
    Move,
    /// Ends everything that somebody signed in to with the password.
    SignOut,
}

struct FoundAccount {
    id: String,
    name: String,
    email: Option<String>,
    handle: Option<String>,
    user_id: Option<String>,
    has_password: bool,
    linked_at: Option<Timestamp>,
    created_at: Timestamp,
}

struct Command<'a, I, O> {
    database: MySqlPool,
    storage: &'a Storage,
    input: I,
    output: O,
}

/// Shows or changes an account that is named by its handle or its address. Asks before it changes anything.
pub async fn manage_accounts(
    database: MySqlPool,
    arguments: &[&str],
    input: impl BufRead,
    output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let config = IidxConfig::from_env()?;
    let storage = Storage::new(config.storage, String::new(), Outbound::new(None));
    run(database, &storage, arguments, input, output).await
}

async fn run(
    database: MySqlPool,
    storage: &Storage,
    arguments: &[&str],
    input: impl BufRead,
    output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let (operation, name, user_id) = match *arguments {
        [operation, name] => (operation, name, None),
        [operation, name, user_id] => (operation, name, Some(user_id)),
        _ => return Err("할 일과 핸들이나 이메일을 적어 주세요.".into()),
    };
    let operation: Operation = operation
        .parse()
        .map_err(|_| "audit, delete, link, move, sign-out 가운데 하나를 적어 주세요.")?;
    let account = find_account(&database, name).await?.ok_or("그런 계정이 없습니다.")?;
    let mut command = Command {
        database,
        storage,
        input,
        output,
    };
    match (operation, user_id) {
        (Operation::Audit, None) => command.audit(&account).await,
        (Operation::Delete, None) => command.delete(&account).await,
        (Operation::SignOut, None) => command.sign_out(&account).await,
        (Operation::Link | Operation::Move, Some(user_id)) => command.change_link(operation, &account, user_id).await,
        (Operation::Link | Operation::Move, None) => Err("hub 사용자의 id 를 적어 주세요.".into()),
        (_, Some(_)) => Err("hub 사용자의 id 는 link 와 move 에만 적습니다.".into()),
    }
}

/// Addresses have an `@`, which handles never do.
async fn find_account(database: &MySqlPool, name: &str) -> sqlx::Result<Option<FoundAccount>> {
    let (email, handle) = if name.contains('@') {
        (Some(name.to_ascii_lowercase()), None)
    } else {
        (None, Some(name))
    };
    sqlx::query_as!(
        FoundAccount,
        r#"SELECT account.id, account.name, account.email, profile.handle AS "handle?", account.user_id,
                  account.password IS NOT NULL AS "has_password!: bool", account.linked_at, account.created_at
           FROM iidx_account account LEFT JOIN iidx_profile profile ON profile.account_id = account.id
           WHERE account.email = ? OR profile.handle = ?"#,
        email,
        handle
    )
    .fetch_optional(database)
    .await
}

impl FoundAccount {
    fn describe(&self) -> String {
        let handle = self.handle.as_deref().unwrap_or("핸들 없음");
        let email = self
            .email
            .as_deref()
            .map_or_else(|| "이메일 없음".to_owned(), |email| printable(&masked(email)));
        format!("{} ({handle}) {email}", printable(&self.name))
    }
}

async fn describe_user(database: &MySqlPool, user_id: &str) -> sqlx::Result<Option<String>> {
    let user = sqlx::query!("SELECT id, name, email FROM user WHERE id = ?", user_id);
    Ok(user
        .fetch_optional(database)
        .await?
        .map(|user| format!("{} {} ({:.8})", printable(&user.name), printable(&masked(&user.email)), user.id)))
}

impl<I: BufRead, O: Write> Command<'_, I, O> {
    async fn audit(&mut self, account: &FoundAccount) -> Result<(), Box<dyn Error>> {
        let counts = sqlx::query!(
            r#"SELECT
                (SELECT COUNT(*) FROM iidx_record WHERE account_id = account.id) AS "records!: i64",
                (SELECT COUNT(*) FROM iidx_record_history WHERE account_id = account.id) AS "changes!: i64",
                (SELECT COUNT(*) FROM iidx_import WHERE account_id = account.id) AS "imports!: i64",
                (SELECT COUNT(*) FROM iidx_post WHERE author_id = account.id) AS "posts!: i64",
                (SELECT COUNT(*) FROM iidx_comment WHERE author_id = account.id) AS "comments!: i64",
                (SELECT COUNT(*) FROM iidx_follow WHERE follower_id = account.id OR followee_id = account.id) AS "follows!: i64",
                (SELECT COUNT(*) FROM iidx_block WHERE blocker_id = account.id OR blocked_id = account.id) AS "blocks!: i64"
               FROM iidx_account account WHERE id = ?"#,
            account.id
        )
        .fetch_one(&self.database)
        .await?;
        let keys = sqlx::query_scalar!("SELECT `key` FROM iidx_file WHERE owner_id = ?", account.id)
            .fetch_all(&self.database)
            .await?;
        let mut kept = 0;
        for key in &keys {
            kept += usize::from(is_shown_by_others(&self.database, &account.id, key).await?);
        }
        let user = match &account.user_id {
            Some(user_id) => describe_user(&self.database, user_id).await?,
            None => None,
        };

        writeln!(self.output, "계정: {}", account.describe())?;
        writeln!(self.output, "가입한 시각: {}", account.created_at)?;
        writeln!(self.output, "비밀번호: {}", if account.has_password { "있음" } else { "없음" })?;
        writeln!(self.output, "이은 hub 사용자: {}", user.as_deref().unwrap_or("없음"))?;
        if let Some(linked_at) = account.linked_at {
            writeln!(self.output, "이은 시각: {linked_at}")?;
        }
        writeln!(
            self.output,
            "기록 {}, 이력 {}, 가져오기 {}, 글 {}, 댓글 {}, 팔로우 {}, 차단 {}",
            counts.records, counts.changes, counts.imports, counts.posts, counts.comments, counts.follows, counts.blocks
        )?;
        writeln!(self.output, "지울 파일 {}, 남의 글이 써서 남길 파일 {kept}", keys.len() - kept)?;
        Ok(())
    }

    fn is_confirmed(&mut self, consequence: &str) -> Result<bool, Box<dyn Error>> {
        write!(self.output, "{consequence} 계속할까요? (y/N): ")?;
        self.output.flush()?;
        let mut answer = String::new();
        self.input.read_line(&mut answer)?;
        let is_confirmed = answer.trim().eq_ignore_ascii_case("y");
        if !is_confirmed {
            writeln!(self.output, "\n아무것도 바꾸지 않았습니다.")?;
        }
        Ok(is_confirmed)
    }

    async fn delete(&mut self, account: &FoundAccount) -> Result<(), Box<dyn Error>> {
        self.audit(account).await?;
        if !self.is_confirmed("이 계정과 자료를 모두 지웁니다. 되돌릴 수 없습니다. hub 사용자는 남습니다.")? {
            return Ok(());
        }
        let keys = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            sqlx::query!("SELECT id FROM iidx_account WHERE id = ? FOR UPDATE", account.id)
                .fetch_optional(&mut *transaction)
                .await?;
            let keys = delete_rows(&mut transaction, &account.id).await?;
            transaction.commit().await?;
            Ok(keys)
        })
        .await?;
        let files = delete_files(&self.database, self.storage, &account.id, keys).await;
        writeln!(
            self.output,
            "계정을 지웠습니다. 파일 {}개를 지우고 {}개를 남겼습니다.",
            files.deleted,
            files.kept.len()
        )?;
        if files.failed.is_empty() {
            return Ok(());
        }
        for key in &files.failed {
            writeln!(self.output, "{key}")?;
        }
        Err("위의 파일을 지우지 못했습니다. 저장소에서 직접 지워 주세요.".into())
    }

    async fn sign_out(&mut self, account: &FoundAccount) -> Result<(), Box<dyn Error>> {
        writeln!(self.output, "계정: {}", account.describe())?;
        if self.is_confirmed("이 계정에 비밀번호로 들어온 로그인을 모두 끊습니다. 비밀번호는 그대로입니다.")?
        {
            let mut connection = self.database.acquire().await?;
            end_all_of_account(&mut connection, Site::Iidx, &account.id, None).await?;
            writeln!(self.output, "로그인을 끊었습니다.")?;
        }
        Ok(())
    }

    async fn change_link(&mut self, operation: Operation, account: &FoundAccount, user_id: &str) -> Result<(), Box<dyn Error>> {
        let user = describe_user(&self.database, user_id).await?.ok_or("그런 hub 사용자가 없습니다.")?;
        match (operation, account.user_id.as_deref()) {
            (_, Some(owner)) if owner == user_id => return Err("이미 그 hub 사용자에게 연결된 계정입니다.".into()),
            (Operation::Move, None) => return Err("아무에게도 연결되지 않은 계정입니다. 이으려면 link 를 쓰세요.".into()),
            (Operation::Move, Some(_)) | (_, None) => {}
            (_, Some(_)) => return Err("다른 hub 사용자에게 연결된 계정입니다. 옮기려면 move 를 쓰세요.".into()),
        }
        let accounts = Accounts::new(self.database.clone(), Arc::default());
        let previous = sqlx::query_scalar!("SELECT id FROM iidx_account WHERE user_id = ?", user_id);
        let previous = previous.fetch_optional(&self.database).await?;
        let mut consequence = "이 계정을 이 사용자에게 연결하고, 비밀번호를 비우고, 비밀번호로 들어온 로그인을 끊습니다.".to_owned();
        if let Some(previous) = &previous {
            let mut connection = self.database.acquire().await?;
            if !is_empty(&mut connection, previous).await? {
                return Err(HAS_ACCOUNT.into());
            }
            consequence.push_str(" 이 사용자의 비어 있는 새 계정을 지웁니다.");
        }

        writeln!(self.output, "계정: {}", account.describe())?;
        writeln!(self.output, "hub 사용자: {user}")?;
        if !self.is_confirmed(&consequence)? {
            return Ok(());
        }
        match accounts
            .attach(&account.id, account.user_id.as_deref(), user_id, Proof::Administrator)
            .await?
        {
            Linking::Linked => {
                writeln!(self.output, "연결했습니다. 비밀번호는 이 사용자가 설정에서 새로 정합니다.")?;
                Ok(())
            }
            Linking::HasAccount => Err(HAS_ACCOUNT.into()),
            Linking::OwnerDiffers | Linking::PasswordDiffers => Err("그사이에 연결이 바뀌었습니다. 아무것도 바꾸지 않았습니다.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        extract::ForwardedFor,
        iidx::testing::{
            ADMIN, AVATAR, FREE, FREE_PASSWORD, FakeStorage, IidxServer, OWN_PICTURE, OWNER, PASSWORD, Request, SHARED_PICTURE, SOCIAL,
            belongings, fill,
        },
    };

    const OTHER: &str = "compare-user-other";

    async fn run_with(server: &IidxServer, storage: &Storage, arguments: &[&str], answer: &str) -> (Result<(), String>, String) {
        let mut output = Vec::new();
        let result = run(server.database().clone(), storage, arguments, answer.as_bytes(), &mut output).await;
        (result.map_err(|error| error.to_string()), String::from_utf8(output).unwrap())
    }

    async fn run_command(server: &IidxServer, arguments: &[&str], answer: &str) -> (Result<(), String>, String) {
        let storage = Storage::new(None, String::new(), Outbound::new(None));
        run_with(server, &storage, arguments, answer).await
    }

    async fn stored(server: &IidxServer) -> Vec<(String, Option<String>, bool)> {
        let rows = sqlx::query!(r#"SELECT id, user_id, password IS NOT NULL AS "has_password!: bool" FROM iidx_account ORDER BY id"#);
        let rows = rows.fetch_all(server.database()).await.unwrap().into_iter();
        rows.map(|row| (row.id, row.user_id, row.has_password)).collect()
    }

    #[tokio::test]
    async fn shows_what_belongs_to_an_account() {
        let server = IidxServer::start("iidx_command_audit").await;
        fill(server.database(), OWNER).await;
        let before = belongings(server.database(), OWNER).await;
        for name in ["owner", "Owner@example.test"] {
            let (result, output) = run_command(&server, &["audit", name], "").await;
            assert_eq!(result, Ok(()));
            assert_eq!(
                output,
                "계정: 주인 (owner) ow***@example.test\n가입한 시각: 2026-01-01T00:00:00.000Z\n비밀번호: 있음\n\
                 이은 hub 사용자: 일반 사용자 us***@example.test (compare-)\n이은 시각: 2026-01-02T00:00:00.000Z\n\
                 기록 1, 이력 1, 가져오기 1, 글 1, 댓글 1, 팔로우 2, 차단 2\n지울 파일 2, 남의 글이 써서 남길 파일 1\n"
            );
        }
        let (result, output) = run_command(&server, &["audit", "social@example.test"], "").await;
        assert_eq!(result, Ok(()));
        assert!(
            output.starts_with("계정: 비밀번호 없음 (핸들 없음) so***@example.test\n"),
            "{output}"
        );
        assert!(output.contains("이은 hub 사용자: 없음\n기록 0"), "{output}");
        assert_eq!(belongings(server.database(), OWNER).await, before);
        server.stop().await;
    }

    #[tokio::test]
    async fn deletes_an_account_and_what_nobody_else_shows() {
        let storage = FakeStorage::default();
        let server = IidxServer::start("iidx_command_delete").await;
        let store = Storage::new(Some(storage.start().await), String::new(), Outbound::new(None));
        fill(server.database(), OWNER).await;
        let page = server.sign_in(OWNER).await;
        for answer in ["", "n\n", "yes\n"] {
            let (result, output) = run_with(&server, &store, &["delete", "owner"], answer).await;
            assert_eq!(result, Ok(()));
            assert!(output.ends_with("아무것도 바꾸지 않았습니다.\n"), "{output}");
        }
        assert_eq!(server.who(&page).await.as_deref(), Some(OWNER));
        assert_eq!(storage.deleted(), Vec::<String>::new());

        let (result, output) = run_with(&server, &store, &["delete", "owner"], "y\n").await;
        assert_eq!(result, Ok(()));
        assert!(output.ends_with("파일 2개를 지우고 1개를 남겼습니다.\n"), "{output}");
        assert_eq!(storage.deleted(), [AVATAR, OWN_PICTURE]);
        assert_eq!(belongings(server.database(), OWNER).await, (0, 2));
        assert_eq!(server.who(&page).await, None);
        // The user of the hub stays and can begin again.
        let shown = server.send(&Request::get("/account").session("hub-owner")).await;
        assert_eq!((shown.status, shown.body["data"]["account"].is_null()), (200, true));
        server.stop().await;
    }

    #[tokio::test]
    async fn names_the_files_that_it_could_not_delete() {
        let server = IidxServer::start("iidx_command_files").await;
        let broken = FakeStorage::breaking(AVATAR);
        let store = Storage::new(Some(broken.start().await), String::new(), Outbound::new(None));
        fill(server.database(), OWNER).await;
        let (result, output) = run_with(&server, &store, &["delete", "owner"], "y\n").await;
        assert!(result.unwrap_err().contains("지우지 못했습니다"));
        assert!(output.ends_with(&format!("1개를 남겼습니다.\n{AVATAR}\n")), "{output}");
        assert_eq!(broken.deleted(), [OWN_PICTURE]);

        server.run("DELETE FROM iidx_post").await;
        let missing = Storage::new(None, String::new(), Outbound::new(None));
        let keys = vec![SHARED_PICTURE.to_owned()];
        let files = delete_files(server.database(), &missing, OWNER, keys.clone()).await;
        assert_eq!((files.deleted, files.kept, files.failed), (0, Vec::new(), keys));
        server.stop().await;
    }

    #[tokio::test]
    async fn links_an_account_for_somebody_without_its_password() {
        let server = IidxServer::start("iidx_command_link").await;
        let before = stored(&server).await;
        let page = server.sign_in(FREE).await;
        let (result, output) = run_command(&server, &["link", "free", OTHER], "\n").await;
        assert_eq!(result, Ok(()));
        assert_eq!(
            output,
            "계정: Free \"User\" (free) fr***@example.test\nhub 사용자: Other \"User\" & <b> ot***@example.test (compare-)\n\
             이 계정을 이 사용자에게 연결하고, 비밀번호를 비우고, 비밀번호로 들어온 로그인을 끊습니다. 계속할까요? (y/N): \n\
             아무것도 바꾸지 않았습니다.\n"
        );
        assert_eq!(stored(&server).await, before);

        let (result, _) = run_command(&server, &["link", "free", OTHER], "y\n").await;
        assert_eq!(result, Ok(()));
        assert_eq!(stored(&server).await[1], (FREE.to_owned(), Some(OTHER.to_owned()), false));
        assert_eq!(server.who(&page).await, None);
        assert_eq!(server.who("hub-other").await.as_deref(), Some(FREE));
        let sign_in = |password: &str| {
            let body = json!({ "email": "free@example.test", "password": password });
            Request::post("/auth/sign-in/email").on_page().json(body)
        };
        assert_eq!(server.send(&sign_in(FREE_PASSWORD)).await.status, 401);
        let set = Request::put("/account/password").session("hub-other").on_page();
        assert_eq!(server.send(&set.json(json!({ "password": "another-password" }))).await.status, 200);
        assert_eq!(server.send(&sign_in("another-password")).await.status, 200);
        server.stop().await;
    }

    #[tokio::test]
    async fn an_empty_account_makes_way_for_the_linked_one() {
        let server = IidxServer::start("iidx_command_link_empty").await;
        let accounts = &server.iidx().accounts;
        accounts.create_for_user(OTHER, "새 계정").await.ok().unwrap();
        // This one was made with a social account and has no password.
        let (result, output) = run_command(&server, &["link", "social@example.test", OTHER], "y\n").await;
        assert_eq!(result, Ok(()));
        assert!(output.contains("비어 있는 새 계정을 지웁니다."), "{output}");
        assert_eq!(server.who("hub-other").await.as_deref(), Some(SOCIAL));
        assert_eq!(stored(&server).await.len(), 4);

        let (result, _) = run_command(&server, &["link", "free", "compare-user-normal"], "y\n").await;
        assert!(result.unwrap_err().contains("자료가 있는 다른 계정"));
        server.stop().await;
    }

    #[tokio::test]
    async fn takes_an_account_from_whom_it_does_not_belong_to() {
        let server = IidxServer::start("iidx_command_move").await;
        let page = server.sign_in(OWNER).await;
        let client = ForwardedFor(None);
        let accounts = &server.iidx().accounts;
        let verified = accounts.sign_in("owner@example.test", PASSWORD, &client).await.ok().unwrap();
        let (result, output) = run_command(&server, &["move", "owner", OTHER], "y\n").await;
        assert_eq!(result, Ok(()), "{output}");
        assert_eq!(stored(&server).await[0], (OWNER.to_owned(), Some(OTHER.to_owned()), false));
        assert_eq!(server.who(&page).await, None);
        assert_eq!(server.who("hub-owner").await, None);
        assert_eq!(server.who("hub-other").await.as_deref(), Some(OWNER));
        assert!(accounts.hold(&verified).await.is_err(), "somebody was about to sign in");
        server.stop().await;
    }

    #[tokio::test]
    async fn ends_what_was_signed_in_with_a_password() {
        let server = IidxServer::start("iidx_command_sign_out").await;
        let (page, other) = (server.sign_in(OWNER).await, server.sign_in(ADMIN).await);
        let (result, _) = run_command(&server, &["sign-out", "owner@example.test"], "y\n").await;
        assert_eq!(result, Ok(()));
        assert_eq!(server.who(&page).await, None);
        assert_eq!(server.who("hub-owner").await.as_deref(), Some(OWNER));
        assert_eq!(server.who(&other).await.as_deref(), Some(ADMIN));
        server.stop().await;
    }

    #[tokio::test]
    async fn says_why_it_cannot_change_anything() {
        let server = IidxServer::start("iidx_command_refusals").await;
        let before = stored(&server).await;
        for (arguments, reason) in [
            (&["audit"][..], "핸들이나 이메일을"),
            (&["unlink", "owner"], "가운데 하나를"),
            (&["audit", "nobody"], "그런 계정이 없습니다"),
            (&["delete", "ówner@example.test"], "그런 계정이 없습니다"),
            (&["audit", ""], "그런 계정이 없습니다"),
            (&["delete", "owner", OTHER], "link 와 move 에만"),
            (&["link", "free"], "id 를 적어"),
            (&["link", "free", "nobody"], "그런 hub 사용자가 없습니다"),
            (&["link", "owner", OTHER], "다른 hub 사용자에게"),
            (&["link", "owner", "compare-user-normal"], "이미 그 hub 사용자에게"),
            (&["move", "owner", "compare-user-normal"], "이미 그 hub 사용자에게"),
            (&["move", "free", OTHER], "아무에게도"),
            (&["move", "owner", "compare-user-admin"], "자료가 있는 다른 계정"),
        ] {
            let (result, _) = run_command(&server, arguments, "y\n").await;
            assert!(result.unwrap_err().contains(reason), "{arguments:?}");
        }
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }
}
