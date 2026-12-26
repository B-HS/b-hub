//! Reads difficulty tables in the form in which their makers publish them.

use std::collections::HashSet;

use serde_json::{Map, Value};
use url::Url;

use super::{TableEntry, refresh::Reason};
use crate::javascript::json;

const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
const MD5_LENGTH: usize = 32;
const SHA256_LENGTH: usize = 64;
const MAX_LEVEL_LENGTH: usize = 32;

/// A table of another site that the server copies once a day.
#[derive(Debug)]
pub struct RemoteTable {
    /// The id that the game has for the same table.
    pub id: &'static str,
    /// What the table calls itself.
    pub name: &'static str,
    pub symbol: &'static str,
    pub source_name: &'static str,
    pub maker: &'static str,
    pub page_url: &'static str,
    pub header_url: &'static str,
    /// The only host that a header may name, so that a changed one cannot send the server anywhere else.
    pub host: &'static str,
    /// How many keys its courses are played with.
    #[allow(dead_code, reason = "bundle S4 registers the courses with this")]
    pub keys: i32,
    /// Where its courses are among those of other tables.
    #[allow(dead_code, reason = "bundle S4 registers the courses with this")]
    pub group_position: i32,
}

pub static REMOTE_TABLES: [RemoteTable; 2] = [
    RemoteTable {
        id: "stella-st",
        name: "Stella",
        symbol: "st",
        source_name: "Stella",
        maker: "stellabms.xyz",
        page_url: "https://stellabms.xyz/st/table.html",
        header_url: "https://stellabms.xyz/st/header.json",
        host: "stellabms.xyz",
        keys: 7,
        group_position: 2,
    },
    RemoteTable {
        id: "stella-sl",
        name: "Satellite",
        symbol: "sl",
        source_name: "Satellite",
        maker: "stellabms.xyz",
        page_url: "https://stellabms.xyz/sl/table.html",
        header_url: "https://stellabms.xyz/sl/header.json",
        host: "stellabms.xyz",
        keys: 7,
        group_position: 3,
    },
];

#[derive(Clone)]
pub struct Header {
    pub name: String,
    pub symbol: String,
    data_url: String,
    level_order: Vec<String>,
    pub course: Option<Value>,
}

impl Header {
    pub fn read(content: &[u8]) -> Result<Self, Reason> {
        let mut content = read_json(content)?;
        let fields = content.as_object_mut().ok_or(Reason::HeaderInvalid)?;
        Self::from_fields(fields).ok_or(Reason::HeaderInvalid)
    }

    fn from_fields(fields: &mut Map<String, Value>) -> Option<Self> {
        let level_order = match fields.get("level_order") {
            Some(levels) => {
                let levels = levels.as_array()?.iter();
                levels.map(|level| level.as_str().map(str::to_owned)).collect::<Option<_>>()?
            }
            None => Vec::new(),
        };
        optional_text(fields, "last_update")?;
        Some(Self {
            name: text(fields, "name").filter(|name| !name.is_empty())?,
            symbol: text(fields, "symbol")?,
            data_url: text(fields, "data_url").filter(|url| !url.is_empty())?,
            level_order,
            course: fields.remove("course").filter(|course| !course.is_null()),
        })
    }

    /// Finds out where the entries are, if this is still the table that the server means to copy.
    pub fn check(&self, source: &RemoteTable) -> Result<Url, Reason> {
        if self.name != source.name {
            return Err(Reason::NameMismatch);
        }
        if self.symbol != source.symbol {
            return Err(Reason::SymbolMismatch);
        }
        let address = Url::parse(source.header_url).and_then(|header| header.join(&self.data_url)).ok();
        address
            .filter(|address| address.scheme() == "https" && address.host_str() == Some(source.host))
            .ok_or(Reason::DataUrlOffSite)
    }

    /// The order of the table, or that of the numbers if all levels are some, or else that of the entries.
    pub fn level_order(&self, entries: &[TableEntry]) -> Vec<String> {
        if !self.level_order.is_empty() {
            return self.level_order.clone();
        }
        let mut levels = super::all_levels(&[], entries);
        if levels.iter().all(|level| level.bytes().all(|byte| byte.is_ascii_digit())) {
            let number = |level: &String| level.parse().unwrap_or(f64::INFINITY);
            levels.sort_by(|left, right| number(left).total_cmp(&number(right)));
        }
        levels
    }
}

/// Reads the charts of a table, or none if a single one is wrong.
pub fn read_entries(content: &[u8]) -> Result<Vec<TableEntry>, Reason> {
    let content = read_json(content)?;
    let entries = content.as_array().ok_or(Reason::EntriesInvalid)?.iter();
    let entries = entries.map(|entry| read_entry(entry.as_object()?));
    entries.collect::<Option<_>>().ok_or(Reason::EntriesInvalid)
}

pub fn refuse_duplicates(entries: &[TableEntry]) -> Result<(), Reason> {
    let mut known = HashSet::new();
    if entries.iter().all(|entry| known.insert(&entry.md5)) {
        Ok(())
    } else {
        Err(Reason::DuplicateMd5)
    }
}

/// What follows the mark that some editors put in front of a file.
pub fn without_mark(content: &[u8]) -> &[u8] {
    content.strip_prefix(BYTE_ORDER_MARK).unwrap_or(content)
}

fn read_json(content: &[u8]) -> Result<Value, Reason> {
    serde_json::from_slice(without_mark(content)).map_err(|_| Reason::NotJson)
}

fn read_entry(fields: &Map<String, Value>) -> Option<TableEntry> {
    let is_hash = |hash: &String, length: usize| hash.len() == length && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    let sha256 = optional_text(fields, "sha256")?;
    let level = match fields.get("level")? {
        Value::String(level) => level.clone(),
        level @ Value::Number(_) => json::to_string(level),
        _ => return None,
    };
    if !(sha256.is_empty() || is_hash(&sha256, SHA256_LENGTH)) || !(1..=MAX_LEVEL_LENGTH).contains(&level.chars().count()) {
        return None;
    }
    Some(TableEntry {
        md5: text(fields, "md5").filter(|md5| is_hash(md5, MD5_LENGTH))?.to_ascii_lowercase(),
        level,
        title: optional_text(fields, "title")?,
        artist: optional_text(fields, "artist")?,
        url: optional_text(fields, "url")?,
        url_diff: optional_text(fields, "url_diff")?,
        name_diff: optional_text(fields, "name_diff")?,
    })
}

fn text(fields: &Map<String, Value>, name: &str) -> Option<String> {
    fields.get(name)?.as_str().map(str::to_owned)
}

/// A text that may be missing but not `null`.
fn optional_text(fields: &Map<String, Value>, name: &str) -> Option<String> {
    if fields.contains_key(name) {
        text(fields, name)
    } else {
        Some(String::new())
    }
}
