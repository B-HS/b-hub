//! What statements of every part of the hub have in common.

use sqlx::{Encode, MySql, MySqlPool, QueryBuilder, Transaction, Type, mysql::MySqlQueryResult};

/// Adds values between brackets, as after `IN`. There has to be one at least.
pub fn push_list<'a, T: 'a + Encode<'a, MySql> + Type<MySql>>(query: &mut QueryBuilder<MySql>, values: impl IntoIterator<Item = T>) {
    query.push("(");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value);
    }
    query.push(")");
}

/// Begins a transaction that other requests of the same user wait for, so that what it checks stays true until it is over.
/// A user who has just been deleted is [`sqlx::Error::RowNotFound`].
pub async fn begin_for_user(database: &MySqlPool, user_id: &str) -> sqlx::Result<Transaction<'static, MySql>> {
    let mut transaction = database.begin().await?;
    sqlx::query_scalar!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
        .fetch_one(&mut *transaction)
        .await?;
    Ok(transaction)
}

/// The number that a table with an `INT` column has given a new row.
pub fn new_id(inserted: &MySqlQueryResult) -> i32 {
    i32::try_from(inserted.last_insert_id()).expect("the column is an INT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_list_between_brackets() {
        let mut query = QueryBuilder::new("SELECT * FROM user WHERE id IN ");
        push_list(&mut query, ["a", "b"]);
        query.push(" AND id NOT IN ");
        push_list(&mut query, [1]);
        assert_eq!(query.into_sql().as_str(), "SELECT * FROM user WHERE id IN (?, ?) AND id NOT IN (?)");
    }
}
