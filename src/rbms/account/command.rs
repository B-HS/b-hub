//! What an administrator does on the server when somebody else has linked an account first, or cannot do it themselves.

use std::{
    error::Error,
    io::{BufRead, Write},
};

use sqlx::MySqlPool;

use super::{end_sessions, has_account_already, input::is_login_id, link::sign_out_everywhere};
use crate::{
    error::retry_locked,
    mask::{masked, printable},
    rbms::ai,
    time::Timestamp,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum Change {
    /// Links an account that is linked to nobody, for somebody who does not know its password. Nobody else shall sign in with it
    /// either, and the keys for AI services go, because whoever had the account before pays for them. The game stays signed in.
    Link,
    /// Takes an account from whom it is linked to, along with the password, the keys for AI services and everything that was
    /// signed in.
    Move,
}

struct GameAccount {
    id: String,
    login_id: String,
    name: String,
    user_id: Option<String>,
}

/// Links a game account to a user of the hub, or moves it to another one. Shows both and asks before it changes anything.
pub async fn change_account_link(
    database: MySqlPool,
    change: &str,
    login_id: &str,
    user_id: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), Box<dyn Error>> {
    let change: Change = change.parse().map_err(|_| "link 나 move 를 적어 주세요.")?;
    let account = find_account(&database, login_id).await?.ok_or("그런 게임 계정이 없습니다.")?;
    let user = sqlx::query!("SELECT id, name, email FROM user WHERE id = ?", user_id);
    let user = user.fetch_optional(&database).await?.ok_or("그런 hub 사용자가 없습니다.")?;
    let consequence = match (change, account.user_id.as_deref()) {
        (_, Some(owner)) if owner == user.id => return Err("이미 그 hub 사용자에게 연결된 계정입니다.".into()),
        (Change::Link, Some(_)) => return Err("다른 hub 사용자에게 연결된 계정입니다. 옮기려면 move 를 쓰세요.".into()),
        (Change::Move, None) => return Err("아무에게도 연결되지 않은 계정입니다. 이으려면 link 를 쓰세요.".into()),
        (Change::Link, None) => "비밀번호를 비우고, 등록한 AI 키를 지우고, 웹의 로그인을 끊습니다. 게임의 로그인은 그대로 둡니다.",
        (Change::Move, Some(_)) => "지금의 연결을 끊고, 비밀번호와 등록한 AI 키를 지우고, 모든 로그인을 끊습니다.",
    };

    writeln!(output, "게임 계정: {} ({})", printable(&account.name), account.login_id)?;
    let mail = printable(&masked(&user.email));
    writeln!(output, "hub 사용자: {} {mail} ({:.8})", printable(&user.name), user.id)?;
    write!(output, "이 게임 계정을 이 사용자에게 연결합니다. {consequence} 계속할까요? (y/N): ")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        writeln!(output, "\n아무것도 바꾸지 않았습니다.")?;
        return Ok(());
    }

    let changed = match change {
        Change::Link => link(&database, &account.id, &user.id).await,
        Change::Move => take_over(&database, &account, &user.id).await,
    };
    match changed {
        Ok(true) => writeln!(output, "연결했습니다. 게임 비밀번호는 이 사용자가 웹에서 새로 정합니다.")?,
        Ok(false) => return Err("그사이에 연결이 바뀌었습니다. 아무것도 바꾸지 않았습니다.".into()),
        Err(error) if has_account_already(&error) => {
            return Err("그 hub 사용자에게 이미 다른 게임 계정이 있습니다. 아무것도 바꾸지 않았습니다.".into());
        }
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

async fn find_account(database: &MySqlPool, login_id: &str) -> sqlx::Result<Option<GameAccount>> {
    if !is_login_id(login_id) {
        return Ok(None);
    }
    sqlx::query_as!(
        GameAccount,
        "SELECT id, login_id, name, user_id FROM rbms_account WHERE login_id = ?",
        login_id
    )
    .fetch_optional(database)
    .await
}

async fn link(database: &MySqlPool, account_id: &str, user_id: &str) -> sqlx::Result<bool> {
    retry_locked(async || {
        let mut transaction = database.begin().await?;
        let now = Timestamp::now();
        let linked = sqlx::query!(
            "UPDATE rbms_account SET user_id = ?, linked_at = ?, updated_at = ?, password = NULL WHERE id = ? AND user_id IS NULL",
            user_id,
            now,
            now,
            account_id
        );
        let is_linked = linked.execute(&mut *transaction).await?.rows_affected() > 0;
        if is_linked {
            end_sessions(&mut transaction, account_id).await?;
            ai::forget_all(&mut transaction, account_id).await?;
        }
        transaction.commit().await?;
        Ok(is_linked)
    })
    .await
}

/// Whoever has the account now may know its password and hold tokens for it, so neither may work afterwards. The
/// keys for AI services are paid for by whom the account is taken from.
async fn take_over(database: &MySqlPool, account: &GameAccount, user_id: &str) -> sqlx::Result<bool> {
    retry_locked(async || {
        let mut transaction = database.begin().await?;
        let now = Timestamp::now();
        let moved = sqlx::query!(
            "UPDATE rbms_account SET user_id = ?, linked_at = ?, updated_at = ?, password = NULL WHERE id = ? AND user_id = ?",
            user_id,
            now,
            now,
            account.id,
            account.user_id
        );
        let is_moved = moved.execute(&mut *transaction).await?.rows_affected() > 0;
        if is_moved {
            sign_out_everywhere(&mut transaction, &account.id).await?;
            ai::forget_all(&mut transaction, &account.id).await?;
        }
        transaction.commit().await?;
        Ok(is_moved)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_util::future::join_all;
    use serde_json::json;
    use sqlx::raw_sql;

    use super::*;
    use crate::rbms::{
        Caller, Code,
        ai::{
            Provider,
            testing::{AiServer, Reply},
        },
        testing::{FREE_PASSWORD, FREE_TOKEN, GameServer, OWNER_TOKEN, PASSWORD, Request},
    };

    async fn run(server: &GameServer, arguments: [&str; 3], answer: &str) -> (Result<(), String>, String) {
        let mut output = Vec::new();
        let [change, login_id, user_id] = arguments;
        let database = server.database().clone();
        let result = change_account_link(database, change, login_id, user_id, answer.as_bytes(), &mut output).await;
        (result.map_err(|error| error.to_string()), String::from_utf8(output).unwrap())
    }

    async fn stored(server: &GameServer) -> Vec<(String, Option<String>, bool)> {
        let rows = sqlx::query!(r#"SELECT id, user_id, password IS NULL AS "is_empty!: bool" FROM rbms_account ORDER BY id"#);
        let rows = rows.fetch_all(server.database()).await.unwrap().into_iter();
        rows.map(|row| (row.id, row.user_id, row.is_empty)).collect()
    }

    #[tokio::test]
    async fn links_an_account_after_a_clear_answer() {
        let server = GameServer::start("rbms_command_link").await;
        let before = stored(&server).await;
        let page = server.sign_in("rbms-user-free").await;
        let arguments = ["link", "kuro_neko", "compare-user-other"];
        for answer in ["", "\n", "n\n", "yes\n"] {
            let (result, output) = run(&server, arguments, answer).await;
            assert_eq!(result, Ok(()));
            assert!(output.ends_with("아무것도 바꾸지 않았습니다.\n"), "{output}");
            assert_eq!(stored(&server).await, before);
        }
        let (result, output) = run(&server, arguments, "y\n").await;
        assert_eq!(result, Ok(()));
        assert_eq!(
            output,
            "게임 계정: 黒猫 (Kuro_neko)\nhub 사용자: Other \"User\" & <b> ot***@example.test (compare-)\n이 게임 계정을 이 사용자에게 \
             연결합니다. 비밀번호를 비우고, 등록한 AI 키를 지우고, 웹의 로그인을 끊습니다. 게임의 로그인은 그대로 둡니다. 계속할까요? (y/N): 연결했습니다. \
             게임 비밀번호는 이 사용자가 웹에서 새로 정합니다.\n"
        );
        assert_eq!(
            stored(&server).await[1],
            ("rbms-user-free".to_owned(), Some("compare-user-other".to_owned()), true)
        );
        let me = Request::get("/auth/me");
        assert_eq!(server.send(&me.clone().token(FREE_TOKEN)).await.status, 200);
        assert_eq!(server.send(&me.session(&page)).await.status, 401);
        server.stop().await;
    }

    #[tokio::test]
    async fn takes_an_account_from_whom_it_does_not_belong_to() {
        let server = GameServer::start("rbms_command_move").await;
        let page = server.sign_in("rbms-user-owner").await;
        let (result, output) = run(&server, ["move", "owner", "compare-user-other"], "y\n").await;
        assert_eq!(result, Ok(()), "{output}");
        assert_eq!(
            stored(&server).await[2],
            ("rbms-user-owner".to_owned(), Some("compare-user-other".to_owned()), true)
        );
        for request in [Request::get("/auth/me").token(OWNER_TOKEN), Request::get("/auth/me").session(&page)] {
            assert_eq!(server.send(&request).await.status, 401);
        }
        assert_eq!(
            server.send(&Request::get("/auth/me").session("hub-other")).await.body["id"],
            "owner"
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn a_moved_account_starts_without_keys_for_ai_services() {
        let server = AiServer::start("rbms_command_move_keys").await;
        let (owner, other) = ("rbms-user-owner", "rbms-user-free");
        for account_id in [owner, other] {
            server.register(account_id, Provider::Openai, Some("gpt-a")).await;
        }
        server.stand_in.reply(Reply {
            body: "{}".to_owned(),
            delay: Duration::from_millis(500),
            ..Reply::default()
        });
        // The answer about this key only comes when somebody else has the account.
        let late = server.ai().register(owner, Provider::Anthropic, "made-up-key-of-before");
        let moved = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            run(&server.game, ["move", "owner", "compare-user-other"], "y\n").await.0
        };
        let (late, moved) = tokio::join!(late, moved);
        assert_eq!(moved, Ok(()));
        assert_eq!(late.unwrap_err().code(), Code::Unauthorized);
        assert_eq!(server.ai().credentials(owner).await.unwrap(), []);
        assert_eq!(server.ai().credentials(other).await.unwrap().len(), 1);

        server.stand_in.take_requests();
        let models = Request::get("/fe/me/ai/credentials/openai/models").session("hub-other");
        assert_eq!(server.game.send(&models).await.code(), "AI_CREDENTIAL_NOT_FOUND");
        assert!(server.stand_in.take_requests().is_empty());
        server.register(owner, Provider::Openai, None).await;
        assert_eq!(server.ai().credentials(owner).await.unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_linked_account_starts_without_keys_for_ai_services() {
        let server = AiServer::start("rbms_command_link_keys").await;
        let (linked, other) = ("rbms-user-free", "rbms-user-owner");
        for account_id in [linked, other] {
            server.register(account_id, Provider::Openai, Some("gpt-a")).await;
        }
        server.stand_in.reply(Reply {
            body: "{}".to_owned(),
            delay: Duration::from_millis(500),
            ..Reply::default()
        });
        let late = server.ai().register(linked, Provider::Anthropic, "made-up-key-of-before");
        let link = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            run(&server.game, ["link", "kuro_neko", "compare-user-other"], "y\n").await.0
        };
        let (late, done) = tokio::join!(late, link);
        assert_eq!(done, Ok(()));
        assert_eq!(late.unwrap_err().code(), Code::Unauthorized);
        assert_eq!(server.ai().credentials(linked).await.unwrap(), []);
        assert_eq!(server.ai().credentials(other).await.unwrap().len(), 1);
        server.stop().await;
    }

    #[tokio::test]
    async fn nobody_slips_through_who_was_about_to_sign_in() {
        let server = GameServer::start("rbms_command_race").await;
        let accounts = &server.rbms().accounts;
        let verified = accounts.sign_in("owner", PASSWORD, Caller::Game).await.ok().unwrap();
        let (result, _) = run(&server, ["move", "owner", "compare-user-other"], "y\n").await;
        assert_eq!(result, Ok(()));
        assert_eq!(
            accounts.issue_token(&verified, "login").await.unwrap_err().code(),
            Code::Unauthorized
        );
        assert_eq!(accounts.hold(&verified).await.err().unwrap().code(), Code::Unauthorized);

        let verified = accounts.sign_in("Kuro_neko", FREE_PASSWORD, Caller::Game).await.ok().unwrap();
        raw_sql("UPDATE rbms_account SET password = NULL WHERE id = 'rbms-user-free'")
            .execute(server.database())
            .await
            .unwrap();
        let refusal = accounts.link("compare-user-normal", &verified).await.unwrap_err();
        assert_eq!(refusal.code(), Code::Unauthorized);

        // The same with requests that are on their way.
        let credentials = json!({ "id": "admin", "password": PASSWORD });
        let requests: Vec<_> = (0..12)
            .map(|number| {
                let path = ["/auth/login", "/fe/auth/login"][number % 2];
                let request = Request::post(path).json(credentials.clone()).on_page();
                request.of_client(&format!("203.0.113.{number}"))
            })
            .collect();
        let sent = join_all(requests.iter().map(|request| server.send(request)));
        let moved = async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            run(&server, ["move", "admin", "compare-user-normal"], "y\n").await.0
        };
        let (answers, moved) = tokio::join!(sent, moved);
        assert_eq!(moved, Ok(()));
        for answer in answers {
            let me = Request::get("/auth/me");
            let me = match answer.body["token"].as_str() {
                Some(token) => me.token(token),
                None if answer.status == 200 => me.session(&answer.session()),
                None => continue,
            };
            assert_eq!(server.send(&me).await.status, 401);
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn says_why_it_cannot_change_anything() {
        let server = GameServer::start("rbms_command_refusals").await;
        let before = stored(&server).await;
        for (arguments, reason) in [
            (["unlink", "owner", "compare-user-other"], "link 나 move"),
            (["link", "nobody", "compare-user-other"], "그런 게임 계정이 없습니다"),
            (["link", "öwner", "compare-user-other"], "그런 게임 계정이 없습니다"),
            (["link", "Kuro_neko", "nobody"], "그런 hub 사용자가 없습니다"),
            (["link", "owner", "compare-user-other"], "다른 hub 사용자에게"),
            (["link", "owner", "compare-user-normal"], "이미 그 hub 사용자에게"),
            (["move", "Kuro_neko", "compare-user-other"], "아무에게도"),
            (["link", "Kuro_neko", "compare-user-normal"], "이미 다른 게임 계정이"),
            (["move", "owner", "compare-user-admin"], "이미 다른 게임 계정이"),
        ] {
            let (result, _) = run(&server, arguments, "y\n").await;
            assert!(result.unwrap_err().contains(reason), "{arguments:?}");
        }
        assert_eq!(stored(&server).await, before);
        server.stop().await;
    }
}
