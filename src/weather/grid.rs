//! The Lambert conformal conic projection that the weather service uses for its 5 km grid.

use std::{
    f64::consts::{FRAC_PI_2, FRAC_PI_4, PI},
    sync::LazyLock,
};

const EARTH_RADIUS_KM: f64 = 6_371.008_77;
const CELL_KM: f64 = 5.0;
const STANDARD_LATITUDES: (f64, f64) = (30.0, 60.0);
const ORIGIN: Coordinates = Coordinates {
    latitude: 38.0,
    longitude: 126.0,
};
const ORIGIN_CELL: Grid = Grid { x: 43, y: 136 };

static PROJECTION: LazyLock<Projection> = LazyLock::new(Projection::new);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grid {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coordinates {
    pub latitude: f64,
    pub longitude: f64,
}

struct Projection {
    exponent: f64,
    scale: f64,
    origin_radius: f64,
}

fn half_angle_tangent(latitude: f64) -> f64 {
    (FRAC_PI_4 + latitude.to_radians() / 2.0).tan()
}

impl Projection {
    fn new() -> Self {
        let (first, second) = STANDARD_LATITUDES;
        let exponent =
            (first.to_radians().cos() / second.to_radians().cos()).ln() / (half_angle_tangent(second) / half_angle_tangent(first)).ln();
        let scale = EARTH_RADIUS_KM / CELL_KM * half_angle_tangent(first).powf(exponent) * first.to_radians().cos() / exponent;
        Self {
            exponent,
            scale,
            origin_radius: scale / half_angle_tangent(ORIGIN.latitude).powf(exponent),
        }
    }
}

impl From<Coordinates> for Grid {
    #[allow(clippy::cast_possible_truncation)]
    fn from(coordinates: Coordinates) -> Self {
        let projection = &*PROJECTION;
        let radius = projection.scale / half_angle_tangent(coordinates.latitude).powf(projection.exponent);
        let turn = (coordinates.longitude - ORIGIN.longitude).to_radians();
        let theta = (turn + PI).rem_euclid(2.0 * PI) - PI;
        let theta = theta * projection.exponent;
        Self {
            x: (radius * theta.sin() + f64::from(ORIGIN_CELL.x) + 0.5).floor() as i32,
            y: (projection.origin_radius - radius * theta.cos() + f64::from(ORIGIN_CELL.y) + 0.5).floor() as i32,
        }
    }
}

impl From<Grid> for Coordinates {
    fn from(grid: Grid) -> Self {
        let projection = &*PROJECTION;
        let x = f64::from(grid.x - ORIGIN_CELL.x);
        let y = projection.origin_radius - f64::from(grid.y - ORIGIN_CELL.y);
        let radius = x.hypot(y);
        let latitude = 2.0 * (projection.scale / radius).powf(projection.exponent.recip()).atan() - FRAC_PI_2;
        Self {
            latitude: latitude.to_degrees(),
            longitude: (x.atan2(y) / projection.exponent).to_degrees() + ORIGIN.longitude,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_known_places() {
        let seoul = Coordinates {
            latitude: 37.563_569_444_444_4,
            longitude: 126.980_008_333_333,
        };
        assert_eq!(Grid::from(seoul), Grid { x: 60, y: 127 });
        let jeju = Coordinates {
            latitude: 33.485_694_444_444_4,
            longitude: 126.500_333_333_333,
        };
        assert_eq!(Grid::from(jeju), Grid { x: 52, y: 38 });
    }

    #[test]
    fn returns_to_the_same_cell() {
        for (x, y) in [(43, 136), (60, 127), (149, 253), (1, 1), (98, 76)] {
            let grid = Grid { x, y };
            assert_eq!(Grid::from(Coordinates::from(grid)), grid);
        }
    }
}
