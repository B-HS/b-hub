use futures_util::{StreamExt, stream};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;
use uuid::Uuid;

use super::{Drive, tiers::Tiers};
use crate::{
    error::{AppError, Result},
    extract::Patch,
    time::Timestamp,
};

const CONCURRENT_DELETIONS: usize = 8;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub user_id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Serialize)]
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
    #[garde(length(chars, min = 1, max = 255))]
    name: String,
    parent_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedFolder {
    id: String,
    user_id: String,
    parent_id: Option<String>,
    name: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct FolderChanges {
    #[garde(inner(length(chars, min = 1, max = 255)))]
    name: Option<String>,
    #[serde(default)]
    parent_id: Patch<String>,
}

impl Drive {
    pub async fn folders(&self, user_id: &str, parent_id: Option<&str>) -> Result<Vec<Folder>> {
        let folders = sqlx::query_as!(
            Folder,
            "SELECT * FROM drive_folders WHERE user_id = ? AND parent_id <=> ? ORDER BY name",
            user_id,
            parent_id
        );
        let check = async {
            match parent_id {
                Some(parent_id) => self.check_folder(parent_id, user_id).await,
                None => Ok(()),
            }
        };
        let (folders, ()) = tokio::try_join!(async { Ok(folders.fetch_all(&self.database).await?) }, check)?;
        Ok(folders)
    }

    pub async fn folder(&self, id: &str, user_id: &str) -> Result<FolderDetail> {
        let folder = sqlx::query!(
            "SELECT id, name, parent_id, created_at, updated_at FROM drive_folders WHERE id = ? AND user_id = ?",
            id,
            user_id
        );
        let (folder, breadcrumb) = tokio::try_join!(folder.fetch_optional(&self.database), self.breadcrumb(id))?;
        let folder = folder.ok_or(AppError::DriveFolderNotFound)?;
        Ok(FolderDetail {
            id: folder.id,
            name: folder.name,
            parent_id: folder.parent_id,
            breadcrumb,
            created_at: folder.created_at,
            updated_at: folder.updated_at,
        })
    }

    pub async fn create_folder(&self, user_id: String, NewFolder { name, parent_id }: NewFolder) -> Result<CreatedFolder> {
        if let Some(parent_id) = &parent_id {
            self.check_folder(parent_id, &user_id).await?;
        }
        let id = Uuid::new_v4().to_string();
        self.check_folder_name(&id, &user_id, &name, parent_id.as_deref()).await?;
        sqlx::query!(
            "INSERT INTO drive_folders (id, user_id, parent_id, name) VALUES (?, ?, ?, ?)",
            id,
            user_id,
            parent_id,
            name
        )
        .execute(&self.database)
        .await?;
        Ok(CreatedFolder {
            id,
            user_id,
            parent_id,
            name,
        })
    }

    /// Renames or moves a folder. It cannot be moved into itself or anything below it.
    pub async fn change_folder(&self, id: &str, user_id: &str, changes: FolderChanges) -> Result<()> {
        let folder = sqlx::query!(
            "SELECT name, parent_id FROM drive_folders WHERE id = ? AND user_id = ?",
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::DriveFolderNotFound)?;
        if let Patch::Set(parent_id) = &changes.parent_id {
            if parent_id == id {
                return Err(AppError::DriveFolderCircularRef);
            }
            let (check, path) = tokio::join!(self.check_folder(parent_id, user_id), self.breadcrumb(parent_id));
            check?;
            if path?.iter().any(|ancestor| ancestor.id == id) {
                return Err(AppError::DriveFolderCircularRef);
            }
        }
        let name = changes.name.unwrap_or(folder.name);
        let parent_id = changes.parent_id.or_keep(folder.parent_id);
        self.check_folder_name(id, user_id, &name, parent_id.as_deref()).await?;
        sqlx::query!(
            "UPDATE drive_folders SET name = ?, parent_id = ?, updated_at = ? WHERE id = ?",
            name,
            parent_id,
            Timestamp::now(),
            id
        )
        .execute(&self.database)
        .await?;
        Ok(())
    }

    /// Deletes a folder with everything in it.
    pub async fn delete_folder(&self, id: &str, user_id: &str) -> Result<()> {
        let folder_ids = sqlx::query_scalar!(
            r#"
            WITH RECURSIVE tree AS (
                SELECT id FROM drive_folders WHERE id = ? AND user_id = ?
                UNION
                SELECT child.id FROM drive_folders AS child JOIN tree ON child.parent_id = tree.id AND child.user_id = ?
            )
            SELECT id AS "id!" FROM tree
            "#,
            id,
            user_id,
            user_id
        )
        .fetch_all(&self.database)
        .await?;
        if folder_ids.is_empty() {
            return Err(AppError::DriveFolderNotFound);
        }

        let mut query = QueryBuilder::new("SELECT id, s3_key, storage_tiers, gdrive_file_id FROM cloud_assets WHERE folder_id IN (");
        let mut list = query.separated(", ");
        for folder_id in &folder_ids {
            list.push_bind(folder_id);
        }
        query.push(")");
        let assets: Vec<(i32, String, String, Option<String>)> = query.build_query_as().fetch_all(&self.database).await?;
        stream::iter(&assets)
            .for_each_concurrent(CONCURRENT_DELETIONS, |(_, s3_key, tiers, google_drive_id)| {
                self.delete_stored(s3_key, Tiers::parse(tiers), google_drive_id.as_deref())
            })
            .await;

        let mut transaction = self.database.begin().await?;
        if !assets.is_empty() {
            let mut query = QueryBuilder::new("DELETE FROM cloud_assets WHERE id IN (");
            let mut list = query.separated(", ");
            for (asset_id, ..) in &assets {
                list.push_bind(asset_id);
            }
            query.push(")").build().execute(&mut *transaction).await?;
        }
        let mut query = QueryBuilder::new("DELETE FROM drive_folders WHERE id IN (");
        let mut list = query.separated(", ");
        for folder_id in &folder_ids {
            list.push_bind(folder_id);
        }
        query.push(")").build().execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Makes sure that a folder exists and belongs to the user.
    pub(super) async fn check_folder(&self, id: &str, user_id: &str) -> Result<()> {
        sqlx::query_scalar!("SELECT id FROM drive_folders WHERE id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .map(drop)
            .ok_or(AppError::DriveFolderNotFound)
    }

    /// Makes sure that no other folder in the same place has the name.
    async fn check_folder_name(&self, id: &str, user_id: &str, name: &str, parent_id: Option<&str>) -> Result<()> {
        let duplicate = sqlx::query_scalar!(
            "SELECT id FROM drive_folders WHERE user_id = ? AND parent_id <=> ? AND name = ? AND id != ? LIMIT 1",
            user_id,
            parent_id,
            name,
            id
        )
        .fetch_optional(&self.database)
        .await?;
        if duplicate.is_some() {
            return Err(AppError::DriveFolderNameDuplicate);
        }
        Ok(())
    }

    async fn breadcrumb(&self, id: &str) -> sqlx::Result<Vec<Ancestor>> {
        sqlx::query_as!(
            Ancestor,
            r#"
            WITH RECURSIVE path (id, name, parent_id, depth) AS (
                SELECT id, name, parent_id, 0 FROM drive_folders WHERE id = ?
                UNION ALL
                SELECT parent.id, parent.name, parent.parent_id, path.depth + 1
                FROM drive_folders AS parent
                JOIN path ON parent.id = path.parent_id
                WHERE path.depth < 49
            )
            SELECT id AS "id!", name AS "name!" FROM path ORDER BY depth DESC
            "#,
            id
        )
        .fetch_all(&self.database)
        .await
    }
}
