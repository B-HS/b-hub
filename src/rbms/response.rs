use axum::{
    Json,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// One page of a list for the pages. Unlike elsewhere in the hub, an empty list has one page.
#[allow(dead_code, reason = "the routes that answer with lists are not written yet")]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub limit: u32,
    pub total: i64,
}

#[derive(Serialize)]
#[allow(dead_code, reason = "the routes that answer with lists are not written yet")]
struct Body<T> {
    success: bool,
    data: Vec<T>,
    pagination: Pagination,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code, reason = "the routes that answer with lists are not written yet")]
struct Pagination {
    page: u32,
    limit: u32,
    total: i64,
    total_pages: i64,
}

impl<T: Serialize> IntoResponse for Paged<T> {
    fn into_response(self) -> Response {
        let limit = i64::from(self.limit);
        Json(Body {
            success: true,
            data: self.items,
            pagination: Pagination {
                page: self.page,
                limit: self.limit,
                total: self.total,
                total_pages: ((self.total + limit - 1) / limit).max(1),
            },
        })
        .into_response()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::rbms::testing::read;

    #[tokio::test]
    async fn counts_an_empty_page() {
        for (total, pages) in [(0, 1), (1, 1), (20, 1), (21, 2)] {
            let page = Paged {
                items: vec![1],
                page: 1,
                limit: 20,
                total,
            };
            let expected = json!({ "page": 1, "limit": 20, "total": total, "totalPages": pages });
            assert_eq!(read(page).await.body["pagination"], expected);
        }
    }
}
