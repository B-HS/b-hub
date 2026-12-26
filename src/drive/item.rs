//! Changes to several files and folders at once. What cannot be changed does not keep the others from it.

use std::{
    collections::{HashMap, HashSet},
    fmt::Debug,
    hash::Hash,
};

use futures_util::{StreamExt, stream};
use garde::Validate;
use serde::{Deserialize, Serialize};

use super::{
    Drive,
    folder::{CONCURRENT_FILES, Deleted, FolderChanges, check_place, folder_tree},
};
use crate::{
    error::{AppError, Result},
    extract::{Patch, Reason},
};

const MAX_ITEMS: usize = 100;

/// Files and folders, of which there may be a hundred together.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Selection {
    #[serde(default)]
    #[garde(custom(is_limited_with(self.folder_ids.len())))]
    asset_ids: Vec<i32>,
    #[serde(default)]
    folder_ids: Vec<String>,
}

/// Where a selection moves to.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct Target {
    /// The top when this is `null`. Leaving it out is a mistake, which must not move anything there.
    #[serde(deserialize_with = "Option::deserialize")]
    target_folder_id: Option<String>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct VisibilityChange {
    #[garde(length(min = 1, max = MAX_ITEMS))]
    asset_ids: Vec<i32>,
    is_public: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "lowercase")]
enum Item {
    Asset(i32),
    Folder(String),
}

#[derive(Debug, Serialize)]
struct FailedItem {
    #[serde(flatten)]
    item: Item,
    code: &'static str,
}

/// What became of every item.
#[derive(Debug, Default, Serialize)]
pub struct Outcome {
    done: Vec<Item>,
    failed: Vec<FailedItem>,
}

impl Outcome {
    fn add(&mut self, item: Item, result: Result<()>) {
        let failure = failure(&item, result);
        self.record(item, failure);
    }

    fn record(&mut self, item: Item, failure: Option<&'static str>) {
        match failure {
            None => self.done.push(item),
            Some(code) => self.failed.push(FailedItem { item, code }),
        }
    }
}

/// Finds the code by which clients are told of a failure. Those that are not their fault are logged.
fn failure(items: &impl Debug, result: Result<()>) -> Option<&'static str> {
    let error = result.err()?;
    if let AppError::InternalError(source) = &error {
        tracing::error!(
            error = source.as_ref() as &dyn std::error::Error,
            ?items,
            "items could not be changed"
        );
    }
    Some(error.code())
}

fn is_limited_with(others: usize) -> impl FnOnce(&[i32], &()) -> garde::Result {
    move |ids, ()| match ids.len() + others {
        0 => Err(Reason::TooShort.with_limit(1)),
        count if count > MAX_ITEMS => Err(Reason::TooLong.with_limit(MAX_ITEMS)),
        _ => Ok(()),
    }
}

/// Leaves out what was named before.
fn distinct<T: Clone + Eq + Hash>(ids: Vec<T>) -> Vec<T> {
    let mut known = HashSet::new();
    ids.into_iter().filter(|id| known.insert(id.clone())).collect()
}

impl Drive {
    pub async fn delete_items(&self, user_id: String, selection: Selection) -> Outcome {
        let drive = self.clone();
        let deletion = async move {
            let mut outcome = Outcome::default();
            // Folders take along what is in them, which may have been selected as well.
            let mut gone = Deleted::default();
            for id in distinct(selection.folder_ids) {
                let result = if gone.folder_ids.contains(&id) {
                    Ok(())
                } else {
                    drive.delete_folder_into(&mut gone, &id, &user_id).await
                };
                outcome.add(Item::Folder(id), result);
            }
            let (gone, drive, user_id) = (&gone, &drive, &user_id);
            let mut deletions = stream::iter(distinct(selection.asset_ids))
                .map(async |id| {
                    if gone.asset_ids.contains(&id) {
                        return (id, Ok(()));
                    }
                    (id, drive.delete_asset(id, user_id).await)
                })
                .buffered(CONCURRENT_FILES);
            while let Some((id, result)) = deletions.next().await {
                outcome.add(Item::Asset(id), result);
            }
            outcome
        };
        self.background.complete("deletion of files", deletion).await
    }

    /// Moves everything into one folder. Nothing moves when there is no such folder.
    pub async fn move_items(&self, user_id: &str, selection: Selection, target: Target) -> Result<Outcome> {
        let target_id = check_place(&self.database, target.target_folder_id.as_deref(), user_id).await?;
        let (folder_ids, asset_ids) = (distinct(selection.folder_ids), distinct(selection.asset_ids));
        let tree = folder_tree(&self.database, user_id).await?;
        let homes = self.homes(&asset_ids, user_id).await?;
        // What is in another selected folder stays there and moves along with it, so it is the outermost one that counts.
        let outermost = |id| tree.way_up(id).filter(|id| folder_ids.iter().any(|selected| selected == id)).last();

        let mut failures = HashMap::new();
        // One after the other, so that the second of two folders with the same name notices the first.
        for id in &folder_ids {
            if outermost(id).is_none_or(|outermost| outermost == id) {
                let changes = FolderChanges {
                    name: None,
                    parent_id: target_id.clone().map_or(Patch::Clear, Patch::Set),
                };
                let result = self.change_folder(id, user_id, changes).await.map(drop);
                failures.insert(id.as_str(), failure(id, result));
            }
        }
        // Folders that once ended up in each other have no outermost one.
        let circular = AppError::DriveFolderCircularRef.code();
        let failure_with = |id| failures.get(id).copied().unwrap_or(Some(circular));

        let taken_along = |id| homes.get(&id)?.as_deref().and_then(outermost);
        let single_ids: Vec<i32> = homes.keys().copied().filter(|id| taken_along(*id).is_none()).collect();
        let moved = self.move_assets(&single_ids, user_id, target_id.as_deref()).await;
        let single_failure = failure(&single_ids, moved);

        let mut outcome = Outcome::default();
        for id in asset_ids {
            let failure = match taken_along(id) {
                Some(folder_id) => failure_with(folder_id),
                None if homes.contains_key(&id) => single_failure,
                None => Some(AppError::DriveAssetNotFound.code()),
            };
            outcome.record(Item::Asset(id), failure);
        }
        for id in &folder_ids {
            outcome.record(Item::Folder(id.clone()), failure_with(outermost(id).unwrap_or(id)));
        }
        Ok(outcome)
    }

    /// Goes on when the client disconnects, because nobody would know then which files are still open.
    pub async fn change_visibility_of_items(&self, user_id: String, change: VisibilityChange) -> Outcome {
        let drive = self.clone();
        let change = async move {
            let deadline = Self::visibility_deadline();
            let (drive, user_id) = (&drive, &user_id);
            let mut changes = stream::iter(distinct(change.asset_ids))
                .map(async |id| (id, drive.change_visibility(id, user_id, change.is_public, deadline).await))
                .buffered(CONCURRENT_FILES);
            let mut outcome = Outcome::default();
            while let Some((id, result)) = changes.next().await {
                outcome.add(Item::Asset(id), result);
            }
            outcome
        };
        self.background.complete("visibility of files", change).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn counts_files_and_folders_together() {
        let select = |assets: i32, folders: usize| Selection {
            asset_ids: (0..assets).collect(),
            folder_ids: vec![String::new(); folders],
        };
        for (assets, folders, expected) in [
            (0, 0, false),
            (1, 0, true),
            (0, 1, true),
            (99, 1, true),
            (100, 1, false),
            (0, 101, false),
        ] {
            assert_eq!(select(assets, folders).validate().is_ok(), expected, "{assets} {folders}");
        }
    }

    #[test]
    fn requires_to_name_the_top() {
        let read = |target| serde_json::from_value::<Target>(target).map(|target| target.target_folder_id);
        assert_eq!(read(json!({ "targetFolderId": null })).unwrap(), None);
        assert_eq!(read(json!({ "targetFolderId": "a" })).unwrap().as_deref(), Some("a"));
        assert!(read(json!({})).is_err());
    }

    #[test]
    fn tells_what_became_of_every_item() {
        let mut outcome = Outcome::default();
        outcome.add(Item::Asset(1), Ok(()));
        outcome.add(Item::Folder("a".to_owned()), Err(AppError::DriveFolderNotFound));
        assert_eq!(
            serde_json::to_value(outcome).unwrap(),
            json!({
                "done": [{ "kind": "asset", "id": 1 }],
                "failed": [{ "kind": "folder", "id": "a", "code": "DRIVE_FOLDER_NOT_FOUND" }],
            })
        );
        assert_eq!(distinct(vec![2, 1, 2, 1]), [2, 1]);
    }
}
