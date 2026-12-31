use std::{collections::HashMap, iter::successors};

use futures_util::{StreamExt, stream};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, MySqlExecutor, QueryBuilder};
use uuid::Uuid;

use super::{Drive, push_list, status::LISTED};
use crate::{
    error::{AppError, Result},
    extract::{Patch, Reason},
    time::Timestamp,
};

/// How many files are deleted or moved between stores at the same time.
pub(super) const CONCURRENT_FILES: usize = 8;
const MAX_NAME_CHARS: usize = 255;

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub user_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A folder with what is directly in it. Clients add up the folders below on their own.
#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderContent {
    #[serde(flatten)]
    #[sqlx(flatten)]
    folder: Folder,
    asset_count: i64,
    size_bytes: i64,
}

#[derive(Clone, Serialize)]
pub struct Ancestor {
    id: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderDetail {
    id: String,
    name: String,
    parent_id: Option<String>,
    /// The folders on the way from the top, ending with this one.
    breadcrumb: Vec<Ancestor>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewFolder {
    #[garde(custom(is_name))]
    name: String,
    parent_id: Option<String>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FolderChanges {
    #[garde(inner(custom(is_name)))]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) parent_id: Patch<String>,
}

/// What went away together with folders, including the folders themselves.
#[derive(Default)]
pub(super) struct Deleted {
    pub folder_ids: Vec<String>,
    pub asset_ids: Vec<i32>,
}

/// Which folder every folder of a user is in.
pub(super) struct FolderTree(HashMap<String, Option<String>>);

impl FolderTree {
    /// The way from a folder to the top, beginning with the folder itself.
    pub fn way_up<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        let way = successors(Some(id), |id| self.0.get(*id)?.as_deref());
        // Folders that once ended up in each other lead around in a circle.
        way.take(self.0.len())
    }

    fn contains(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    /// Whether a folder is another one or somewhere below it.
    fn is_within(&self, id: &str, root: &str) -> bool {
        self.contains(id) && self.way_up(id).any(|folder| folder == root)
    }
}

/// Spaces around a name are not kept, so they do not count.
fn is_name(name: &str, (): &()) -> garde::Result {
    match name.trim() {
        "" => Err(Reason::Required.into()),
        ".." => Err(Reason::InvalidValue.into()),
        name if name.chars().count() > MAX_NAME_CHARS => Err(Reason::TooLong.with_limit(MAX_NAME_CHARS)),
        _ => Ok(()),
    }
}

impl Drive {
    pub async fn folders(&self, user_id: &str, parent_id: Option<&str>) -> Result<Vec<Folder>> {
        let folders = sqlx::query_as!(
            Folder,
            "SELECT * FROM drive_folders WHERE user_id = ? AND parent_id <=> ? ORDER BY name",
            user_id,
            parent_id
        );
        let check = check_place(&self.database, parent_id, user_id);
        let (folders, _) = tokio::try_join!(async { Ok(folders.fetch_all(&self.database).await?) }, check)?;
        Ok(folders)
    }

    /// Lists every folder of a user. The files in them are those that lists show.
    pub async fn all_folders(&self, user_id: &str) -> Result<Vec<FolderContent>> {
        let mut query = QueryBuilder::new(
            "SELECT drive_folders.*, COALESCE(content.asset_count, 0) AS asset_count, COALESCE(content.size_bytes, 0) AS size_bytes \
             FROM drive_folders LEFT JOIN (SELECT folder_id, COUNT(*) AS asset_count, CAST(SUM(size_bytes) AS SIGNED) AS size_bytes \
             FROM cloud_assets WHERE user_id = ",
        );
        query
            .push_bind(user_id)
            .push(" AND ")
            .push(LISTED)
            .push(" GROUP BY folder_id) AS content ON content.folder_id = drive_folders.id WHERE drive_folders.user_id = ")
            .push_bind(user_id)
            .push(" ORDER BY drive_folders.name, drive_folders.id");
        Ok(query.build_query_as().fetch_all(&self.database).await?)
    }

    pub async fn folder(&self, id: &str, user_id: &str) -> Result<FolderDetail> {
        let folder = sqlx::query!(
            "SELECT id, name, parent_id, created_at, updated_at FROM drive_folders WHERE id = ? AND user_id = ?",
            id,
            user_id
        );
        let (folder, mut paths) = tokio::try_join!(folder.fetch_optional(&self.database), self.folder_paths([id]))?;
        let folder = folder.ok_or(AppError::DriveFolderNotFound)?;
        Ok(FolderDetail {
            breadcrumb: paths.remove(&folder.id).unwrap_or_default(),
            id: folder.id,
            name: folder.name,
            parent_id: folder.parent_id,
            created_at: folder.created_at,
            updated_at: folder.updated_at,
        })
    }

    pub async fn create_folder(&self, user_id: String, NewFolder { name, parent_id }: NewFolder) -> Result<Folder> {
        let mut transaction = self.begin_change(&user_id).await?;
        let parent_id = check_place(&mut *transaction, parent_id.as_deref(), &user_id).await?;
        let folder = new_folder(user_id, parent_id, name.trim());
        check_name(&mut *transaction, &folder).await?;
        insert_folder(&mut *transaction, &folder).await?;
        transaction.commit().await?;
        Ok(folder)
    }

    /// Finds the folder that the hub has made for a user before, wherever it is and whatever it is called now. Without one, the folder
    /// at the top with this name takes its place, and is made if there is none. Returns its id.
    pub async fn own_folder(&self, user_id: &str, id: Option<&str>, name: &str) -> Result<String> {
        let mut transaction = self.begin_change(user_id).await?;
        let found = sqlx::query_scalar!(
            "SELECT id FROM drive_folders WHERE user_id = ? AND (id = ? OR (parent_id IS NULL AND name = ?)) ORDER BY id <=> ? DESC LIMIT 1",
            user_id,
            id,
            name,
            id
        );
        if let Some(id) = found.fetch_optional(&mut *transaction).await? {
            return Ok(id);
        }
        let folder = new_folder(user_id.to_owned(), None, name);
        insert_folder(&mut *transaction, &folder).await?;
        transaction.commit().await?;
        Ok(folder.id)
    }

    /// Renames or moves a folder. It cannot be moved into itself or anything below it.
    pub async fn change_folder(&self, id: &str, user_id: &str, changes: FolderChanges) -> Result<Folder> {
        let mut transaction = self.begin_change(user_id).await?;
        let folder = sqlx::query_as!(Folder, "SELECT * FROM drive_folders WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(AppError::DriveFolderNotFound)?;
        let mut parent_id = changes.parent_id;
        if let Patch::Set(new_parent_id) = &mut parent_id {
            *new_parent_id = check_folder(&mut *transaction, new_parent_id, user_id).await?;
            let tree = folder_tree(&mut *transaction, user_id).await?;
            if tree.way_up(new_parent_id).any(|ancestor| ancestor == folder.id) {
                return Err(AppError::DriveFolderCircularRef);
            }
        }
        let folder = Folder {
            name: changes.name.map_or(folder.name, |name| name.trim().to_owned()),
            parent_id: parent_id.or_keep(folder.parent_id),
            updated_at: Timestamp::now(),
            ..folder
        };
        check_name(&mut *transaction, &folder).await?;
        sqlx::query!(
            "UPDATE drive_folders SET name = ?, parent_id = ?, updated_at = ? WHERE id = ?",
            folder.name,
            folder.parent_id,
            folder.updated_at,
            folder.id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(folder)
    }

    /// Deletes a folder with everything in it.
    pub async fn delete_folder(&self, id: &str, user_id: &str) -> Result<()> {
        self.delete_folder_into(&mut Deleted::default(), id, user_id).await
    }

    /// Like [`Self::delete_folder`], but also collects what is gone. A folder stays when something in it could not be deleted, but
    /// the rest of what was in it is gone then. Deleting many files takes a while, and what is moved away until its turn stays.
    pub(super) async fn delete_folder_into(&self, gone: &mut Deleted, id: &str, user_id: &str) -> Result<()> {
        let root = check_folder(&self.database, id, user_id).await?;
        let tree = folder_tree(&self.database, user_id).await?;
        let folder_ids: Vec<String> = tree.0.keys().filter(|id| tree.is_within(id, &root)).cloned().collect();
        if folder_ids.is_empty() {
            return Err(AppError::DriveFolderNotFound);
        }

        let mut query = QueryBuilder::new("SELECT id FROM cloud_assets WHERE folder_id IN ");
        push_list(&mut query, &folder_ids);
        let asset_ids: Vec<i32> = query.build_query_scalar().fetch_all(&self.database).await?;
        let mut deletions = stream::iter(asset_ids)
            .map(async |id| (id, self.delete_asset_within(&root, id, user_id).await))
            .buffer_unordered(CONCURRENT_FILES);
        let mut failure = None;
        while let Some((id, deleted)) = deletions.next().await {
            match deleted {
                Ok(true) | Err(AppError::DriveAssetNotFound) => gone.asset_ids.push(id),
                Ok(false) => {}
                Err(error) => failure = Some(error),
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }

        let mut transaction = self.begin_change(user_id).await?;
        let tree = folder_tree(&mut *transaction, user_id).await?;
        let is_moved_away = |id: &String| tree.contains(id) && !tree.is_within(id, &root);
        let folder_ids: Vec<String> = folder_ids.into_iter().filter(|id| !is_moved_away(id)).collect();
        // What was moved here in the meantime was not to be deleted. It goes to the top, where its owner finds it.
        for (change, column) in [
            ("DELETE FROM drive_folders", "id"),
            ("UPDATE drive_folders SET parent_id = NULL", "parent_id"),
            ("UPDATE cloud_assets SET folder_id = NULL", "folder_id"),
        ] {
            let mut query = QueryBuilder::new(change);
            query.push(" WHERE user_id = ").push_bind(user_id);
            query.push(" AND ").push(column).push(" IN ");
            push_list(&mut query, &folder_ids);
            query.build().execute(&mut *transaction).await?;
        }
        transaction.commit().await?;
        gone.folder_ids.extend(folder_ids);
        Ok(())
    }

    /// Deletes a file that is in a folder or somewhere below it. Returns `false` when it is not there any more.
    async fn delete_asset_within(&self, root: &str, id: i32, user_id: &str) -> Result<bool> {
        let file = self.stored_file(id, user_id).await?;
        let is_within = sqlx::query_scalar!(
            r#"
            WITH RECURSIVE way AS (
                SELECT folder.id, folder.parent_id
                FROM cloud_assets AS file JOIN drive_folders AS folder ON folder.id = file.folder_id
                WHERE file.id = ?
                UNION
                SELECT parent.id, parent.parent_id FROM drive_folders AS parent JOIN way ON parent.id = way.parent_id
            )
            SELECT EXISTS (SELECT 1 FROM way WHERE id = ?) AS "is_within: bool"
            "#,
            id,
            root
        )
        .fetch_one(&self.database)
        .await?;
        if is_within {
            self.delete_file(file).await?;
        }
        Ok(is_within)
    }

    /// Finds the way from the top to each folder, ending with the folder itself.
    pub(super) async fn folder_paths<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> sqlx::Result<HashMap<String, Vec<Ancestor>>> {
        let mut query = QueryBuilder::new(
            "WITH RECURSIVE path (folder_id, id, name, parent_id, depth) AS (\
             SELECT id, id, name, parent_id, 0 FROM drive_folders WHERE id IN (",
        );
        let mut paths: HashMap<_, Vec<_>> = HashMap::new();
        let mut list = query.separated(", ");
        for id in ids {
            if paths.insert(id.to_owned(), Vec::new()).is_none() {
                list.push_bind(id.to_owned());
            }
        }
        if paths.is_empty() {
            return Ok(paths);
        }
        query.push(
            ") UNION ALL \
             SELECT path.folder_id, parent.id, parent.name, parent.parent_id, path.depth + 1 \
             FROM drive_folders AS parent JOIN path ON parent.id = path.parent_id WHERE path.depth < 49) \
             SELECT folder_id, id, name FROM path ORDER BY depth DESC",
        );
        let rows: Vec<(String, String, String)> = query.build_query_as().fetch_all(&self.database).await?;
        for (folder_id, id, name) in rows {
            paths.entry(folder_id).or_default().push(Ancestor { id, name });
        }
        Ok(paths)
    }
}

fn new_folder(user_id: String, parent_id: Option<String>, name: &str) -> Folder {
    let now = Timestamp::now();
    Folder {
        id: Uuid::new_v4().to_string(),
        user_id,
        parent_id,
        name: name.to_owned(),
        created_at: now,
        updated_at: now,
    }
}

async fn insert_folder(executor: impl MySqlExecutor<'_>, folder: &Folder) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO drive_folders (id, user_id, parent_id, name, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
        folder.id,
        folder.user_id,
        folder.parent_id,
        folder.name,
        folder.created_at,
        folder.updated_at
    )
    .execute(executor)
    .await
    .map(drop)
}

/// Makes sure that a folder exists and belongs to the user. Returns its id as it is stored, because the database also finds folders by
/// ids in other letters.
pub(super) async fn check_folder(executor: impl MySqlExecutor<'_>, id: &str, user_id: &str) -> Result<String> {
    sqlx::query_scalar!("SELECT id FROM drive_folders WHERE id = ? AND user_id = ?", id, user_id)
        .fetch_optional(executor)
        .await?
        .ok_or(AppError::DriveFolderNotFound)
}

/// Like [`check_folder`], for what can be at the top as well.
pub(super) async fn check_place(executor: impl MySqlExecutor<'_>, folder_id: Option<&str>, user_id: &str) -> Result<Option<String>> {
    match folder_id {
        Some(id) => check_folder(executor, id, user_id).await.map(Some),
        None => Ok(None),
    }
}

/// Makes sure that no other folder in the same place has the name.
async fn check_name(executor: impl MySqlExecutor<'_>, folder: &Folder) -> Result<()> {
    let duplicate = sqlx::query_scalar!(
        "SELECT id FROM drive_folders WHERE user_id = ? AND parent_id <=> ? AND name = ? AND id != ? LIMIT 1",
        folder.user_id,
        folder.parent_id,
        folder.name,
        folder.id
    )
    .fetch_optional(executor)
    .await?;
    if duplicate.is_some() {
        return Err(AppError::DriveFolderNameDuplicate);
    }
    Ok(())
}

pub(super) async fn folder_tree(executor: impl MySqlExecutor<'_>, user_id: &str) -> sqlx::Result<FolderTree> {
    let folders = sqlx::query!(
        r#"
        SELECT folder.id, parent.id AS "parent_id?"
        FROM drive_folders AS folder
        LEFT JOIN drive_folders AS parent ON parent.id = folder.parent_id
        WHERE folder.user_id = ?
        "#,
        user_id
    )
    .fetch_all(executor)
    .await?;
    Ok(FolderTree(
        folders.into_iter().map(|folder| (folder.id, folder.parent_id)).collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_way_to_the_top() {
        let tree = |folders: &[(&str, Option<&str>)]| {
            let folders = folders
                .iter()
                .map(|(id, parent_id)| ((*id).to_owned(), parent_id.map(str::to_owned)));
            FolderTree(folders.collect())
        };
        let way = |tree: &FolderTree, id| tree.way_up(id).map(str::to_owned).collect::<Vec<_>>();
        let folders = tree(&[("a", None), ("b", Some("a")), ("c", Some("b")), ("d", None)]);
        assert_eq!(way(&folders, "c"), ["c", "b", "a"]);
        assert_eq!(way(&folders, "a"), ["a"]);
        for (id, root, expected) in [
            ("c", "a", true),
            ("a", "a", true),
            ("a", "c", false),
            ("d", "a", false),
            ("e", "e", false),
        ] {
            assert_eq!(folders.is_within(id, root), expected, "{id} {root}");
        }
        let circle = tree(&[("a", Some("b")), ("b", Some("a"))]);
        assert_eq!(way(&circle, "a"), ["a", "b"]);
    }

    #[test]
    fn refuses_names_that_say_nothing() {
        for name in ["", " ", "\t\n", "\u{3000}", "..", " .. "] {
            assert!(is_name(name, &()).is_err(), "{name:?}");
        }
        for name in ["문서", " 문서 ", ".", "...", "a..b"] {
            assert!(is_name(name, &()).is_ok(), "{name:?}");
        }
        let longest = "가".repeat(MAX_NAME_CHARS);
        assert!(is_name(&format!(" {longest} "), &()).is_ok());
        assert!(is_name(&format!("{longest}가"), &()).is_err());
    }
}
