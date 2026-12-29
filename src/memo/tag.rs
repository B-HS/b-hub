//! Tags stand in the text of pages. What is known about them here follows from that.

use std::collections::{BTreeSet, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    document::is_tag,
    filter::{Condition, Filter, SetTest},
    page::{Color, Page, select_pages},
    space::{Choice, Space},
    tree::Editor,
};
use crate::{
    error::{AppError, Result, retry_locked},
    extract::{Patch, Reason},
    memo::mutation::split,
};

const MAX_NAME_CHARS: usize = 100;
const MAX_DELETED: usize = 100;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub color: Option<Color>,
    /// Without those in the trash.
    pub page_count: i64,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct TagChanges {
    /// The name of another tag puts the two together.
    #[garde(inner(length(chars, min = 1, max = MAX_NAME_CHARS), custom(is_name)))]
    name: Option<String>,
    #[serde(default)]
    color: Patch<Color>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct TagDeletion {
    #[garde(length(min = 1, max = MAX_DELETED))]
    ids: Vec<Uuid>,
    /// Only tells what would happen.
    #[serde(default)]
    is_trial: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedTags {
    page_count: usize,
    /// Smart folders that only look for these tags. They go to the trash, because they would find everything otherwise.
    smart_folders: Vec<Page>,
}

/// A rule for names that can stand after a `#` without ending in the middle.
fn is_name(name: &str, (): &()) -> garde::Result {
    if is_tag(name) { Ok(()) } else { Err(Reason::InvalidFormat.into()) }
}

/// Lets a condition look for another tag, or for none. Returns `false` if it looks for nothing then.
fn exchange(condition: &mut Condition, names: &[String], new: Option<&str>) -> bool {
    let Condition::Tag(SetTest::AnyOf(tags) | SetTest::AllOf(tags) | SetTest::NoneOf(tags)) = condition else {
        return true;
    };
    let is_meant = |tag: &String| names.iter().any(|name| name.to_lowercase() == tag.to_lowercase());
    if !tags.iter().any(is_meant) {
        return true;
    }
    tags.retain(|tag| !is_meant(tag));
    if let Some(new) = new
        && !tags.iter().any(|tag| tag.to_lowercase() == new.to_lowercase())
    {
        tags.push(new.to_owned());
    }
    !tags.is_empty()
}

impl Memo {
    /// Lists the tags that are on a page, by name.
    pub async fn tags(&self, user_id: &str) -> Result<Vec<Tag>> {
        let tags = sqlx::query_as!(
            Tag,
            r#"SELECT tag.id, tag.name, tag.color AS "color: Color", COUNT(*) AS page_count
               FROM memo_tag AS tag
               JOIN memo_page_tag AS used ON used.tag_id = tag.id
               JOIN memo_page AS page ON page.id = used.page_id AND page.trashed_at IS NULL
               WHERE tag.user_id = ? GROUP BY tag.id ORDER BY tag.name"#,
            user_id
        );
        Ok(tags.fetch_all(&self.database).await?)
    }

    /// Renames a tag wherever it stands, also in the conditions of smart folders.
    pub async fn change_tag(&self, user_id: &str, id: Uuid, changes: TagChanges) -> Result<Tag> {
        let mut tag = self.find_tag(user_id, &id.to_string()).await?;
        let color = changes.color.or_keep(tag.color);
        if color != tag.color {
            sqlx::query!("UPDATE memo_tag SET color = ? WHERE id = ?", color, tag.id)
                .execute(&self.database)
                .await?;
        }
        if let Some(name) = changes.name.filter(|name| *name != tag.name) {
            let same = sqlx::query_scalar!(
                "SELECT id FROM memo_tag WHERE user_id = ? AND name = ? AND id <> ?",
                user_id,
                name,
                tag.id
            );
            let other_id = same.fetch_optional(&self.database).await?;
            let pages = self.pages_with(&[tag.id.clone()]).await?;
            // The tag gets its name first, so that it keeps its color when the pages follow.
            if let Some(other_id) = &other_id {
                sqlx::query!(
                    "INSERT IGNORE INTO memo_page_tag (page_id, tag_id) SELECT page_id, ? FROM memo_page_tag WHERE tag_id = ?",
                    other_id,
                    tag.id
                )
                .execute(&self.database)
                .await?;
                sqlx::query!("DELETE FROM memo_tag WHERE id = ?", tag.id)
                    .execute(&self.database)
                    .await?;
            } else {
                sqlx::query!("UPDATE memo_tag SET name = ? WHERE id = ?", name, tag.id)
                    .execute(&self.database)
                    .await?;
            }
            let old = [tag.name];
            self.change_smart_folders(user_id, &old, Some(&name)).await?;
            for page_id in pages {
                self.exchange_tags(user_id, page_id, old.to_vec(), Some(name.clone())).await?;
            }
            tag.id = other_id.unwrap_or(tag.id);
        }
        self.tell_of_tags(user_id).await?;
        self.find_tag(user_id, &tag.id).await
    }

    /// Takes tags away from all pages.
    pub async fn delete_tags(&self, user_id: &str, deletion: TagDeletion) -> Result<DeletedTags> {
        let ids: Vec<_> = deletion.ids.iter().map(Uuid::to_string).collect();
        let tags = sqlx::query!(
            "SELECT id, name FROM memo_tag WHERE user_id = ? AND id IN (
                 SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted
             )",
            user_id,
            Json(&ids)
        );
        let (ids, names): (Vec<_>, Vec<_>) = tags
            .fetch_all(&self.database)
            .await?
            .into_iter()
            .map(|tag| (tag.id, tag.name))
            .unzip();
        let pages = self.pages_with(&ids).await?;
        let mut smart_folders = self.smart_folders(user_id).await?;
        smart_folders.retain(|folder| {
            let mut filter = folder.filter.clone().map_or_default(|filter| filter.0);
            !filter.conditions.is_empty() && !filter.retain(&mut |condition| exchange(condition, &names, None))
        });
        let deleted = DeletedTags {
            page_count: pages.len(),
            smart_folders,
        };
        if deletion.is_trial || names.is_empty() {
            return Ok(deleted);
        }
        self.change_smart_folders(user_id, &names, None).await?;
        for page_id in pages {
            self.exchange_tags(user_id, page_id, names.clone(), None).await?;
        }
        sqlx::query!(
            "DELETE FROM memo_tag WHERE id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS gone)",
            Json(ids)
        )
        .execute(&self.database)
        .await?;
        self.tell_of_tags(user_id).await?;
        Ok(deleted)
    }

    async fn tell_of_tags(&self, user_id: &str) -> Result<()> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        space.record_choice(&mut transaction, Choice::Tags).await?;
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(user_id, space.seq);
        Ok(())
    }

    async fn find_tag(&self, user_id: &str, id: &str) -> Result<Tag> {
        let tag = sqlx::query_as!(
            Tag,
            r#"SELECT tag.id AS "id!", tag.name AS "name!", tag.color AS "color?: Color", (
                   SELECT COUNT(*) FROM memo_page_tag AS used JOIN memo_page AS page ON page.id = used.page_id AND page.trashed_at IS NULL
                   WHERE used.tag_id = tag.id
               ) AS "page_count!"
               FROM memo_tag AS tag WHERE tag.user_id = ? AND tag.id = ?"#,
            user_id,
            id
        );
        tag.fetch_optional(&self.database).await?.ok_or(AppError::MemoTagNotFound)
    }

    async fn pages_with(&self, tag_ids: &[String]) -> Result<Vec<Uuid>> {
        let ids = sqlx::query_scalar!(
            "SELECT DISTINCT page_id FROM memo_page_tag WHERE tag_id IN (
                 SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted
             )",
            Json(tag_ids)
        );
        let ids = ids.fetch_all(&self.database).await?;
        Ok(ids.iter().filter_map(|id| Uuid::parse_str(id).ok()).collect())
    }

    async fn smart_folders(&self, user_id: &str) -> Result<Vec<Page>> {
        let space = self.space(user_id).await?;
        let folders = select_pages!("page.kind = 'smart_folder' AND page.trashed_at IS NULL", space.id);
        Ok(folders.fetch_all(&self.database).await?)
    }

    async fn change_smart_folders(&self, user_id: &str, names: &[String], new: Option<&str>) -> Result<()> {
        for folder in self.smart_folders(user_id).await? {
            let Some(Json(known)) = folder.filter else { continue };
            let mut filter = known.clone();
            let is_left = filter.retain(&mut |condition| exchange(condition, names, new)) || known.conditions.is_empty();
            if filter != known {
                retry_locked(|| self.try_change_smart_folder(user_id, &folder.id, is_left.then_some(&filter))).await??;
            }
        }
        Ok(())
    }

    /// Gives a smart folder other conditions, or puts it into the trash.
    async fn try_change_smart_folder(&self, user_id: &str, id: &str, filter: Option<&Filter>) -> sqlx::Result<Result<()>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let mut editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        let changed = match filter {
            Some(filter) => editor.change_filter(id, filter).await,
            None => editor.trash(Uuid::parse_str(id).unwrap_or_default()).await.map(drop),
        };
        if let Err(refusal) = split(changed)? {
            return Ok(Err(refusal));
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(user_id, space.seq);
        Ok(Ok(()))
    }
}

/// Notes which tags a page has now. Returns whether they are others than before.
pub(super) async fn write_tags(
    connection: &mut MySqlConnection,
    user_id: &str,
    page_id: &str,
    names: &BTreeSet<String>,
) -> sqlx::Result<bool> {
    let known: HashSet<_> = sqlx::query_scalar!("SELECT tag_id FROM memo_page_tag WHERE page_id = ?", page_id)
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect();
    let mut wanted = HashSet::new();
    for name in names {
        let find = async |connection: &mut MySqlConnection| {
            sqlx::query_scalar!("SELECT id FROM memo_tag WHERE user_id = ? AND name = ?", user_id, name)
                .fetch_optional(connection)
                .await
        };
        let id = if let Some(id) = find(connection).await? {
            id
        } else {
            let id = Uuid::new_v4().to_string();
            sqlx::query!("INSERT INTO memo_tag (id, user_id, name) VALUES (?, ?, ?)", id, user_id, name)
                .execute(&mut *connection)
                .await?;
            id
        };
        wanted.insert(id);
    }
    if known == wanted {
        return Ok(false);
    }
    for id in known.difference(&wanted) {
        sqlx::query!("DELETE FROM memo_page_tag WHERE page_id = ? AND tag_id = ?", page_id, id)
            .execute(&mut *connection)
            .await?;
        // While somebody types a tag, its beginnings are tags as well.
        sqlx::query!(
            "DELETE FROM memo_tag WHERE id = ? AND color IS NULL AND NOT EXISTS (SELECT 1 FROM memo_page_tag WHERE tag_id = memo_tag.id)",
            id
        )
        .execute(&mut *connection)
        .await?;
    }
    for id in wanted.difference(&known) {
        sqlx::query!("INSERT INTO memo_page_tag (page_id, tag_id) VALUES (?, ?)", page_id, id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(true)
}
