//! Difficulty tables: the one that comes with the server, the copies of those of other sites, those that an administrator stores,
//! and the one of the charts that are excluded. Bundle S3 writes this.

use std::sync::Arc;

use super::{
    Rbms,
    error::{RbmsError, Result},
};

/// The table that comes with the server, as its maker publishes it. The answer to `data.json` has the same entries in the same order.
#[allow(dead_code, reason = "bundle S3 reads this")]
pub const INSANE1_HEADER: &str = include_str!("../../assets/rbms/tables/insane1/header.json");
#[allow(dead_code, reason = "bundle S3 reads this")]
pub const INSANE1_DATA: &str = include_str!("../../assets/rbms/tables/insane1/data.json");
#[allow(dead_code, reason = "bundle S3 reads this")]
pub const INSANE1_SOURCE: &str = include_str!("../../assets/rbms/tables/insane1/source.json");

/// A difficulty table. Everything about it is shared, because tables have thousands of entries.
#[derive(Debug)]
pub struct Table {
    pub id: String,
    pub name: String,
    pub symbol: String,
    /// The levels in the order of the table, followed by those that only entries have.
    pub levels: Vec<String>,
    pub entries: Vec<TableEntry>,
}

#[derive(Debug)]
pub struct TableEntry {
    pub md5: String,
    pub level: String,
    pub title: String,
    pub artist: String,
}

/// What a table knows about a chart that nobody has described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartText<'a> {
    pub title: &'a str,
    pub artist: &'a str,
}

/// The copies of the tables, which are only read again after they have changed.
#[derive(Clone, Default)]
pub struct Tables {}

impl Rbms {
    /// All tables that the server shows, in their order.
    #[allow(clippy::unused_async, reason = "bundle S3 reads the database here")]
    pub async fn tables(&self) -> Result<Vec<Arc<Table>>> {
        Err(RbmsError::unwritten())
    }

    /// The table that comes with the server. It needs no database, and the AI only looks at this one.
    #[allow(clippy::unused_self, reason = "bundle S3 keeps the table in here")]
    pub fn bundled_table(&self) -> Result<Arc<Table>> {
        Err(RbmsError::unwritten())
    }

    /// The title and the artist of a chart by its MD5, from the tables that come with the server.
    #[allow(clippy::unused_self, reason = "bundle S3 keeps the table in here")]
    pub fn table_text(&self, _md5: &str) -> Option<ChartText<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use sha2::{Digest, Sha256};

    use super::*;

    #[test]
    fn comes_with_the_table_as_it_was_published() {
        let source: Value = serde_json::from_str(INSANE1_SOURCE).unwrap();
        for (file, name) in [(INSANE1_HEADER, "header_file_sha256"), (INSANE1_DATA, "data_file_sha256")] {
            assert_eq!(hex::encode(Sha256::digest(file)), source["snapshot"][name], "{name}");
        }
        let entries: Vec<Value> = serde_json::from_str(INSANE1_DATA).unwrap();
        assert_eq!(entries.len(), source["snapshot"]["entries"]);
    }
}
