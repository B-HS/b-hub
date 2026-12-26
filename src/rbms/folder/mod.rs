//! The folders in which players collect charts. The game reads them too, and asks for one again only after its time has changed.

pub mod input;

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use sqlx::{FromRow, MySql, MySqlConnection, QueryBuilder, Transaction};
use tokio::try_join;

use super::{
    Rbms,
    error::{Code, RbmsError, Result},
    new_id,
    rating::RatingFolder,
    room::Place,
    table::ChartText,
};
use crate::{
    error::{is_duplicate, retry_locked},
    javascript::text::trim,
    time::Timestamp,
};
use input::{FolderContent, FolderText, MAX_ITEMS, NewFolder, is_control};

pub use input::{MAX_FOLDERS, NewFolderItem};

const FOLDER_ID_PREFIX: &str = "uf_";
/// How many charts all folders of a player hold together.
const MAX_ITEMS_OF_PLAYER: usize = 20_000;
/// How many characters of a title or an artist are kept.
const MAX_TEXT_LENGTH: usize = 200;

/// The outcome of one attempt to change something. Only the outer failure is worth another attempt.
type Attempt<T> = sqlx::Result<Result<T>>;

/// A folder without what it contains.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub is_public: bool,
    pub position: i32,
    pub item_count: i32,
    /// In milliseconds. The game only reads a folder again when this has grown.
    pub updated_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folder {
    #[serde(flatten)]
    pub summary: FolderSummary,
    pub items: Vec<FolderItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FolderItem {
    pub md5: String,
    /// Empty when nobody knows it.
    pub sha256: String,
    pub title: String,
    pub artist: String,
    pub note: String,
    /// Only charts that were made for the player have one. The game cannot read a folder in which it is `null`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

/// What has become of a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FolderChange {
    pub added: usize,
    pub removed: usize,
    /// Charts that were there already.
    pub skipped: usize,
    pub item_count: i32,
    /// In milliseconds. The game only reads a folder again when this has grown.
    pub updated_at: i64,
}

/// What the server knows about a chart that somebody has played.
#[derive(FromRow)]
struct PlayedChart {
    md5: String,
    sha256: String,
    title: String,
    artist: String,
}

impl From<RatingFolder> for FolderSummary {
    fn from(folder: RatingFolder) -> Self {
        Self {
            id: folder.id.to_owned(),
            name: folder.name,
            description: folder.description.to_owned(),
            is_public: folder.is_public,
            position: count(folder.position),
            item_count: count(folder.item_count),
            updated_at: folder.updated_at,
        }
    }
}

/// The path from which everybody who knows it can download a chart that was made for a player. The game keeps the whole address.
pub fn download_path(training_chart_id: &str) -> String {
    format!("/api/training/{training_chart_id}/chart.zip")
}

/// The time of a change, which is always later than that of the one before, even within a millisecond.
fn next_time(now: i64, last: i64) -> i64 {
    now.max(last + 1)
}

fn count(number: usize) -> i32 {
    i32::try_from(number).unwrap_or(i32::MAX)
}

/// Prepares a text that somebody else wrote.
fn copied(text: &str) -> String {
    let plain: String = text.chars().filter(|char| !is_control(*char)).collect();
    trim(&plain).chars().take(MAX_TEXT_LENGTH).collect()
}

/// Describes a chart that is new in a folder. What was sent only counts when neither those who played it nor a table tell.
fn describe(item: &NewFolderItem, played: Option<&PlayedChart>, listed: Option<ChartText<'_>>) -> NewFolderItem {
    let first_filled = |texts: [Option<&str>; 3]| copied(texts.into_iter().flatten().find(|text| !text.is_empty()).unwrap_or_default());
    let sha256 = played.map(|chart| &chart.sha256).filter(|sha256| !sha256.is_empty());
    NewFolderItem {
        md5: item.md5.clone(),
        sha256: sha256.or(item.sha256.as_ref()).cloned(),
        title: first_filled([
            played.map(|chart| chart.title.as_str()),
            listed.map(|chart| chart.title),
            Some(&item.title),
        ]),
        artist: first_filled([
            played.map(|chart| chart.artist.as_str()),
            listed.map(|chart| chart.artist),
            Some(&item.artist),
        ]),
        note: item.note.clone(),
    }
}

/// Keeps the first one of each chart.
fn without_repetitions(items: &[NewFolderItem]) -> Vec<&NewFolderItem> {
    let mut seen = HashSet::new();
    items.iter().filter(|item| seen.insert(item.md5.as_str())).collect()
}

fn missing() -> RbmsError {
    RbmsError::from(Code::IrFolderNotFound).with_reason("not_found")
}

fn name_taken() -> RbmsError {
    RbmsError::from(Code::IrFolderNameTaken).with_reason("name_taken")
}

fn check_limit(what: &str, limit: usize, current: usize, added: usize) -> Result<()> {
    if current + added <= limit {
        return Ok(());
    }
    let cause = format!("{what}: {added} more than {current} of {limit}");
    Err(RbmsError::from(Code::IrFolderLimitExceeded).with_cause(cause))
}

async fn list_folders(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<Vec<FolderSummary>> {
    let folders = sqlx::query_as!(
        FolderSummary,
        r#"SELECT id, name, description, is_public AS "is_public: bool", position, item_count, updated_at
           FROM rbms_user_folder WHERE account_id = ? ORDER BY position, id"#,
        account_id
    );
    folders.fetch_all(connection).await
}

async fn find_folder(connection: &mut MySqlConnection, account_id: &str, folder_id: &str) -> sqlx::Result<Option<FolderSummary>> {
    let folder = sqlx::query_as!(
        FolderSummary,
        r#"SELECT id, name, description, is_public AS "is_public: bool", position, item_count, updated_at
           FROM rbms_user_folder WHERE id = ? AND account_id = ?"#,
        folder_id,
        account_id
    );
    folder.fetch_optional(connection).await
}

/// Counts the charts in all folders of a player.
async fn count_all_items(connection: &mut MySqlConnection, account_id: &str) -> sqlx::Result<usize> {
    let total = sqlx::query_scalar!(
        r#"SELECT CAST(COALESCE(SUM(item_count), 0) AS SIGNED) AS "total!: i64" FROM rbms_user_folder WHERE account_id = ?"#,
        account_id
    );
    Ok(usize::try_from(total.fetch_one(connection).await?).unwrap_or_default())
}

async fn insert_items(connection: &mut MySqlConnection, folder_id: &str, items: &[NewFolderItem], first_position: i32) -> sqlx::Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let mut insert = QueryBuilder::new("INSERT INTO rbms_user_folder_item (folder_id, md5, sha256, title, artist, note, position) ");
    insert.push_values(items.iter().zip(first_position..), |mut row, (item, position)| {
        row.push_bind(folder_id)
            .push_bind(&item.md5)
            .push_bind(&item.sha256)
            .push_bind(&item.title)
            .push_bind(&item.artist)
            .push_bind(&item.note)
            .push_bind(position);
    });
    insert.build().persistent(false).execute(connection).await?;
    Ok(())
}

impl Rbms {
    /// Lists the folders of a player in their order.
    pub async fn folders(&self, account_id: &str) -> Result<Vec<FolderSummary>> {
        let mut connection = self.services.database.acquire().await?;
        Ok(list_folders(&mut connection, account_id).await?)
    }

    /// Lists what the game shows as folders: those of the player, followed by those that the server makes from their results.
    pub async fn folders_in_game(&self, account_id: &str) -> Result<Vec<FolderSummary>> {
        let (own, rated) = try_join!(self.folders(account_id), self.rating_folders(account_id))?;
        let folders = own.into_iter().chain(rated.into_iter().map(FolderSummary::from)).enumerate();
        let folders = folders.map(|(position, folder)| FolderSummary {
            position: count(position),
            ..folder
        });
        Ok(folders.collect())
    }

    /// Reads a folder. With the address of the pages, charts that were made for the player tell where they can be downloaded.
    #[allow(dead_code, reason = "bundles S11 and S12 use this")]
    pub async fn folder(&self, account_id: &str, folder_id: &str, origin: Option<&str>) -> Result<Option<Folder>> {
        let folder = self.folder_with_place(account_id, folder_id, origin).await?;
        Ok(folder.map(|(folder, _)| folder))
    }

    /// Reads a folder for an answer, which has to keep the place until it was sent.
    pub async fn folder_with_place(&self, account_id: &str, folder_id: &str, origin: Option<&str>) -> Result<Option<(Folder, Place)>> {
        let database = &self.services.database;
        // The time comes before the charts. If they change in between, the game asks once more than it has to, and not once too seldom.
        let summary = find_folder(&mut *database.acquire().await?, account_id, folder_id).await?;
        let Some(summary) = summary else {
            return Ok(None);
        };
        let place = self.room.folder(summary.item_count).await?;
        let items = sqlx::query!(
            r#"SELECT item.md5, item.sha256, item.title, item.artist, item.note, training.id AS "training_id?"
               FROM rbms_user_folder_item item
               LEFT JOIN rbms_training_chart training ON training.md5 = item.md5 AND training.account_id = ?
               WHERE item.folder_id = ? ORDER BY item.position, item.md5"#,
            account_id,
            folder_id
        );
        let items = items.fetch_all(database).await?.into_iter().map(|item| FolderItem {
            md5: item.md5,
            sha256: item.sha256.unwrap_or_default(),
            title: item.title,
            artist: item.artist,
            note: item.note,
            download_url: origin
                .zip(item.training_id)
                .map(|(origin, id)| format!("{origin}{}", download_path(&id))),
        });
        let items = items.collect();
        Ok(Some((Folder { summary, items }, place)))
    }

    /// Lists the ids of the folders of a player that have a chart.
    pub async fn folders_with(&self, account_id: &str, md5: &str) -> Result<Vec<String>> {
        let ids = sqlx::query_scalar!(
            "SELECT folder.id FROM rbms_user_folder_item item JOIN rbms_user_folder folder ON folder.id = item.folder_id
             WHERE folder.account_id = ? AND item.md5 = ? ORDER BY folder.position, folder.id",
            account_id,
            md5
        );
        Ok(ids.fetch_all(&self.services.database).await?)
    }

    /// Runs a change that starts with [`Self::begin_folder_change`], and runs it again when another transaction was in its way.
    async fn change_folders<T, F>(&self, change: impl Fn() -> F) -> Result<T>
    where
        F: Future<Output = Attempt<T>>,
    {
        let _place = self.room.folder_change().await?;
        retry_locked(change).await?
    }

    /// Starts a change, which has to run in [`Self::change_folders`]. Until it ends, nobody else changes any folder of the player, so that what is read here stays true: how many
    /// folders and charts there are, and when a folder was changed last.
    async fn begin_folder_change(&self, account_id: &str) -> sqlx::Result<Transaction<'static, MySql>> {
        let mut transaction = self.services.database.begin().await?;
        sqlx::query_scalar!("SELECT id FROM rbms_account WHERE id = ? FOR UPDATE", account_id)
            .fetch_optional(&mut *transaction)
            .await?;
        Ok(transaction)
    }

    /// Creates a folder and returns its id. Fails when the name is taken or the player has too many folders.
    #[allow(dead_code, reason = "bundles S11 and S12 use this")]
    pub async fn create_folder(&self, account_id: &str, name: &str, description: &str) -> Result<String> {
        let folder = NewFolder {
            name: name.to_owned(),
            description: description.to_owned(),
        };
        Ok(self.store_folder(account_id, &folder).await?.id)
    }

    /// Creates an empty folder after the others.
    pub async fn store_folder(&self, account_id: &str, new: &NewFolder) -> Result<FolderSummary> {
        self.change_folders(|| self.try_storing(account_id, new)).await
    }

    async fn try_storing(&self, account_id: &str, new: &NewFolder) -> Attempt<FolderSummary> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let folders = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_user_folder WHERE account_id = ?", account_id);
        let folders = usize::try_from(folders.fetch_one(&mut *transaction).await?).unwrap_or_default();
        if let Err(error) = check_limit("folders", MAX_FOLDERS, folders, 1) {
            return Ok(Err(error));
        }
        let folder = FolderSummary {
            id: new_id(FOLDER_ID_PREFIX),
            name: new.name.clone(),
            description: new.description.clone(),
            is_public: false,
            position: count(folders),
            item_count: 0,
            updated_at: Timestamp::now().millis(),
        };
        let inserted = sqlx::query!(
            "INSERT INTO rbms_user_folder (id, account_id, name, description, position, updated_at) VALUES (?, ?, ?, ?, ?, ?)",
            folder.id,
            account_id,
            folder.name,
            folder.description,
            folder.position,
            folder.updated_at
        );
        match inserted.execute(&mut *transaction).await {
            Err(error) if is_duplicate(&error) => return Ok(Err(name_taken())),
            inserted => inserted?,
        };
        transaction.commit().await?;
        Ok(Ok(folder))
    }

    /// Gives a folder another name or description.
    pub async fn rename_folder(&self, account_id: &str, folder_id: &str, text: &FolderText) -> Result<FolderSummary> {
        self.change_folders(|| self.try_renaming(account_id, folder_id, text)).await
    }

    async fn try_renaming(&self, account_id: &str, folder_id: &str, text: &FolderText) -> Attempt<FolderSummary> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let Some(folder) = find_folder(&mut transaction, account_id, folder_id).await? else {
            return Ok(Err(missing()));
        };
        let folder = FolderSummary {
            name: text.name.clone().unwrap_or(folder.name),
            description: text.description.clone().unwrap_or(folder.description),
            updated_at: next_time(Timestamp::now().millis(), folder.updated_at),
            ..folder
        };
        let updated = sqlx::query!(
            "UPDATE rbms_user_folder SET name = ?, description = ?, updated_at = ? WHERE id = ?",
            folder.name,
            folder.description,
            folder.updated_at,
            folder.id
        );
        match updated.execute(&mut *transaction).await {
            Err(error) if is_duplicate(&error) => return Ok(Err(name_taken())),
            updated => updated?,
        };
        transaction.commit().await?;
        Ok(Ok(folder))
    }

    /// Deletes a folder and closes the gap that it leaves. Returns whether there was one.
    pub async fn remove_folder(&self, account_id: &str, folder_id: &str) -> Result<bool> {
        let removal = self.change_folders(async || {
            let mut transaction = self.begin_folder_change(account_id).await?;
            let deleted = sqlx::query!(
                "DELETE FROM rbms_user_folder WHERE id = ? AND account_id = ?",
                folder_id,
                account_id
            );
            if deleted.execute(&mut *transaction).await?.rows_affected() == 0 {
                return Ok(Ok(false));
            }
            let others = list_folders(&mut transaction, account_id).await?;
            for (position, folder) in (0..).zip(others).filter(|(position, folder)| *position != folder.position) {
                sqlx::query!("UPDATE rbms_user_folder SET position = ? WHERE id = ?", position, folder.id)
                    .execute(&mut *transaction)
                    .await?;
            }
            transaction.commit().await?;
            Ok(Ok(true))
        });
        removal.await
    }

    /// Puts all folders of a player in another order.
    pub async fn order_folders(&self, account_id: &str, folder_ids: &[String]) -> Result<Vec<FolderSummary>> {
        self.change_folders(|| self.try_ordering(account_id, folder_ids)).await?;
        self.folders(account_id).await
    }

    async fn try_ordering(&self, account_id: &str, folder_ids: &[String]) -> Attempt<()> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let folders = list_folders(&mut transaction, account_id).await?;
        let mut unplaced: HashMap<&str, &FolderSummary> = folders.iter().map(|folder| (folder.id.as_str(), folder)).collect();
        let ordered: Option<Vec<_>> = folder_ids.iter().map(|id| unplaced.remove(id.as_str())).collect();
        let Some(ordered) = ordered.filter(|_| unplaced.is_empty()) else {
            return Ok(Err(RbmsError::from(Code::ValidationError).with_reason("set_mismatch")));
        };
        let now = Timestamp::now().millis();
        for (position, folder) in (0..).zip(ordered).filter(|(position, folder)| *position != folder.position) {
            sqlx::query!(
                "UPDATE rbms_user_folder SET position = ?, updated_at = ? WHERE id = ?",
                position,
                next_time(now, folder.updated_at),
                folder.id
            )
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(Ok(()))
    }

    /// Adds charts at the end of a folder, unless they are in it already. All of them fit or none is added.
    pub async fn add_to_folder(&self, account_id: &str, folder_id: &str, items: Vec<NewFolderItem>) -> Result<FolderChange> {
        self.change_folders(|| self.try_adding(account_id, folder_id, &items)).await
    }

    async fn try_adding(&self, account_id: &str, folder_id: &str, items: &[NewFolderItem]) -> Attempt<FolderChange> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let Some(folder) = find_folder(&mut transaction, account_id, folder_id).await? else {
            return Ok(Err(missing()));
        };
        let stored = sqlx::query!("SELECT md5, position FROM rbms_user_folder_item WHERE folder_id = ?", folder_id);
        let stored = stored.fetch_all(&mut *transaction).await?;
        let known: HashSet<&str> = stored.iter().map(|item| item.md5.as_str()).collect();
        let mut fresh = without_repetitions(items);
        fresh.retain(|item| !known.contains(item.md5.as_str()));
        let total = count_all_items(&mut transaction, account_id).await?;
        let checked = check_limit("charts of a folder", MAX_ITEMS, stored.len(), fresh.len())
            .and_then(|()| check_limit("charts of a player", MAX_ITEMS_OF_PLAYER, total, fresh.len()));
        if let Err(error) = checked {
            return Ok(Err(error));
        }
        let change = FolderChange {
            added: fresh.len(),
            removed: 0,
            skipped: items.len() - fresh.len(),
            item_count: count(stored.len() + fresh.len()),
            updated_at: next_time(Timestamp::now().millis(), folder.updated_at),
        };
        if fresh.is_empty() {
            return Ok(Ok(FolderChange {
                item_count: folder.item_count,
                updated_at: folder.updated_at,
                ..change
            }));
        }
        let first_position = stored.iter().map(|item| item.position + 1).max().unwrap_or_default();
        let fresh = self.describe_all(&mut transaction, &fresh).await?;
        insert_items(&mut transaction, folder_id, &fresh, first_position).await?;
        sqlx::query!(
            "UPDATE rbms_user_folder SET item_count = ?, updated_at = ? WHERE id = ?",
            change.item_count,
            change.updated_at,
            folder_id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Ok(change))
    }

    /// Takes charts out of a folder. Those that are not in it do not matter.
    pub async fn remove_from_folder(&self, account_id: &str, folder_id: &str, md5s: &[String]) -> Result<FolderChange> {
        self.change_folders(|| self.try_removing(account_id, folder_id, md5s)).await
    }

    async fn try_removing(&self, account_id: &str, folder_id: &str, md5s: &[String]) -> Attempt<FolderChange> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let Some(folder) = find_folder(&mut transaction, account_id, folder_id).await? else {
            return Ok(Err(missing()));
        };
        let mut delete = QueryBuilder::new("DELETE FROM rbms_user_folder_item WHERE folder_id = ");
        delete.push_bind(folder_id).push(" AND md5 IN (");
        push_list(&mut delete, md5s.iter().map(String::as_str));
        let deleted = delete.build().persistent(false).execute(&mut *transaction).await?;
        let items = sqlx::query_scalar!("SELECT COUNT(*) FROM rbms_user_folder_item WHERE folder_id = ?", folder_id);
        let items = items.fetch_one(&mut *transaction).await?;
        let removed = usize::try_from(deleted.rows_affected()).unwrap_or(usize::MAX);
        let change = FolderChange {
            added: 0,
            removed,
            skipped: 0,
            item_count: i32::try_from(items).unwrap_or(i32::MAX),
            updated_at: if removed == 0 {
                folder.updated_at
            } else {
                next_time(Timestamp::now().millis(), folder.updated_at)
            },
        };
        if removed > 0 {
            sqlx::query!(
                "UPDATE rbms_user_folder SET item_count = ?, updated_at = ? WHERE id = ?",
                change.item_count,
                change.updated_at,
                folder_id
            )
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(Ok(change))
    }

    /// Replaces everything in a folder, unless somebody has changed it since the player got it. Charts that were there keep their
    /// description.
    pub async fn replace_folder(&self, account_id: &str, folder_id: &str, content: &FolderContent) -> Result<FolderChange> {
        self.change_folders(|| self.try_replacing(account_id, folder_id, content)).await
    }

    async fn try_replacing(&self, account_id: &str, folder_id: &str, content: &FolderContent) -> Attempt<FolderChange> {
        let mut transaction = self.begin_folder_change(account_id).await?;
        let Some(folder) = find_folder(&mut transaction, account_id, folder_id).await? else {
            return Ok(Err(missing()));
        };
        if content.base_updated_at.is_some_and(|base| base != folder.updated_at) {
            return Ok(Err(Code::IrFolderConflict.into()));
        }
        let stored = sqlx::query_as!(
            NewFolderItem,
            "SELECT md5, sha256, title, artist, note FROM rbms_user_folder_item WHERE folder_id = ?",
            folder_id
        );
        let stored = stored.fetch_all(&mut *transaction).await?;
        let requested = without_repetitions(&content.items);
        let total = count_all_items(&mut transaction, account_id).await?;
        let others = total.saturating_sub(usize::try_from(folder.item_count).unwrap_or_default());
        if let Err(error) = check_limit("charts of a player", MAX_ITEMS_OF_PLAYER, others, requested.len()) {
            return Ok(Err(error));
        }

        let mut known: HashMap<String, NewFolderItem> = stored.into_iter().map(|item| (item.md5.clone(), item)).collect();
        let fresh: Vec<_> = requested.iter().copied().filter(|item| !known.contains_key(&item.md5)).collect();
        let kept = requested.len() - fresh.len();
        let change = FolderChange {
            added: fresh.len(),
            removed: known.len() - kept,
            skipped: content.items.len() - requested.len(),
            item_count: count(requested.len()),
            updated_at: next_time(Timestamp::now().millis(), folder.updated_at),
        };
        for item in self.describe_all(&mut transaction, &fresh).await? {
            known.insert(item.md5.clone(), item);
        }
        let items = requested.iter().filter_map(|item| {
            let note = item.note.clone();
            known.remove(&item.md5).map(|known| NewFolderItem { note, ..known })
        });
        let items: Vec<_> = items.collect();

        sqlx::query!("DELETE FROM rbms_user_folder_item WHERE folder_id = ?", folder_id)
            .execute(&mut *transaction)
            .await?;
        insert_items(&mut transaction, folder_id, &items, 0).await?;
        let updated = sqlx::query!(
            "UPDATE rbms_user_folder SET name = ?, description = ?, item_count = ?, updated_at = ? WHERE id = ?",
            content.name.as_ref().unwrap_or(&folder.name),
            content.description.as_ref().unwrap_or(&folder.description),
            change.item_count,
            change.updated_at,
            folder_id
        );
        match updated.execute(&mut *transaction).await {
            Err(error) if is_duplicate(&error) => return Ok(Err(name_taken())),
            updated => updated?,
        };
        transaction.commit().await?;
        Ok(Ok(change))
    }

    /// Finds out what the server knows about charts that are new in a folder.
    async fn describe_all(&self, connection: &mut MySqlConnection, items: &[&NewFolderItem]) -> sqlx::Result<Vec<NewFolderItem>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let mut select = QueryBuilder::new("SELECT md5, sha256, title, artist FROM rbms_chart WHERE md5 IN (");
        push_list(&mut select, items.iter().map(|item| item.md5.as_str()));
        let played: Vec<PlayedChart> = select.build_query_as().persistent(false).fetch_all(connection).await?;
        let played: HashMap<&str, &PlayedChart> = played.iter().map(|chart| (chart.md5.as_str(), chart)).collect();
        let described = items
            .iter()
            .map(|item| describe(item, played.get(item.md5.as_str()).copied(), self.table_text(&item.md5)));
        Ok(described.collect())
    }
}

/// Adds the values of a list and closes its parenthesis.
fn push_list<'a>(query: &mut QueryBuilder<MySql>, values: impl Iterator<Item = &'a str>) {
    let mut list = query.separated(", ");
    for value in values {
        list.push_bind(value.to_owned());
    }
    list.push_unseparated(")");
}

#[cfg(test)]
mod tests;
