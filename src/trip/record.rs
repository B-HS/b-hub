//! The rows below a trip. All of them are read and saved in the same way, so each kind only says which columns it has.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Serialize, Serializer};
use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, MySql, MySqlConnection, QueryBuilder, query::Query, query_as, query_scalar};
use uuid::Uuid;

use super::input::{Checked, Fields, Input};
use crate::time::Timestamp;

pub type Statement<'q> = Query<'q, MySql, <MySql as sqlx::Database>::Arguments>;

/// What visitors write into a row of one table.
pub trait Row: Sync {
    const TABLE: &'static str;
    /// The column that says what the row belongs to, and its name in answers.
    const PARENT: (&'static str, &'static str);
    /// The column that says where the row stands among the others, and its name in answers.
    const POSITION: (&'static str, &'static str) = ("sort_order", "sortOrder");
    const COLUMNS: &'static [&'static str];
    /// Whether the table says when a row was made.
    const IS_DATED: bool = false;

    /// Adds the values in the order of the columns.
    fn bind<'q>(&'q self, statement: Statement<'q>) -> Statement<'q>;
}

/// Says which table holds a kind of row. Its fields have the names of their columns.
macro_rules! row {
    ($kind:ty, $table:literal, $parent:literal as $parent_name:literal, [$($field:ident),+] $(, $name:ident: $type:ty = $value:expr)*) => {
        impl Row for $kind {
            const TABLE: &'static str = $table;
            const PARENT: (&'static str, &'static str) = ($parent, $parent_name);
            const COLUMNS: &'static [&'static str] = &[$(stringify!($field)),+];
            $(const $name: $type = $value;)*

            fn bind<'q>(&'q self, statement: Statement<'q>) -> Statement<'q> {
                statement$(.bind(&self.$field))+
            }
        }
    };
}

pub(super) use row;

/// A row as it was submitted. Without the identifier of a row that is stored, it is a new one.
#[derive(Clone, Debug, Serialize)]
pub struct Edited<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(flatten)]
    pub row: T,
}

/// A stored row.
#[derive(Clone, Debug, FromRow)]
pub struct Stored<T> {
    pub id: String,
    parent_id: String,
    position: i32,
    #[sqlx(default)]
    created_at: Option<Timestamp>,
    #[sqlx(flatten)]
    pub row: T,
}

impl<T: Input> Input for Edited<T> {
    fn read(value: &Value) -> Checked<Self> {
        let row = T::read(value)?;
        Ok(Self {
            id: Fields::of(value)?.id()?,
            row,
        })
    }
}

impl<T> From<T> for Edited<T> {
    fn from(row: T) -> Self {
        Self { id: None, row }
    }
}

/// Names the parent and the position as the table of the row does.
impl<T: Row + Serialize> Serialize for Stored<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Flat<'a, T> {
            id: &'a str,
            #[serde(flatten)]
            parent: BTreeMap<&'a str, &'a str>,
            #[serde(flatten)]
            position: BTreeMap<&'a str, i32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            created_at: Option<Timestamp>,
            #[serde(flatten)]
            row: &'a T,
        }

        Flat {
            id: &self.id,
            parent: BTreeMap::from([(T::PARENT.1, self.parent_id.as_str())]),
            position: BTreeMap::from([(T::POSITION.1, self.position)]),
            created_at: self.created_at,
            row: &self.row,
        }
        .serialize(serializer)
    }
}

/// The form in which identifiers are compared. For the database, those in capitals are the same, and it stores them as they were sent.
pub fn comparable(id: &str) -> String {
    id.to_ascii_lowercase()
}

/// The rows that belong to one trip, in their order.
pub async fn load<T>(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<Vec<Stored<T>>>
where
    T: Row + for<'r> FromRow<'r, sqlx::mysql::MySqlRow> + Send + Unpin,
{
    load_where(connection, format!("{} = ?", T::PARENT.0), trip_id).await
}

/// The rows below other rows of one trip, by the [`comparable`] identifier of what they belong to.
pub async fn load_below<T, P: Row>(connection: &mut MySqlConnection, trip_id: &str) -> sqlx::Result<HashMap<String, Vec<Stored<T>>>>
where
    T: Row + for<'r> FromRow<'r, sqlx::mysql::MySqlRow> + Send + Unpin,
{
    let condition = format!("{} IN (SELECT id FROM {} WHERE {} = ?)", T::PARENT.0, P::TABLE, P::PARENT.0);
    let mut rows: HashMap<_, Vec<_>> = HashMap::new();
    for row in load_where(connection, condition, trip_id).await? {
        rows.entry(comparable(&row.parent_id)).or_default().push(row);
    }
    Ok(rows)
}

async fn load_where<T>(connection: &mut MySqlConnection, condition: String, trip_id: &str) -> sqlx::Result<Vec<Stored<T>>>
where
    T: Row + for<'r> FromRow<'r, sqlx::mysql::MySqlRow> + Send + Unpin,
{
    let (parent, position) = (T::PARENT.0, T::POSITION.0);
    let date = if T::IS_DATED { "created_at, " } else { "" };
    let sql = format!(
        "SELECT id, {parent} AS parent_id, {position} AS position, {date}{} FROM {} WHERE {condition} ORDER BY {position}, id",
        columns::<T>(),
        T::TABLE
    );
    query_as(AssertSqlSafe(sql)).bind(trip_id).fetch_all(connection).await
}

/// The columns between commas. Some of them have names that mean something in SQL.
pub fn columns<T: Row>() -> String {
    T::COLUMNS.iter().map(|column| format!("`{column}`")).collect::<Vec<_>>().join(", ")
}

/// Sets each of the columns to a value that has to be bound.
pub fn assignments<T: Row>() -> String {
    T::COLUMNS
        .iter()
        .map(|column| format!("`{column}` = ?"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub async fn stored_ids<T: Row>(connection: &mut MySqlConnection, parent_id: &str) -> sqlx::Result<Vec<String>> {
    let sql = format!("SELECT id FROM {} WHERE {} = ?", T::TABLE, T::PARENT.0);
    query_scalar(AssertSqlSafe(sql)).bind(parent_id).fetch_all(connection).await
}

pub async fn remove<T: Row>(connection: &mut MySqlConnection, ids: &[String]) -> sqlx::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut query = QueryBuilder::new(format!("DELETE FROM {} WHERE id IN ", T::TABLE));
    push_list(&mut query, ids);
    query.build().execute(connection).await?;
    Ok(())
}

/// Adds values between brackets. There has to be one at least.
pub fn push_list(query: &mut QueryBuilder<MySql>, values: &[String]) {
    query.push("(");
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value.clone());
    }
    query.push(")");
}

/// Adds a row under a new identifier and returns that.
pub async fn insert<T: Row>(connection: &mut MySqlConnection, parent_id: &str, row: &T, position: i32) -> sqlx::Result<String> {
    let id = Uuid::new_v4().to_string();
    let (date, date_value) = if T::IS_DATED { ("created_at, ", "?, ") } else { ("", "") };
    let sql = format!(
        "INSERT INTO {} (id, {}, {}, {date}{}) VALUES (?, ?, ?, {date_value}{})",
        T::TABLE,
        T::PARENT.0,
        T::POSITION.0,
        columns::<T>(),
        vec!["?"; T::COLUMNS.len()].join(", ")
    );
    let mut statement = sqlx::query(AssertSqlSafe(sql)).bind(&id).bind(parent_id).bind(position);
    if T::IS_DATED {
        statement = statement.bind(Timestamp::now());
    }
    row.bind(statement).execute(connection).await?;
    Ok(id)
}

/// Changes a row that is stored. Without a position it stays where it is.
pub async fn update<T: Row>(connection: &mut MySqlConnection, id: &str, row: &T, position: Option<i32>) -> sqlx::Result<()> {
    let moved = position.map_or(String::new(), |_| format!(", {} = ?", T::POSITION.0));
    let sql = format!("UPDATE {} SET {}{moved} WHERE id = ?", T::TABLE, assignments::<T>());
    let mut statement = row.bind(sqlx::query(AssertSqlSafe(sql)));
    if let Some(position) = position {
        statement = statement.bind(position);
    }
    statement.bind(id).execute(connection).await?;
    Ok(())
}

/// The stored rows that were not submitted anymore.
pub fn left_out<T>(stored: &[String], rows: &[Edited<T>]) -> Vec<String> {
    let submitted: HashSet<_> = rows.iter().filter_map(|row| row.id.as_deref()).collect();
    stored.iter().filter(|id| !submitted.contains(id.as_str())).cloned().collect()
}

/// Saves rows in their order: those that are stored change, and all others are added. An identifier that belongs to something else is not
/// used. Returns the identifiers in the same order, so that the next save finds the rows of this one.
pub async fn store<T: Row>(
    connection: &mut MySqlConnection,
    parent_id: &str,
    stored: &[String],
    rows: &[Edited<T>],
) -> sqlx::Result<Vec<String>> {
    let mut ids = Vec::with_capacity(rows.len());
    for (position, Edited { id, row }) in (0..).zip(rows) {
        ids.push(match id.as_ref().filter(|id| stored.contains(id)) {
            Some(id) => {
                update(connection, id, row, Some(position)).await?;
                id.clone()
            }
            None => insert(connection, parent_id, row, position).await?,
        });
    }
    Ok(ids)
}

/// Makes the stored rows match those that were submitted.
pub async fn reconcile<T: Row>(connection: &mut MySqlConnection, parent_id: &str, rows: &[Edited<T>]) -> sqlx::Result<Vec<String>> {
    let stored = stored_ids::<T>(connection, parent_id).await?;
    remove::<T>(connection, &left_out(&stored, rows)).await?;
    store(connection, parent_id, &stored, rows).await
}
