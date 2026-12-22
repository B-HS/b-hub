use axum::extract::State;
use chrono::Utc;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::MySqlPool;

use crate::{
    access::{action, resource},
    error::Result,
    extract::{Permitted, ValidJson},
    response::Success,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    category_id: i32,
    category: String,
    is_hide: bool,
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
#[garde(allow_unvalidated)]
pub struct NewCategory {
    #[garde(length(chars, min = 1, max = 255))]
    category: String,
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

pub async fn create(
    _: Permitted<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    ValidJson(NewCategory { category }): ValidJson<NewCategory>,
) -> Result<Success<Category>> {
    let inserted = sqlx::query!("INSERT INTO categories (category, isHide) VALUES (?, FALSE)", category)
        .execute(&database)
        .await?;
    let category_id = i32::try_from(inserted.last_insert_id()).expect("categoryId is an INT column");
    Ok(Success(Category {
        category_id,
        category,
        is_hide: false,
    }))
}
