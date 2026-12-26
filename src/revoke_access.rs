use std::{error::Error, io::Write};

use sqlx::{Connection, MySqlConnection, query, query_scalar};

/// Everything that keeps somebody signed in, with its name for the operator. Those at the sites come first, because the sessions of
/// the hub would take them along uncounted. An application adds here what it gives out itself. One with accounts also ends the
/// sessions of those that the user has linked and empties their passwords.
const GRANTS: [(&str, &str); 6] = [
    // The password goes first, so that nobody signs in with it while the rest is being ended.
    (
        "게임 계정의 비밀번호",
        "UPDATE rbms_account SET password = NULL WHERE user_id = ? AND password IS NOT NULL",
    ),
    (
        "게임 비밀번호로 들어온 로그인",
        "DELETE site_session FROM site_session JOIN rbms_account ON rbms_account.id = site_session.account_id
         WHERE site_session.site = 'rbms' AND rbms_account.user_id = ?",
    ),
    (
        "게임의 토큰",
        "UPDATE rbms_api_token JOIN rbms_account ON rbms_account.id = rbms_api_token.account_id
         SET rbms_api_token.revoked = TRUE WHERE rbms_account.user_id = ? AND rbms_api_token.revoked = FALSE",
    ),
    ("사이트의 로그인", "DELETE FROM site_session WHERE user_id = ?"),
    ("hub 의 로그인", "DELETE FROM session WHERE user_id = ?"),
    ("hub 의 API 토큰", "DELETE FROM api_token WHERE user_id = ?"),
];

/// Ends every session and every token of a user at once, for when somebody else got hold of the account.
pub async fn revoke_access(database_url: &str, user_id: &str, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let mut connection = MySqlConnection::connect(database_url).await?;
    let mut transaction = connection.begin().await?;
    // A new session or token needs the user as well, so nothing is added meanwhile.
    let user_id: Option<String> = query_scalar!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
        .fetch_optional(&mut *transaction)
        .await?;
    let user_id = user_id.ok_or("그 id 의 사용자가 없습니다")?;
    let mut counts = Vec::new();
    for (name, statement) in GRANTS {
        let revoked = query(statement).bind(&user_id).execute(&mut *transaction).await?;
        counts.push((name, revoked.rows_affected()));
    }
    transaction.commit().await?;
    for (name, count) in counts {
        writeln!(output, "{name} {count}개를 끊었습니다.")?;
    }
    writeln!(
        output,
        "lazy 앱의 로그인은 이 명령에 들어 있지 않습니다. 막으려면 사용자를 정지하거나 LAZY_JWT_SECRET 을 바꾸세요. 키를 바꾸면 모든 사람이 다시 로그인합니다."
    )?;
    writeln!(output, "로그인 수단은 그대로입니다. GitHub 와 Google 의 계정을 먼저 되찾으세요.")?;
    Ok(connection.close().await?)
}

#[cfg(test)]
mod tests {
    use sqlx::raw_sql;

    use super::*;
    use crate::testing::TestServer;

    #[tokio::test]
    async fn ends_what_a_game_account_was_signed_in_with() {
        let server = TestServer::start("revoke_game_account").await;
        let accounts = "
            INSERT INTO rbms_account (id, user_id, login_id, password, name) VALUES
                ('linked', 'compare-user-normal', 'linked', 'hash', ''), ('other', NULL, 'other', 'hash', '');
            INSERT INTO rbms_api_token (id, account_id, token_hash) SELECT id, id, id FROM rbms_account;
            INSERT INTO site_session (token_hash, site, account_id, expires_at)
                SELECT id, 'rbms', id, '2036-01-01' FROM rbms_account;
            INSERT INTO site_session (token_hash, site, account_id, expires_at) VALUES ('elsewhere', 'iidx', 'linked', '2036-01-01');";
        raw_sql(accounts).execute(&server.database).await.unwrap();
        let mut output = Vec::new();
        revoke_access(server.database_url.as_str(), "compare-user-normal", &mut output)
            .await
            .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("게임의 토큰 1개를 끊었습니다."), "{output}");
        assert!(output.contains("lazy 앱의 로그인은 이 명령에 들어 있지 않습니다."), "{output}");

        let working = "SELECT id FROM rbms_account WHERE password IS NOT NULL
             UNION ALL SELECT id FROM rbms_api_token WHERE revoked = FALSE
             UNION ALL SELECT token_hash FROM site_session WHERE account_id IS NOT NULL ORDER BY 1";
        let working: Vec<String> = query_scalar(working).fetch_all(&server.database).await.unwrap();
        assert_eq!(working, ["elsewhere", "other", "other", "other"]);
        server.stop().await;
    }
}
