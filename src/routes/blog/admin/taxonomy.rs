use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, MySql, MySqlConnection, MySqlPool, Transaction};

use super::super::{
    categories::{Category, Name},
    tags::{NewTag, Tag},
};
use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result, is_duplicate},
    extract::{Id, Permitted, Reason, ValidJson, ValidQuery},
    response::Success,
    time::Timestamp,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories", get(categories))
        .route("/categories/{id}", patch(change_category).delete(remove_category))
        .route("/tags/{id}", patch(rename_tag).delete(remove_tag))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CategoryOverview {
    category_id: i32,
    category: String,
    is_hide: bool,
    /// Posts that visitors see.
    post_count: i64,
    total_post_count: i64,
}

#[derive(Serialize)]
struct Categories {
    categories: Vec<CategoryOverview>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct CategoryChanges {
    #[garde(dive)]
    category: Option<Name>,
    is_hide: Option<bool>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct CategoryRemoval {
    /// The category that takes over the posts.
    move_to: Option<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemovedCategory {
    category_id: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RemovedTag {
    tag_id: i32,
    removed_from_posts: u64,
}

async fn categories(_: Permitted<resource::Taxonomy, action::Read>, State(database): State<MySqlPool>) -> Result<Success<Categories>> {
    let categories = sqlx::query_as!(
        CategoryOverview,
        r#"
        SELECT categories.categoryId AS category_id, categories.category, categories.isHide AS "is_hide: bool",
               COUNT(CASE WHEN posts.isPublished AND NOT posts.isHide AND posts.published_at <= ? THEN 1 END) AS post_count,
               COUNT(posts.postId) AS total_post_count
        FROM categories
        LEFT JOIN posts ON posts.categoryId = categories.categoryId
        GROUP BY categories.categoryId
        ORDER BY categories.categoryId
        "#,
        Timestamp::now()
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(Categories { categories }))
}

/// Turns the refusal of a name that is taken into an answer for the client. Another request may just have taken it.
fn unless_duplicate(refusal: AppError) -> impl FnOnce(sqlx::Error) -> AppError {
    move |error| if is_duplicate(&error) { refusal } else { error.into() }
}

async fn change_category(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(changes): ValidJson<CategoryChanges>,
) -> Result<Success<Category>> {
    let mut transaction = database.begin().await?;
    let mut category = sqlx::query_as!(
        Category,
        r#"SELECT categoryId AS category_id, category, isHide AS "is_hide: bool" FROM categories WHERE categoryId = ? FOR UPDATE"#,
        id
    )
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or(AppError::BlogCategoryNotFound)?;
    if let Some(Name(name)) = changes.category
        && name != category.category
    {
        let is_taken = sqlx::query_scalar!(
            r#"
            SELECT EXISTS (
                SELECT 1 FROM categories WHERE category = ? COLLATE utf8mb4_0900_as_ci AND categoryId <> ?
            ) AS "is_taken: bool"
            "#,
            name,
            id
        );
        if is_taken.fetch_one(&mut *transaction).await? {
            return Err(AppError::BlogCategoryDuplicate);
        }
        category.category = name;
    }
    category.is_hide = changes.is_hide.unwrap_or(category.is_hide);
    sqlx::query!(
        "UPDATE categories SET category = ?, isHide = ? WHERE categoryId = ?",
        category.category,
        category.is_hide,
        id
    )
    .execute(&mut *transaction)
    .await
    .map_err(unless_duplicate(AppError::BlogCategoryDuplicate))?;
    transaction.commit().await?;
    Ok(Success(category))
}

/// Begins to delete something that posts refer to. Whoever changes a post locks it before the things it refers to, so both would
/// wait for each other if this happened in another order here.
///
/// New posts lock what they refer to before they are added. They can still be added while this waits for them, because this level of
/// isolation leaves the gaps between posts open.
async fn begin_removal(connection: &mut MySqlConnection) -> sqlx::Result<Transaction<'_, MySql>> {
    sqlx::query!("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
        .execute(&mut *connection)
        .await?;
    let mut transaction = connection.begin().await?;
    sqlx::query!("SELECT postId FROM posts FORCE INDEX (PRIMARY) FOR UPDATE")
        .fetch_all(&mut *transaction)
        .await?;
    Ok(transaction)
}

/// Gives the posts of a category to another one, together with those that would only move there once their draft is published.
///
/// Posts keep their revision, so that editors which are open meanwhile can still save them.
async fn move_posts(connection: &mut MySqlConnection, from: i32, to: i32) -> Result<()> {
    sqlx::query_scalar!("SELECT categoryId FROM categories WHERE categoryId = ? FOR SHARE", to)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(AppError::BlogCategoryNotFound)?;
    sqlx::query!("UPDATE posts SET categoryId = ? WHERE categoryId = ?", to, from)
        .execute(&mut *connection)
        .await?;
    sqlx::query!("UPDATE post_drafts SET category_id = ? WHERE category_id = ?", to, from)
        .execute(connection)
        .await?;
    Ok(())
}

/// Finds out whether a post or a draft is in a category. The database would silently take the category away from drafts.
async fn has_posts(connection: &mut MySqlConnection, id: i32) -> sqlx::Result<bool> {
    sqlx::query_scalar!(
        r#"
        SELECT EXISTS (SELECT 1 FROM posts WHERE categoryId = ?) OR EXISTS (SELECT 1 FROM post_drafts WHERE category_id = ?)
            AS "has_posts: bool"
        "#,
        id,
        id
    )
    .fetch_one(connection)
    .await
}

async fn remove_category(
    _: Permitted<resource::Taxonomy, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidQuery(CategoryRemoval { move_to }): ValidQuery<CategoryRemoval>,
) -> Result<Success<RemovedCategory>> {
    if move_to == Some(id) {
        return Err(AppError::invalid_field("moveTo", Reason::InvalidValue));
    }
    let mut connection = database.acquire().await?;
    let mut transaction = begin_removal(&mut connection).await?;
    sqlx::query_scalar!("SELECT categoryId FROM categories WHERE categoryId = ? FOR UPDATE", id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::BlogCategoryNotFound)?;
    if let Some(target) = move_to {
        move_posts(&mut transaction, id, target).await?;
    } else if has_posts(&mut transaction, id).await? {
        return Err(AppError::BlogCategoryHasPosts);
    }
    sqlx::query!("DELETE FROM categories WHERE categoryId = ?", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Success(RemovedCategory { category_id: id }))
}

async fn rename_tag(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    ValidJson(NewTag { tag: Name(tag) }): ValidJson<NewTag>,
) -> Result<Success<Tag>> {
    let mut transaction = database.begin().await?;
    let current = sqlx::query_scalar!("SELECT tag FROM tags WHERE tagId = ? FOR UPDATE", id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::NotFound)?;
    let is_taken = sqlx::query_scalar!(
        r#"
        SELECT EXISTS (SELECT 1 FROM tags WHERE tag = ? COLLATE utf8mb4_0900_as_ci AND tagId <> ?) AS "is_taken: bool"
        "#,
        tag,
        id
    );
    if tag != current && is_taken.fetch_one(&mut *transaction).await? {
        return Err(AppError::BlogTagDuplicate);
    }
    sqlx::query!("UPDATE tags SET tag = ? WHERE tagId = ?", tag, id)
        .execute(&mut *transaction)
        .await
        .map_err(unless_duplicate(AppError::BlogTagDuplicate))?;
    transaction.commit().await?;
    Ok(Success(Tag { tag_id: id, tag }))
}

/// Deletes a tag. Drafts may still name it, which does no harm: only tags that exist are stored with a post.
async fn remove_tag(
    _: Permitted<resource::Taxonomy, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
) -> Result<Success<RemovedTag>> {
    let mut connection = database.acquire().await?;
    let mut transaction = begin_removal(&mut connection).await?;
    sqlx::query_scalar!("SELECT tagId FROM tags WHERE tagId = ? FOR UPDATE", id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(AppError::NotFound)?;
    let removed_from_posts = sqlx::query!("DELETE FROM post_tags WHERE tagId = ?", id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
    sqlx::query!("DELETE FROM tags WHERE tagId = ?", id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(Success(RemovedTag {
        tag_id: id,
        removed_from_posts,
    }))
}
