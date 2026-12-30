use sqlx::{MySqlConnection, MySqlPool, QueryBuilder};

use crate::{error::is_missing_parent, like};

/// A kind of mark, and where the marks of hub accounts are stored.
pub struct Kind {
    pub label: &'static str,
    /// How `trender_legacy_marks` calls it.
    name: &'static str,
    table: &'static str,
    column: &'static str,
    /// The table of what is marked.
    targets: &'static str,
}

/// Every count of marks is in this order.
pub const KINDS: [Kind; 3] = [
    Kind {
        label: "기사 북마크",
        name: "article_bookmark",
        table: "trender_article_bookmarks",
        column: "article_id",
        targets: "trender_articles",
    },
    Kind {
        label: "리포트 북마크",
        name: "report_bookmark",
        table: "trender_report_bookmarks",
        column: "report_id",
        targets: "trender_reports",
    },
    Kind {
        label: "읽음",
        name: "article_view",
        table: "trender_article_views",
        column: "article_id",
        targets: "trender_articles",
    },
];

/// The users of trender from before it kept its data here. Nobody knows which hub accounts they have until they are
/// linked by hand. Only the linking tool may read them.
pub struct LegacyUsers {
    database: MySqlPool,
}

pub struct LegacyUser {
    pub id: String,
    pub name: String,
    pub marks: [i64; 3],
    /// How many of the marks are on something that no longer exists.
    pub missing: i64,
    pub account: Option<Account>,
}

/// A hub account.
pub struct Account {
    pub id: String,
    pub name: String,
    pub email: String,
}

/// What became of the marks of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Linked {
    pub added: u64,
    /// Marks that the account had already.
    pub existing: u64,
    /// Marks on something that no longer exists.
    pub missing: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("다른 곳에서 먼저 연결하거나 되돌렸습니다. 아무것도 바꾸지 않았습니다.")]
    Changed,
    #[error("그 hub 계정이 없습니다. 아무것도 바꾸지 않았습니다.")]
    AccountMissing,
    #[error("종류를 알 수 없는 기록이 있습니다. 아무것도 바꾸지 않았습니다.")]
    UnknownKind,
    #[error("DB 오류가 났습니다. 아무것도 바꾸지 않았습니다. ({0})")]
    Database(#[from] sqlx::Error),
    #[error("저장하는 중에 DB 오류가 났습니다. 바뀌었는지 목록에서 확인하세요. ({0})")]
    Commit(sqlx::Error),
}

impl Kind {
    /// Gives an account the marks that it does not have yet, and remembers which ones those are.
    async fn copy(&self, connection: &mut MySqlConnection, legacy_user_id: &str, account_id: &str) -> sqlx::Result<Linked> {
        let Self {
            name,
            table,
            column,
            targets,
            ..
        } = *self;
        let mut select = QueryBuilder::new(format!(
            "UPDATE trender_legacy_marks AS m JOIN {targets} AS target ON target.id = m.target_id \
             LEFT JOIN {table} AS own ON own.{column} = m.target_id AND own.user_id = "
        ));
        select.push_bind(account_id);
        select.push(" SET m.is_added = TRUE WHERE own.user_id IS NULL AND m.kind = ");
        select.push_bind(name).push(" AND m.legacy_user_id = ").push_bind(legacy_user_id);
        select.build().execute(&mut *connection).await?;

        let mut insert = QueryBuilder::new(format!("INSERT INTO {table} (user_id, {column}) SELECT "));
        insert.push_bind(account_id);
        insert.push(", target_id FROM trender_legacy_marks WHERE is_added AND kind = ");
        insert.push_bind(name).push(" AND legacy_user_id = ").push_bind(legacy_user_id);
        let added = insert.build().execute(&mut *connection).await?.rows_affected();

        let mut count = QueryBuilder::new(format!(
            "SELECT CAST(COUNT(*) AS UNSIGNED), CAST(COUNT(target.id) AS UNSIGNED) FROM trender_legacy_marks AS m \
             LEFT JOIN {targets} AS target ON target.id = m.target_id WHERE m.kind = "
        ));
        count.push_bind(name).push(" AND m.legacy_user_id = ").push_bind(legacy_user_id);
        let (marks, found): (u64, u64) = count.build_query_as().fetch_one(connection).await?;
        Ok(Linked {
            added,
            existing: found - added,
            missing: marks - found,
        })
    }

    /// Takes back the marks that an account got from previous users, and returns how many.
    async fn take_back(&self, connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<u64> {
        let Self { name, table, column, .. } = *self;
        let mut delete = QueryBuilder::new(format!(
            "DELETE own FROM {table} AS own JOIN trender_legacy_marks AS m ON m.target_id = own.{column} \
             JOIN trender_legacy_users AS l ON l.id = m.legacy_user_id AND l.user_id = own.user_id \
             WHERE m.is_added AND m.kind = "
        ));
        delete.push_bind(name).push(" AND own.user_id = ").push_bind(account_id);
        Ok(delete.build().execute(connection).await?.rows_affected())
    }
}

impl LegacyUsers {
    pub fn new(database: MySqlPool) -> Self {
        Self { database }
    }

    pub async fn database_name(&self) -> sqlx::Result<Option<String>> {
        sqlx::query_scalar!("SELECT DATABASE()").fetch_one(&self.database).await
    }

    /// Lists everybody, starting with those who are not linked yet.
    pub async fn list(&self) -> sqlx::Result<Vec<LegacyUser>> {
        let users = sqlx::query!(
            r#"SELECT l.id, l.name,
                      COUNT(IF(m.kind = 'article_bookmark', 1, NULL)) AS article_bookmarks,
                      COUNT(IF(m.kind = 'report_bookmark', 1, NULL)) AS report_bookmarks,
                      COUNT(IF(m.kind = 'article_view', 1, NULL)) AS article_views,
                      COUNT(m.target_id) - COUNT(COALESCE(a.id, r.id)) AS "missing!",
                      u.id AS account_id, u.name AS account_name, u.email AS account_email
               FROM trender_legacy_users AS l
               LEFT JOIN user AS u ON u.id = l.user_id
               LEFT JOIN trender_legacy_marks AS m ON m.legacy_user_id = l.id
               LEFT JOIN trender_articles AS a ON a.id = m.target_id AND m.kind <> 'report_bookmark'
               LEFT JOIN trender_reports AS r ON r.id = m.target_id AND m.kind = 'report_bookmark'
               GROUP BY l.id
               ORDER BY l.user_id IS NOT NULL, l.name, l.id"#
        )
        .fetch_all(&self.database)
        .await?;
        let users = users.into_iter().map(|user| LegacyUser {
            id: user.id,
            name: user.name,
            marks: [user.article_bookmarks, user.report_bookmarks, user.article_views],
            missing: user.missing,
            account: match (user.account_id, user.account_name, user.account_email) {
                (Some(id), Some(name), Some(email)) => Some(Account { id, name, email }),
                _ => None,
            },
        });
        Ok(users.collect())
    }

    /// Finds hub accounts by a part of their name or address.
    pub async fn find_accounts(&self, text: &str, limit: usize) -> sqlx::Result<Vec<Account>> {
        let pattern = like::containing(text);
        sqlx::query_as!(
            Account,
            "SELECT id, name, email FROM user WHERE name LIKE ? OR email LIKE ? ORDER BY name, id LIMIT ?",
            pattern,
            pattern,
            limit as u64
        )
        .fetch_all(&self.database)
        .await
    }

    /// Gives the marks of a previous user to a hub account.
    pub async fn link(&self, legacy_user_id: &str, account_id: &str) -> Result<[Linked; 3], LinkError> {
        let mut transaction = self.database.begin().await?;
        let claimed = sqlx::query!(
            "UPDATE trender_legacy_users SET user_id = ? WHERE id = ? AND user_id IS NULL",
            account_id,
            legacy_user_id
        )
        .execute(&mut *transaction)
        .await
        .map_err(|error| {
            if is_missing_parent(&error) {
                LinkError::AccountMissing
            } else {
                error.into()
            }
        })?;
        if claimed.rows_affected() != 1 {
            return Err(LinkError::Changed);
        }

        // An account that was linked before and then deleted leaves these behind.
        let reset = sqlx::query!(
            "UPDATE trender_legacy_marks SET is_added = FALSE WHERE legacy_user_id = ?",
            legacy_user_id
        );
        let marks = reset.execute(&mut *transaction).await?.rows_affected();
        let mut results = [Linked::default(); 3];
        for (kind, linked) in KINDS.iter().zip(&mut results) {
            *linked = kind.copy(&mut transaction, legacy_user_id, account_id).await?;
        }
        let counted: u64 = results.iter().map(|linked| linked.added + linked.existing + linked.missing).sum();
        if counted != marks {
            return Err(LinkError::UnknownKind);
        }
        transaction.commit().await.map_err(LinkError::Commit)?;
        Ok(results)
    }

    /// Takes back everything that a hub account got from previous users, who have to be exactly the expected ones. It is
    /// all or nothing because two of them can have marked the same article, which was only added for the first.
    pub async fn unlink(&self, account_id: &str, expected_ids: &[&str]) -> Result<[u64; 3], LinkError> {
        let mut transaction = self.database.begin().await?;
        let linked = sqlx::query_scalar!("SELECT id FROM trender_legacy_users WHERE user_id = ? FOR UPDATE", account_id)
            .fetch_all(&mut *transaction)
            .await?;
        if linked.len() != expected_ids.len() || !linked.iter().all(|id| expected_ids.contains(&id.as_str())) {
            return Err(LinkError::Changed);
        }

        let mut results = [0; 3];
        for (kind, removed) in KINDS.iter().zip(&mut results) {
            *removed = kind.take_back(&mut transaction, account_id).await?;
        }
        for statement in [
            sqlx::query!(
                "UPDATE trender_legacy_marks AS m JOIN trender_legacy_users AS l ON l.id = m.legacy_user_id
                 SET m.is_added = FALSE WHERE l.user_id = ?",
                account_id
            ),
            sqlx::query!("UPDATE trender_legacy_users SET user_id = NULL WHERE user_id = ?", account_id),
        ] {
            statement.execute(&mut *transaction).await?;
        }
        transaction.commit().await.map_err(LinkError::Commit)?;
        Ok(results)
    }
}
