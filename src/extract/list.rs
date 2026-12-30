use axum::{extract::FromRequestParts, http::request::Parts};
use garde::Validate;
use serde::{Deserialize, de::DeserializeOwned};

use super::ValidQuery;
use crate::{
    error::{AppError, Result},
    listing::{DEFAULT_LIMIT, MAX_LIMIT, Paging},
};

/// Which page of a list to show, and how many rows are on it.
#[derive(Debug, Deserialize, Validate)]
pub struct PageQuery<const MAX: u32 = MAX_LIMIT, const DEFAULT: u32 = DEFAULT_LIMIT> {
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit::<DEFAULT>")]
    #[garde(range(min = 1, max = MAX))]
    limit: u32,
}

const fn first_page() -> u32 {
    1
}

const fn default_limit<const DEFAULT: u32>() -> u32 {
    DEFAULT
}

impl<const MAX: u32, const DEFAULT: u32> PageQuery<MAX, DEFAULT> {
    pub fn paging(&self) -> Paging {
        Paging::new(self.page, self.limit)
    }
}

/// Which rows of a list to show, and which page of them. The client hears about the mistakes in both at once.
pub struct ListQuery<T, const MAX: u32 = MAX_LIMIT, const DEFAULT: u32 = DEFAULT_LIMIT>(pub T, pub Paging);

impl<T, S, const MAX: u32, const DEFAULT: u32> FromRequestParts<S> for ListQuery<T, MAX, DEFAULT>
where
    T: DeserializeOwned + Validate<Context = ()> + Send,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let filter = ValidQuery::<T>::from_request_parts(parts, state).await;
        let page = ValidQuery::<PageQuery<MAX, DEFAULT>>::from_request_parts(parts, state).await;
        match (filter, page) {
            (Ok(ValidQuery(filter)), Ok(ValidQuery(page))) => Ok(Self(filter, page.paging())),
            (Err(AppError::ValidationError(filter)), Err(AppError::ValidationError(page))) => {
                Err(AppError::ValidationError(filter.and(page)))
            }
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};

    use super::*;
    use crate::error::Invalid;

    #[derive(Deserialize, Validate)]
    #[garde(allow_unvalidated)]
    struct Filter {
        #[garde(inner(length(chars, max = 2)))]
        name: Option<String>,
        year: Option<i32>,
    }

    async fn read<const MAX: u32, const DEFAULT: u32>(query: &str) -> Result<(Option<String>, Option<i32>, u32, u32), Vec<String>> {
        let request = Request::builder().uri(format!("/?{query}")).body(Body::empty()).unwrap();
        let (mut parts, _) = request.into_parts();
        match ListQuery::<Filter, MAX, DEFAULT>::from_request_parts(&mut parts, &()).await {
            Ok(ListQuery(filter, paging)) => Ok((filter.name, filter.year, paging.page, paging.size)),
            Err(AppError::ValidationError(Invalid { fields, .. })) => Err(fields.into_iter().map(|field| field.path).collect()),
            Err(error) => panic!("{error}"),
        }
    }

    #[tokio::test]
    async fn reads_which_rows_and_which_page() {
        assert_eq!(read::<100, 20>("").await, Ok((None, None, 1, 20)));
        assert_eq!(
            read::<200, 30>("name=a&year=2026").await,
            Ok((Some("a".to_owned()), Some(2026), 1, 30))
        );
        assert_eq!(read::<200, 30>("limit=200&page=3&other=1").await, Ok((None, None, 3, 200)));
    }

    #[tokio::test]
    async fn names_the_mistakes_in_both() {
        for (query, fields) in [
            ("page=0", &["page"][..]),
            ("limit=0", &["limit"]),
            ("limit=101&page=0", &["limit", "page"]),
            ("name=abc", &["name"]),
            ("name=abc&limit=101", &["name", "limit"]),
            ("name=abc&year=x&page=2", &["year"]),
            ("year=x&page=0", &["year", "page"]),
        ] {
            assert_eq!(read::<100, 20>(query).await.unwrap_err(), fields, "{query}");
        }
    }
}
