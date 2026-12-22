use sqlx::{Encode, FromRow, MySql, MySqlPool, QueryBuilder, Type, mysql::MySqlRow};

use super::filters::Paging;
use crate::time::Timestamp;

/// The conditions that rows of a list have to meet.
pub struct Conditions<'a> {
    query: &'a mut QueryBuilder<MySql>,
    is_first: bool,
}

impl Conditions<'_> {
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

    /// Finds a text anywhere in one of the columns.
    pub fn contains(&mut self, columns: &[&str], text: Option<&str>) {
        let Some(text) = text else {
            return;
        };
        let escaped = text.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_");
        let query = self.begin().push("(");
        for (index, column) in columns.iter().enumerate() {
            if index > 0 {
                query.push(" OR ");
            }
            query.push(*column).push(" LIKE ").push_bind(format!("%{escaped}%"));
        }
        query.push(")");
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
            filter(&mut Conditions {
                query: &mut query,
                is_first: true,
            });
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
}
