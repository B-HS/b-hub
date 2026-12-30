//! What the pages send to change folders. The original server decides what is accepted.

use garde::Validate;
use serde::{Deserialize, Deserializer};
use unicode_normalization::UnicodeNormalization;

use super::FOLDER_ID_PREFIX;
use crate::{
    extract::Reason,
    javascript::{
        number::deserialize_integer,
        text::{length, trim},
    },
    rbms::{
        chart::ChartHashes,
        check::is_random_id,
        error::{Code, RbmsError, Result},
        score::value::deserialize_objects,
    },
};

/// The number of digits that follow the prefix of an id.
const ID_LENGTH: usize = 30;
const MAX_NAME_LENGTH: usize = 64;
const MAX_DESCRIPTION_LENGTH: usize = 255;
pub const MAX_NOTE_LENGTH: usize = 100;
/// How many charts one request can add.
const MAX_ADDED: usize = 500;
/// How many charts a folder holds.
pub const MAX_ITEMS: usize = 2000;
/// How many folders a player has.
pub const MAX_FOLDERS: usize = 50;

#[derive(Debug, Deserialize, Validate)]
pub struct NewFolder {
    #[serde(deserialize_with = "line")]
    #[garde(custom(check_name))]
    pub name: String,
    #[serde(default, deserialize_with = "line")]
    #[garde(custom(check_line::<MAX_DESCRIPTION_LENGTH>))]
    pub description: String,
}

/// The words of a folder that change. The others stay.
#[derive(Debug, Default, Deserialize, Validate)]
pub struct FolderText {
    #[serde(default, deserialize_with = "optional_line")]
    #[garde(inner(custom(check_name)))]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "optional_line")]
    #[garde(inner(custom(check_line::<MAX_DESCRIPTION_LENGTH>)))]
    pub description: Option<String>,
}

/// All folders of a player in their new order.
#[derive(Debug, Deserialize, Validate)]
pub struct FolderOrder {
    #[garde(length(max = MAX_FOLDERS), inner(custom(check_id)))]
    pub folder_ids: Vec<String>,
}

/// A chart that somebody puts into a folder. What is empty is filled in from what the server knows about the chart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Validate)]
pub struct NewFolderItem {
    #[serde(deserialize_with = "hash")]
    #[garde(custom(check_md5))]
    pub md5: String,
    #[serde(default, deserialize_with = "optional_hash")]
    #[garde(inner(custom(check_sha256)))]
    pub sha256: Option<String>,
    /// Of any length, because it is cut before it is stored.
    #[serde(default)]
    #[garde(skip)]
    pub title: String,
    #[serde(default)]
    #[garde(skip)]
    pub artist: String,
    #[serde(default, deserialize_with = "line")]
    #[garde(custom(check_line::<MAX_NOTE_LENGTH>))]
    pub note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AddedItems {
    #[serde(deserialize_with = "deserialize_objects")]
    #[garde(length(min = 1, max = MAX_ADDED), dive)]
    pub items: Vec<NewFolderItem>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RemovedItems {
    #[serde(deserialize_with = "hashes")]
    #[garde(length(min = 1, max = MAX_ITEMS), inner(custom(check_md5)))]
    pub md5s: Vec<String>,
}

/// Everything that a folder contains from now on.
#[derive(Debug, Default, Deserialize, Validate)]
pub struct FolderContent {
    #[serde(deserialize_with = "deserialize_objects")]
    #[garde(length(max = MAX_ITEMS), dive)]
    pub items: Vec<NewFolderItem>,
    /// When the folder that somebody has changed was stored. Without it, the new content always wins.
    #[serde(default, deserialize_with = "base")]
    #[garde(range(min = 0))]
    pub base_updated_at: Option<i64>,
    #[serde(default, deserialize_with = "optional_line")]
    #[garde(inner(custom(check_name)))]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "optional_line")]
    #[garde(inner(custom(check_line::<MAX_DESCRIPTION_LENGTH>)))]
    pub description: Option<String>,
}

/// Reads a text that is stored in one form, whichever way it was typed.
fn line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text: String = String::deserialize(deserializer)?.nfc().collect();
    Ok(trim(&text).to_owned())
}

/// Reads a text that may be missing, but not `null`.
fn optional_line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    line(deserializer).map(Some)
}

fn hash<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map(|hash| plain_hash(&hash))
}

fn hashes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let hashes = Vec::<String>::deserialize(deserializer)?;
    Ok(hashes.iter().map(|hash| plain_hash(hash)).collect())
}

fn optional_hash<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    hash(deserializer).map(|hash| Some(hash).filter(|hash| !hash.is_empty()))
}

/// Reads a time that may be missing, but not `null`.
fn base<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    deserialize_integer(deserializer).map(Some)
}

/// Writes a hash like everywhere else, whatever case it was copied in.
pub fn plain_hash(hash: &str) -> String {
    trim(hash).to_lowercase()
}

pub fn is_control(char: char) -> bool {
    char.is_ascii_control()
}

fn check_line<const MAX: usize>(text: &str, (): &()) -> garde::Result {
    if length(text) > MAX {
        Err(Reason::TooLong.with_limit(MAX))
    } else if text.contains(is_control) {
        Err(Reason::InvalidFormat.into())
    } else {
        Ok(())
    }
}

fn check_name(name: &str, (): &()) -> garde::Result {
    if name.is_empty() {
        return Err(Reason::TooShort.with_limit(1));
    }
    check_line::<MAX_NAME_LENGTH>(name, &())
}

fn check_md5(md5: &str, (): &()) -> garde::Result {
    ChartHashes::of(md5).md5.map(drop).ok_or_else(|| Reason::InvalidFormat.into())
}

fn check_sha256(sha256: &str, (): &()) -> garde::Result {
    ChartHashes::of(sha256).sha256.map(drop).ok_or_else(|| Reason::InvalidFormat.into())
}

fn check_id(id: &str, (): &()) -> garde::Result {
    if is_folder_id(id) {
        Ok(())
    } else {
        Err(Reason::InvalidFormat.into())
    }
}

/// Whether a folder of a player can have this id.
pub fn is_folder_id(id: &str) -> bool {
    is_random_id(id, FOLDER_ID_PREFIX, ID_LENGTH)
}

impl FolderText {
    /// Refuses a change that changes nothing.
    pub fn check(&self) -> Result<()> {
        if self.name.is_none() && self.description.is_none() {
            return Err(RbmsError::from(Code::ValidationError)
                .with_field("body")
                .with_reason(<&str>::from(Reason::Required)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("rbms.folderNameLength", MAX_NAME_LENGTH);
        assert_agreed("rbms.folderDescriptionLength", MAX_DESCRIPTION_LENGTH);
        assert_agreed("rbms.folderNoteLength", MAX_NOTE_LENGTH);
    }
}
