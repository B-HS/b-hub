use serde::Serialize;
use sqlx::{FromRow, QueryBuilder};

use super::{
    Blog,
    post::{Audience, Choice, PostFilter},
};
use crate::time::Timestamp;

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct CategoryFacet {
    category_id: i32,
    category: String,
    is_hide: bool,
    count: i64,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
struct TagFacet {
    tag_id: i32,
    tag: String,
    count: i64,
}

/// How many posts a filter would find with another category, or with one more tag.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostFacets {
    /// The number of posts with the status, whatever else the filter asks for.
    scope_total: i64,
    categories: Vec<CategoryFacet>,
    /// Those that posts with the status have.
    tags: Vec<TagFacet>,
}

impl Blog {
    /// Counts posts in the same way as the list finds them. Visitors only learn about public posts, their tags and visible categories.
    pub async fn post_facets(&self, filter: &PostFilter, audience: Audience) -> sqlx::Result<PostFacets> {
        let now = Timestamp::now();

        let mut total = QueryBuilder::new("SELECT COUNT(*) FROM posts");
        filter.push_status(&mut total, audience, now);

        let mut categories = QueryBuilder::new(
            "SELECT categories.categoryId AS category_id, categories.category, categories.isHide AS is_hide, \
             COUNT(found.postId) AS count \
             FROM categories LEFT JOIN (SELECT posts.postId, posts.categoryId FROM posts",
        );
        filter.push_conditions(&mut categories, audience, now, Some(Choice::Category));
        categories.push(") AS found ON found.categoryId = categories.categoryId");
        if audience == Audience::Public {
            categories.push(" WHERE NOT categories.isHide");
        }
        categories.push(" GROUP BY categories.categoryId ORDER BY categories.categoryId");

        let mut tags = QueryBuilder::new(
            "SELECT tags.tagId AS tag_id, tags.tag, COUNT(found.postId) AS count \
             FROM (SELECT posts.postId FROM posts",
        );
        filter.push_status(&mut tags, audience, now);
        tags.push(
            ") AS candidates JOIN post_tags ON post_tags.postId = candidates.postId JOIN tags ON tags.tagId = post_tags.tagId \
             LEFT JOIN (SELECT posts.postId FROM posts",
        );
        filter.push_conditions(&mut tags, audience, now, filter.replaced_tags());
        tags.push(") AS found ON found.postId = candidates.postId GROUP BY tags.tagId ORDER BY tags.tagId");

        let (scope_total, categories, tags) = tokio::try_join!(
            total.build_query_scalar().fetch_one(&self.database),
            categories.build_query_as().fetch_all(&self.database),
            tags.build_query_as().fetch_all(&self.database)
        )?;
        Ok(PostFacets {
            scope_total,
            categories,
            tags,
        })
    }
}
