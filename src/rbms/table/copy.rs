//! The copies of the tables of other sites, which are stored exactly as they were downloaded.

use std::io::{self, Read, Write};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use sqlx::{MySqlPool, query, query_as};

use super::{
    Table, TableOrigin, all_levels,
    published::{Header, RemoteTable, read_entries, without_mark},
};
use crate::{error::is_duplicate, time::Timestamp};

/// What changes whenever a copy does. This is small enough to look at with every request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyVersion {
    pub table_id: String,
    pub header_sha256: String,
    pub data_sha256: String,
    pub fetched_at: i64,
    pub checked_at: i64,
}

pub struct StoredCopy {
    pub version: CopyVersion,
    pub header_gz: Vec<u8>,
    pub data_gz: Vec<u8>,
}

pub struct NewCopy<'a> {
    pub source: &'static RemoteTable,
    pub data_url: &'a str,
    pub header_sha256: &'a str,
    pub data_sha256: &'a str,
    pub header_gz: &'a [u8],
    pub data_gz: &'a [u8],
    pub entry_count: usize,
    pub level_count: usize,
    pub outcome: &'static str,
    pub saved_at: Timestamp,
}

pub async fn versions(database: &MySqlPool) -> sqlx::Result<Vec<CopyVersion>> {
    query_as!(
        CopyVersion,
        "SELECT table_id, header_sha256, data_sha256, fetched_at, checked_at FROM rbms_table_snapshot"
    )
    .fetch_all(database)
    .await
}

pub async fn load(database: &MySqlPool, table_id: &str) -> sqlx::Result<Option<StoredCopy>> {
    let row = query!(
        "SELECT table_id, header_sha256, data_sha256, fetched_at, checked_at, header_gz, data_gz
         FROM rbms_table_snapshot WHERE table_id = ?",
        table_id
    );
    Ok(row.fetch_optional(database).await?.map(|row| StoredCopy {
        version: CopyVersion {
            table_id: row.table_id,
            header_sha256: row.header_sha256,
            data_sha256: row.data_sha256,
            fetched_at: row.fetched_at,
            checked_at: row.checked_at,
        },
        header_gz: row.header_gz,
        data_gz: row.data_gz,
    }))
}

/// Stores a copy unless somebody else has stored another one since `previous` was read, and tells whether it did.
pub async fn save(database: &MySqlPool, copy: &NewCopy<'_>, previous: Option<&str>) -> sqlx::Result<bool> {
    let entry_count = i32::try_from(copy.entry_count).unwrap_or(i32::MAX);
    let level_count = i32::try_from(copy.level_count).unwrap_or(i32::MAX);
    let saved_at = copy.saved_at.millis();
    let Some(previous) = previous else {
        let inserted = query!(
            "INSERT INTO rbms_table_snapshot
                 (table_id, header_url, data_url, header_sha256, data_sha256, header_gz, data_gz,
                  entry_count, level_count, fetched_at, checked_at, last_outcome)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            copy.source.id,
            copy.source.header_url,
            copy.data_url,
            copy.header_sha256,
            copy.data_sha256,
            copy.header_gz,
            copy.data_gz,
            entry_count,
            level_count,
            saved_at,
            saved_at,
            copy.outcome
        );
        return match inserted.execute(database).await {
            Ok(_) => Ok(true),
            Err(error) if is_duplicate(&error) => Ok(false),
            Err(error) => Err(error),
        };
    };
    let updated = query!(
        "UPDATE rbms_table_snapshot
         SET header_url = ?, data_url = ?, header_sha256 = ?, data_sha256 = ?, header_gz = ?, data_gz = ?,
             entry_count = ?, level_count = ?, fetched_at = ?, checked_at = ?, last_outcome = ?
         WHERE table_id = ? AND data_sha256 = ?",
        copy.source.header_url,
        copy.data_url,
        copy.header_sha256,
        copy.data_sha256,
        copy.header_gz,
        copy.data_gz,
        entry_count,
        level_count,
        saved_at,
        saved_at,
        copy.outcome,
        copy.source.id,
        previous
    );
    Ok(updated.execute(database).await?.rows_affected() > 0)
}

pub async fn mark_checked(database: &MySqlPool, table_id: &str, checked_at: Timestamp, outcome: &str) -> sqlx::Result<()> {
    query!(
        "UPDATE rbms_table_snapshot SET checked_at = ?, last_outcome = ? WHERE table_id = ?",
        checked_at.millis(),
        outcome,
        table_id
    )
    .execute(database)
    .await?;
    Ok(())
}

pub fn compress(content: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(content)?;
    encoder.finish()
}

pub fn decompress(content: &[u8]) -> io::Result<Vec<u8>> {
    let mut decompressed = Vec::new();
    GzDecoder::new(content).read_to_end(&mut decompressed)?;
    Ok(decompressed)
}

/// Reads a copy, or nothing if the server has never been able to store this one.
pub fn read(source: &'static RemoteTable, stored: &StoredCopy) -> Option<Table> {
    let StoredCopy { version, .. } = stored;
    let header = Header::read(&decompress(&stored.header_gz).ok()?).ok()?;
    let data = decompress(&stored.data_gz).ok()?;
    let entries = read_entries(&data).ok()?;
    let level_order = header.level_order(&entries);
    Some(Table {
        id: source.id.to_owned(),
        name: header.name,
        symbol: header.symbol,
        levels: all_levels(&level_order, &entries),
        entries,
        level_order,
        last_update: Timestamp::from_millis(version.fetched_at)?.utc().date_naive().to_string(),
        course: header.course,
        data: without_mark(&data).to_vec().into(),
        data_sha256: version.data_sha256.clone(),
        origin: Some(TableOrigin {
            source,
            fetched_at: version.fetched_at,
            checked_at: version.checked_at,
        }),
    })
}
