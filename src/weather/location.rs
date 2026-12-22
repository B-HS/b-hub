use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::grid::{Coordinates, Grid};

const LOCATIONS_JSON: &str = include_str!("locations.json");
const ETAG_LENGTH: usize = 32;
/// Places farther away than about one neighboring cell of this size are not considered near.
const CELL_DEGREES: f64 = 0.1;

static LOCATIONS: LazyLock<Locations> = LazyLock::new(Locations::load);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    code: String,
    level1: String,
    level2: Option<String>,
    level3: Option<String>,
    grid_x: i32,
    grid_y: i32,
    longitude: f64,
    latitude: f64,
}

/// Every administrative district the weather service knows.
pub struct Locations {
    items: Vec<Location>,
    search_keys: Vec<String>,
    /// The complete list as a response body, so that it is serialized only once.
    pub json: String,
    pub etag: String,
}

impl Location {
    pub fn grid(&self) -> Grid {
        Grid {
            x: self.grid_x,
            y: self.grid_y,
        }
    }

    fn search_key(&self) -> String {
        let names = [Some(&self.level1), self.level2.as_ref(), self.level3.as_ref()];
        names
            .into_iter()
            .flatten()
            .map(|name| name.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Locations {
    pub fn get() -> &'static Self {
        &LOCATIONS
    }

    fn load() -> Self {
        let items: Vec<Location> = serde_json::from_str(LOCATIONS_JSON).expect("the bundled locations are valid");
        Self {
            search_keys: items.iter().map(Location::search_key).collect(),
            json: format!(r#"{{"success":true,"data":{LOCATIONS_JSON}}}"#),
            etag: format!("\"{}\"", &hex::encode(Sha256::digest(LOCATIONS_JSON))[..ETAG_LENGTH]),
            items,
        }
    }

    /// Finds the places whose name at any level contains the keyword.
    pub fn search(&self, keyword: &str) -> impl Iterator<Item = &Location> {
        let keyword = keyword.to_lowercase();
        self.items
            .iter()
            .zip(&self.search_keys)
            .filter_map(move |(location, key)| key.contains(&keyword).then_some(location))
    }

    pub fn at(&self, grid: Grid) -> Option<&Location> {
        self.items.iter().find(|location| location.grid() == grid)
    }

    pub fn nearest(&self, target: Coordinates) -> Option<&Location> {
        let cell = |degrees: f64| (degrees / CELL_DEGREES).floor();
        let distance = |location: &Location| (location.latitude - target.latitude).hypot(location.longitude - target.longitude);
        self.items
            .iter()
            .filter(|location| {
                (cell(location.latitude) - cell(target.latitude)).abs() <= 1.0
                    && (cell(location.longitude) - cell(target.longitude)).abs() <= 1.0
            })
            .min_by(|left, right| distance(left).total_cmp(&distance(right)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_every_level() {
        let locations = Locations::get();
        assert_eq!(locations.search("서울").next().unwrap().grid(), Grid { x: 60, y: 127 });
        assert!(
            locations
                .search("종로구")
                .all(|location| location.level2.as_deref() == Some("종로구"))
        );
        assert_eq!(locations.search("없는 동네").count(), 0);
    }

    #[test]
    fn finds_only_nearby_places() {
        let locations = Locations::get();
        let seoul = Coordinates {
            latitude: 37.5636,
            longitude: 126.98,
        };
        assert_eq!(locations.nearest(seoul).unwrap().level1, "서울특별시");
        assert!(
            locations
                .nearest(Coordinates {
                    latitude: 10.0,
                    longitude: 10.0
                })
                .is_none()
        );
    }
}
