use std::{error::Error, io::Write};

use sqlx::{Connection, MySqlConnection, query, query_scalar};

/// Everything that keeps somebody signed in, with its name for the operator. Those at the sites come first, because the sessions of
/// the hub would take them along uncounted. An application adds here what it gives out itself. One with accounts also ends the
/// sessions of those that the user has linked and empties their passwords.
const GRANTS: [(&str, &str); 3] = [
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
    writeln!(output, "로그인 수단은 그대로입니다. GitHub 와 Google 의 계정을 먼저 되찾으세요.")?;
    Ok(connection.close().await?)
}
