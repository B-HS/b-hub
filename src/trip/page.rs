//! Pages of posts and reports. Those of trips give the same things other names, and the site knows both.

use serde::Serialize;

pub const PAGE_SIZE: u32 = 20;

/// Which part of a list is shown.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub page: u32,
    /// There are no pages when there is nothing to show.
    pub page_count: u32,
    pub total: i64,
}

#[derive(Debug, Serialize)]
pub struct Paged<T> {
    data: Vec<T>,
    pagination: Pagination,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Pagination {
    page: u32,
    limit: u32,
    total: i64,
    total_pages: u32,
}

impl Place {
    /// A page after the last one is taken for the last one.
    pub fn new(requested: u32, total: i64) -> Self {
        let size = i64::from(PAGE_SIZE);
        let page_count = u32::try_from((total + size - 1) / size).unwrap_or(u32::MAX);
        Self {
            page: requested.clamp(1, page_count.max(1)),
            page_count,
            total,
        }
    }

    pub fn offset(self) -> u64 {
        u64::from(self.page - 1) * u64::from(PAGE_SIZE)
    }

    pub fn show<T>(self, data: Vec<T>) -> Paged<T> {
        Paged {
            data,
            pagination: Pagination {
                page: self.page,
                limit: PAGE_SIZE,
                total: self.total,
                total_pages: self.page_count,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_within_the_list() {
        for (requested, total, expected) in [
            (1, 0, (1, 0, 0)),
            (9, 0, (1, 0, 0)),
            (9, 41, (3, 3, 40)),
            (9, 21, (2, 2, 20)),
            (2, 40, (2, 2, 20)),
            (u32::MAX, 1, (1, 1, 0)),
        ] {
            let place = Place::new(requested, total);
            assert_eq!((place.page, place.page_count, place.offset()), expected, "{requested} of {total}");
        }
    }
}
