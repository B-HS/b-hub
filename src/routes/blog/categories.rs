use axum::{Router, extract::State, routing::get};
use chrono::Utc;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    AppState,
    access::{action, resource},
    blog::trimmed,
    error::{Result, is_duplicate},
    extract::{Permitted, ValidJson},
    response::Success,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/categories", get(list).post(create))
}

/// The name of a category or a tag. Spaces around it do not make another name.
#[derive(Deserialize, Validate)]
#[garde(transparent)]
pub struct Name(
    #[serde(deserialize_with = "trimmed")]
    #[garde(length(chars, min = 1, max = 255))]
    pub String,
);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub category_id: i32,
    pub category: String,
    pub is_hide: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryListItem {
    category_id: i32,
    category: String,
    is_hide: bool,
    post_count: i64,
}

#[derive(Serialize)]
pub struct CategoryList {
    categories: Vec<CategoryListItem>,
}

#[derive(Deserialize, Validate)]
pub struct NewCategory {
    #[garde(dive)]
    category: Name,
}

pub async fn list(State(database): State<MySqlPool>) -> Result<Success<CategoryList>> {
    let categories = sqlx::query_as!(
        CategoryListItem,
        r#"
        SELECT categories.categoryId AS category_id, categories.category, categories.isHide AS "is_hide: bool",
               COUNT(posts.postId) AS post_count
        FROM categories
        LEFT JOIN posts ON posts.categoryId = categories.categoryId
                       AND posts.isPublished AND NOT posts.isHide AND posts.published_at <= ?
        WHERE NOT categories.isHide
        GROUP BY categories.categoryId
        ORDER BY categories.categoryId
        "#,
        Utc::now()
    )
    .fetch_all(&database)
    .await?;
    Ok(Success(CategoryList { categories }))
}

/// Finds the category of a name, whatever its case, and preferably one that visitors see. Accents and the marks of kana make
/// another name. The query says so itself, because the column might not do so yet.
async fn find(database: &MySqlPool, category: &str) -> sqlx::Result<Option<Category>> {
    sqlx::query_as!(
        Category,
        r#"
        SELECT categoryId AS category_id, category, isHide AS "is_hide: bool"
        FROM categories
        WHERE category = ? COLLATE utf8mb4_0900_as_ci
        ORDER BY isHide, categoryId
        LIMIT 1
        "#,
        category
    )
    .fetch_optional(database)
    .await
}

/// Creates a category unless there is one of that name, which is returned instead. One that is hidden stays hidden.
pub async fn create(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    ValidJson(NewCategory { category: Name(category) }): ValidJson<NewCategory>,
) -> Result<Success<Category>> {
    if let Some(existing) = find(&database, &category).await? {
        return Ok(Success(existing));
    }
    let inserted = sqlx::query!("INSERT INTO categories (category, isHide) VALUES (?, FALSE)", category)
        .execute(&database)
        .await;
    let inserted = match inserted {
        Err(error) if is_duplicate(&error) => {
            let existing = find(&database, &category).await?.ok_or(error)?;
            return Ok(Success(existing));
        }
        inserted => inserted?,
    };
    let category_id = i32::try_from(inserted.last_insert_id()).expect("categoryId is an INT column");
    Ok(Success(Category {
        category_id,
        category,
        is_hide: false,
    }))
}
