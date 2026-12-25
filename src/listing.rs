//! What the lists of the hub have in common: which rows they show, in which order, and how many at a time.

use std::str::FromStr;

use chrono::NaiveDate;
use serde::{Deserialize, Deserializer, de::Error as _};
use sqlx::{Encode, FromRow, MySql, MySqlPool, QueryBuilder, Type, mysql::MySqlRow, types::Json};

use crate::{
    response::Page,
    time::{InvalidTimestamp, Timestamp},
};

/// Lists of records may allow more, because they are read in bulk.
#[allow(dead_code, reason = "the lists of the administration use it")]
pub const MAX_LIMIT: u32 = 100;
const DEFAULT_LIMIT: u32 = 20;

/// The page that requests ask for unless they name one.
#[allow(dead_code, reason = "the lists of the administration use it")]
pub const fn first_page() -> u32 {
    1
}

#[allow(dead_code, reason = "the lists of the administration use it")]
pub const fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

/// Which part of a list to show.
#[derive(Clone, Copy, Debug)]
pub struct Paging {
    pub page: u32,
    pub size: u32,
}

impl Paging {
    #[allow(dead_code, reason = "the lists of the administration use it")]
    pub const fn new(page: u32, limit: u32) -> Self {
        Self { page, size: limit }
    }

    pub fn offset(self) -> u64 {
        u64::from(self.page.saturating_sub(1)) * u64::from(self.size)
    }
}

/// The direction in which a list is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code, reason = "the lists of the administration use it")]
pub enum Order {
    Asc,
    #[default]
    Desc,
}

impl Order {
    /// Sorts by a column. Rows that are equal in it are sorted by their id, so that none moves to another page.
    ///
    /// Columns are only taken from the code, never from a request.
    #[allow(dead_code, reason = "the lists of the administration use it")]
    pub fn by(self, column: &'static str, id: &'static str) -> String {
        let direction = match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        };
        if column == id {
            format!("{id} {direction}")
        } else {
            format!("{column} {direction}, {id} {direction}")
        }
    }
}

/// The end of a range of time. Days include everything that happened on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Until(Timestamp);

impl From<Until> for Timestamp {
    fn from(Until(time): Until) -> Self {
        time
    }
}

impl FromStr for Until {
    type Err = InvalidTimestamp;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let day = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok();
        match day.and_then(|day| day.and_hms_milli_opt(23, 59, 59, 999)) {
            Some(end) => Timestamp::checked(end.and_utc()).map(Self),
            None => text.parse().map(Self),
        }
    }
}

impl<'de> Deserialize<'de> for Until {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

/// The conditions that rows of a list have to meet.
pub struct Conditions<'a> {
    query: &'a mut QueryBuilder<MySql>,
    is_first: bool,
}

impl<'a> Conditions<'a> {
    fn new(query: &'a mut QueryBuilder<MySql>) -> Self {
        Self { query, is_first: true }
    }

    fn begin(&mut self) -> &mut QueryBuilder<MySql> {
        self.query.push(if self.is_first { " WHERE " } else { " AND " });
        self.is_first = false;
        self.query
    }

    pub fn equals<T: for<'q> Encode<'q, MySql> + Type<MySql> + Send + 'static>(&mut self, column: &str, value: Option<T>) {
        if let Some(value) = value {
            self.begin().push(column).push(" = ").push_bind(value);
        }
    }

    pub fn at_least(&mut self, column: &str, value: Option<i64>) {
        if let Some(value) = value {
            self.begin().push(column).push(" >= ").push_bind(value);
        }
    }

    /// Finds a text anywhere in one of the columns. Without a text every row is kept.
    pub fn contains(&mut self, columns: &[&str], text: Option<&str>) {
        self.contains_any(columns, text.as_slice());
    }

    /// Like [`Self::contains`], for a text that can be written in several ways.
    pub fn contains_any(&mut self, columns: &[&str], spellings: &[&str]) {
        let texts = spellings.iter().filter(|text| !text.is_empty());
        let mut places = texts
            .flat_map(|text| columns.iter().map(|column| (*column, containing(text))))
            .peekable();
        if places.peek().is_none() {
            return;
        }
        let query = self.begin().push("(");
        for (index, (column, pattern)) in places.enumerate() {
            if index > 0 {
                query.push(" OR ");
            }
            query.push(column).push(" LIKE ").push_bind(pattern);
        }
        query.push(")");
    }

    /// Finds a value in a column that keeps several of them, separated by commas.
    #[allow(dead_code, reason = "the lists of the administration use it")]
    pub fn in_set(&mut self, column: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.begin()
                .push("FIND_IN_SET(")
                .push_bind(value.to_owned())
                .push(", ")
                .push(column)
                .push(")");
        }
    }

    /// Keeps the rows that have one of some values in a column, or else those that have none of them.
    pub fn among(&mut self, column: &str, values: &[String], is_among: bool) {
        self.begin()
            .push(if is_among { "" } else { "NOT " })
            .push(column)
            .push(" MEMBER OF(")
            .push_bind(Json(values))
            .push(")");
    }

    pub fn between(&mut self, column: &str, since: Option<Timestamp>, until: Option<Timestamp>) {
        if let Some(since) = since {
            self.begin().push(column).push(" >= ").push_bind(since);
        }
        if let Some(until) = until {
            self.begin().push(column).push(" <= ").push_bind(until);
        }
    }

    /// Keeps the posts with a tag.
    pub fn has_tag(&mut self, tag_id: Option<i64>) {
        if let Some(tag_id) = tag_id {
            self.begin()
                .push("EXISTS (SELECT 1 FROM post_tags WHERE post_tags.postId = posts.postId AND post_tags.tagId = ")
                .push_bind(tag_id)
                .push(")");
        }
    }

    /// Adds a condition without values.
    pub fn when(&mut self, applies: bool, condition: &str) {
        if applies {
            self.begin().push(condition);
        }
    }
}

/// Creates a pattern that finds a text as it is written, even when it contains the wildcards of patterns.
fn containing(text: &str) -> String {
    let escaped = text.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_");
    format!("%{escaped}%")
}

/// A list of rows, of which one page is shown.
pub struct Listing<'a> {
    pub columns: &'a str,
    /// The table with everything that is joined to it.
    pub from: &'a str,
    /// The latest rows usually come first.
    pub order: &'a str,
}

impl Listing<'_> {
    /// Fetches one page of rows, and counts all of them at the same time.
    pub async fn fetch<T>(&self, database: &MySqlPool, paging: Paging, filter: impl Fn(&mut Conditions<'_>)) -> sqlx::Result<(Vec<T>, i64)>
    where
        T: for<'r> FromRow<'r, MySqlRow> + Send + Unpin,
    {
        let filtered = |columns: &str| {
            let mut query = QueryBuilder::new("SELECT ");
            query.push(columns).push(" FROM ").push(self.from);
            filter(&mut Conditions::new(&mut query));
            query
        };
        let mut count = filtered("COUNT(*)");
        let mut rows = filtered(self.columns);
        rows.push(" ORDER BY ")
            .push(self.order)
            .push(" LIMIT ")
            .push_bind(paging.size)
            .push(" OFFSET ")
            .push_bind(paging.offset());
        tokio::try_join!(
            rows.build_query_as().fetch_all(database),
            count.build_query_scalar().fetch_one(database)
        )
    }

    /// Fetches one page as endpoints answer with it.
    #[allow(dead_code, reason = "the lists of the administration use it")]
    pub async fn page<T>(&self, database: &MySqlPool, paging: Paging, filter: impl Fn(&mut Conditions<'_>)) -> sqlx::Result<Page<T>>
    where
        T: for<'r> FromRow<'r, MySqlRow> + Send + Unpin,
    {
        let (items, total) = self.fetch(database, paging, filter).await?;
        Ok(Page {
            items,
            page: paging.page,
            limit: paging.size,
            total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql(filter: impl Fn(&mut Conditions<'_>)) -> String {
        let mut query = QueryBuilder::new("");
        filter(&mut Conditions::new(&mut query));
        query.into_sql().as_str().to_owned()
    }

    #[test]
    fn joins_the_conditions_that_apply() {
        let nothing = sql(|rows| {
            rows.equals("a", None::<i32>);
            rows.contains(&["b"], None);
            rows.contains(&["b"], Some(""));
            rows.contains_any(&["b"], &[""]);
            rows.in_set("c", None);
            rows.between("d", None, None);
            rows.when(false, "e");
        });
        assert_eq!(nothing, "");
        let everything = sql(|rows| {
            rows.equals("a", Some(1));
            rows.contains(&["b", "c"], Some("x"));
            rows.in_set("d", Some("admin"));
            rows.among("g", &[], true);
            rows.among("h", &[], false);
            rows.between("e", Some(Timestamp::now()), Some(Timestamp::now()));
            rows.when(true, "f IS NULL");
        });
        assert_eq!(
            everything,
            " WHERE a = ? AND (b LIKE ? OR c LIKE ?) AND FIND_IN_SET(?, d) AND g MEMBER OF(?) AND NOT h MEMBER OF(?) \
             AND e >= ? AND e <= ? AND f IS NULL"
        );
        let spellings = sql(|rows| rows.contains_any(&["a", "b"], &["x", "", "y"]));
        assert_eq!(spellings, " WHERE (a LIKE ? OR b LIKE ? OR a LIKE ? OR b LIKE ?)");
    }

    #[test]
    fn finds_wildcards_as_they_are_written() {
        assert_eq!(containing("100%"), r"%100\%%");
        assert_eq!(containing("a_b"), r"%a\_b%");
        assert_eq!(containing(r"C:\dir"), r"%C:\\dir%");
    }

    #[test]
    fn never_overflows_on_the_last_page() {
        assert_eq!(Paging::new(first_page(), default_limit()).offset(), 0);
        assert_eq!(Paging::new(3, 20).offset(), 40);
        assert_eq!(Paging::new(0, 20).offset(), 0);
        assert_eq!(
            Paging::new(u32::MAX, u32::MAX).offset(),
            u64::from(u32::MAX - 1) * u64::from(u32::MAX)
        );
    }

    #[test]
    fn always_ends_the_order_with_the_id() {
        assert_eq!(Order::Asc.by("name", "id"), "name ASC, id ASC");
        assert_eq!(Order::default().by("id", "id"), "id DESC");
        assert_eq!(serde_json::from_str::<Order>(r#""asc""#).unwrap(), Order::Asc);
        assert!(serde_json::from_str::<Order>(r#""id; DROP TABLE user""#).is_err());
    }

    /// Only reads values that it brings along, so it works with the empty database that queries are checked against.
    #[tokio::test]
    async fn shows_one_page_of_what_was_asked_for() {
        let address = std::env::var("DATABASE_URL").expect("the hub is built with it as well");
        let database = MySqlPool::connect(&address).await.unwrap();
        let find = async |order: Order, paging: Paging, role: Option<&str>, text: Option<&str>| {
            let listing = Listing {
                columns: "id",
                from: "(VALUES ROW(1, 'admin', 'a_b'), ROW(2, 'editor,admin', 'axb'), ROW(3, 'administrator', '100%'), \
                       ROW(4, NULL, 'A_B')) AS people (id, roles, name)",
                order: &order.by("name", "id"),
            };
            let filter = |people: &mut Conditions<'_>| {
                people.in_set("roles", role);
                people.contains(&["name"], text);
            };
            let page: Page<(i64,)> = listing.page(&database, paging, filter).await.unwrap();
            assert_eq!((page.page, page.limit), (paging.page, paging.size));
            let ids: Vec<_> = page.items.iter().map(|(id,)| *id).collect();
            (ids, page.total)
        };
        let all = Paging::new(first_page(), default_limit());
        assert_eq!(find(Order::Asc, all, None, None).await, (vec![3, 1, 4, 2], 4));
        assert_eq!(find(Order::Desc, all, None, None).await, (vec![2, 4, 1, 3], 4));
        assert_eq!(find(Order::Asc, all, Some("admin"), None).await, (vec![1, 2], 2));
        assert_eq!(find(Order::Asc, all, None, Some("a_b")).await, (vec![1, 4], 2));
        assert_eq!(find(Order::Asc, all, None, Some("%")).await, (vec![3], 1));
        assert_eq!(find(Order::Asc, all, Some("admin"), Some("x")).await, (vec![2], 1));
        assert_eq!(find(Order::Asc, Paging::new(2, 3), None, None).await, (vec![2], 4));
        assert_eq!(find(Order::Asc, Paging::new(u32::MAX, MAX_LIMIT), None, None).await, (vec![], 4));
    }

    #[test]
    fn includes_the_whole_last_day() {
        let until = |text: &str| text.parse::<Until>().map(|until| Timestamp::from(until).to_string()).ok();
        for (text, expected) in [
            ("2026-01-02", "2026-01-02T23:59:59.999Z"),
            ("2028-02-29", "2028-02-29T23:59:59.999Z"),
            ("9999-12-31", "9999-12-31T23:59:59.999Z"),
            ("2026-01-02T00:00", "2026-01-02T00:00:00.000Z"),
            ("2026-01-02T03:04:05.678+09:00", "2026-01-01T18:04:05.678Z"),
        ] {
            assert_eq!(until(text).as_deref(), Some(expected), "{text}");
        }
        for text in [
            "",
            "2026-02-30",
            "2026-01",
            "yesterday",
            "-0001-12-31",
            "+10000-01-01",
            "+262142-12-31",
            "2026-12-31T23:59:60Z",
        ] {
            assert_eq!(until(text), None, "{text}");
        }
        assert_eq!(
            serde_json::from_str::<Until>(r#""2026-01-02""#).unwrap(),
            "2026-01-02".parse().unwrap()
        );
    }
}
