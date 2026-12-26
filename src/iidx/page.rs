use serde::Serialize;
use url::form_urlencoded;

const PARAMETER: &str = "page";
const FIRST_PAGE: u64 = 1;
/// The original reads page numbers as those of JavaScript.
const MAX_PAGE: u64 = (1 << 53) - 1;

/// Where a page is in a list. The site expects this next to the items and not around them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    page: u64,
    limit: u32,
    total: i64,
    total_pages: i64,
}

impl Pagination {
    pub fn new(page: u64, limit: u32, total: i64) -> Self {
        let size = i64::from(limit);
        Self {
            page,
            limit,
            total,
            total_pages: (total + size - 1) / size,
        }
    }
}

/// Reads which page of a list somebody asks for. There is none when that is written in another way than the site writes it.
pub fn read_page(query: Option<&str>) -> Option<u64> {
    let mut parameters = form_urlencoded::parse(query.unwrap_or_default().as_bytes());
    let Some((_, page)) = parameters.find(|(name, _)| name == PARAMETER) else {
        return Some(FIRST_PAGE);
    };
    let is_plain = !page.starts_with('0') && page.bytes().all(|byte| byte.is_ascii_digit());
    page.parse().ok().filter(|page| is_plain && *page <= MAX_PAGE)
}

/// How many items come before a page.
pub fn offset(page: u64, limit: u32) -> u64 {
    (page - FIRST_PAGE) * u64::from(limit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn reads_pages_like_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/iidx/page-number.json")) {
            assert_eq!(output, json!(read_page(input.as_str())), "{input}");
        }
    }

    #[test]
    fn counts_the_pages() {
        for (total, expected) in [(0, 0), (1, 1), (20, 1), (21, 2)] {
            assert_eq!(Pagination::new(1, 20, total).total_pages, expected);
        }
    }
}
