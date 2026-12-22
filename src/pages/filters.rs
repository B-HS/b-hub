use chrono::TimeDelta;
use url::form_urlencoded;

use crate::time::Timestamp;

const DATE_LENGTH: usize = 10;

/// The parameters in the address of a page. Values that make no sense are treated as missing.
#[derive(Default)]
pub struct Filters(Vec<(String, String)>);

/// Which part of a list to show.
#[derive(Clone, Copy)]
pub struct Paging {
    pub page: u32,
    pub size: u32,
}

impl Paging {
    pub fn offset(self) -> u64 {
        u64::from(self.page - 1) * u64::from(self.size)
    }
}

impl Filters {
    pub fn parse(query: Option<&str>) -> Self {
        Self(form_urlencoded::parse(query.unwrap_or_default().as_bytes()).into_owned().collect())
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        let (_, value) = self.0.iter().find(|(key, _)| key == name)?;
        Some(value.as_str()).filter(|value| !value.is_empty())
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        self.text(name)?.trim().parse().ok().filter(|number| *number != 0)
    }

    /// Reads the number that identifies something.
    pub fn id(&self, name: &str) -> Option<i32> {
        self.text(name)?.trim().parse().ok().filter(|id| *id > 0)
    }

    /// Makes sure that a parameter is one of the choices, the first of which is the default.
    pub fn restrict(&mut self, name: &str, choices: &[&str]) {
        if self.text(name).is_some_and(|value| choices.contains(&value)) {
            return;
        }
        self.0.retain(|(key, _)| key != name);
        if let Some(default) = choices.first() {
            self.0.push((name.to_owned(), (*default).to_owned()));
        }
    }

    /// Reads `y` or `true`, and `n` or `false`.
    pub fn choice(&self, name: &str) -> Option<bool> {
        match self.text(name)? {
            "y" | "true" => Some(true),
            "n" | "false" => Some(false),
            _ => None,
        }
    }

    pub fn since(&self, name: &str) -> Option<Timestamp> {
        self.text(name)?.parse().ok()
    }

    /// Reads the end of a range. Days include everything that happened on them.
    pub fn until(&self, name: &str) -> Option<Timestamp> {
        let text = self.text(name)?;
        let time: Timestamp = text.parse().ok()?;
        Some(if text.len() == DATE_LENGTH {
            time + TimeDelta::days(1) - TimeDelta::milliseconds(1)
        } else {
            time
        })
    }

    pub fn paging(&self, default_size: u32, max_size: u32) -> Paging {
        let number = |name| self.text(name).and_then(|text| text.trim().parse::<i64>().ok());
        let limit = |number: i64, min: u32, max: u32| u32::try_from(number.clamp(min.into(), max.into())).unwrap_or(min);
        Paging {
            page: limit(number("page").unwrap_or(1), 1, u32::MAX),
            size: limit(number("size").unwrap_or(default_size.into()), 5, max_size),
        }
    }

    /// Creates the address of a page with some of these parameters.
    pub fn address(&self, path: &str, names: &[&str], paging: Paging) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        for name in names {
            if let Some(value) = self.text(name) {
                query.append_pair(name, value);
            }
        }
        query.append_pair("size", &paging.size.to_string());
        query.append_pair("page", &paging.page.to_string());
        format!("{path}?{}", query.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_values_that_make_no_sense() {
        let filters = Filters::parse(Some("q=&status=abc&page=-3&size=9999&hidden=maybe&from=someday"));
        assert_eq!(filters.text("q"), None);
        assert_eq!(filters.number("status"), None);
        assert_eq!(filters.choice("hidden"), None);
        assert_eq!(filters.since("from"), None);
        let paging = filters.paging(20, 100);
        assert_eq!((paging.page, paging.size, paging.offset()), (1, 100, 0));
    }

    #[test]
    fn includes_the_last_day() {
        let filters = Filters::parse(Some("from=2026-01-02&to=2026-01-02&exact=2026-01-02T03:04"));
        assert_eq!(filters.since("from").unwrap().to_string(), "2026-01-02T00:00:00.000Z");
        assert_eq!(filters.until("to").unwrap().to_string(), "2026-01-02T23:59:59.999Z");
        assert_eq!(filters.until("exact").unwrap().to_string(), "2026-01-02T03:04:00.000Z");
    }

    #[test]
    fn keeps_filters_in_addresses() {
        let filters = Filters::parse(Some("q=a%26b&role=&page=3"));
        let address = filters.address("/admin/users", &["q", "role"], filters.paging(20, 100));
        assert_eq!(address, "/admin/users?q=a%26b&size=20&page=3");
    }
}
