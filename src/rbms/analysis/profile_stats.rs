//! The statistics behind the weaknesses of a player. The steps are those of the original, so that the last digits are the same.

use std::f64::consts::PI;

use super::number::{ascending, count, float, sum};

const BETA_CF_MAX_ITERATIONS: i64 = 200;
const BETA_CF_EPSILON: f64 = 1e-12;
/// Keeps the denominators of the continued fraction away from zero.
const BETA_CF_TINY: f64 = 1e-300;

const LANCZOS_G: f64 = 7.0;
const LANCZOS_FIRST: f64 = 0.999_999_999_999_809_9;
const LANCZOS_COEFFICIENTS: [f64; 8] = [
    676.520_368_121_885_1,
    -1_259.139_216_722_402_8,
    771.323_428_777_653_1,
    -176.615_029_162_140_6,
    12.507_343_278_686_905,
    -0.138_571_095_265_720_12,
    9.984_369_578_019_572e-6,
    1.505_632_735_149_311_6e-7,
];

/// Values so close to their mean are the same value.
const CLUSTER_FLAT_TOLERANCE: f64 = 1e-12;

/// The logarithm of the gamma function above zero, by the approximation of Lanczos.
pub fn log_gamma(x: f64) -> f64 {
    if x < 0.5 {
        return (PI / (PI * x).sin()).ln() - log_gamma(1.0 - x);
    }
    let shifted = x - 1.0;
    let series = (1..).zip(LANCZOS_COEFFICIENTS).fold(LANCZOS_FIRST, |sum, (place, coefficient)| {
        sum + coefficient / (shifted + float(place))
    });
    let base = shifted + LANCZOS_G + 0.5;
    0.5 * (2.0 * PI).ln() + (shifted + 0.5) * base.ln() - base + series.ln()
}

/// The continued fraction of the incomplete beta function, by the method of Lentz.
fn beta_continued_fraction(x: f64, a: f64, b: f64) -> f64 {
    let keep_away = |value: f64| if value.abs() < BETA_CF_TINY { BETA_CF_TINY } else { value };
    let (sum, up, down) = (a + b, a + 1.0, a - 1.0);
    let mut upper = 1.0;
    let mut lower = 1.0 / keep_away(1.0 - sum * x / up);
    let mut fraction = lower;
    for step in 1..=BETA_CF_MAX_ITERATIONS {
        let place = float(step);
        let twice = 2.0 * place;
        let even = place * (b - place) * x / ((down + twice) * (a + twice));
        lower = 1.0 / keep_away(1.0 + even * lower);
        upper = keep_away(1.0 + even / upper);
        fraction *= lower * upper;
        let odd = -(a + place) * (sum + place) * x / ((a + twice) * (up + twice));
        lower = 1.0 / keep_away(1.0 + odd * lower);
        upper = keep_away(1.0 + odd / upper);
        let change = lower * upper;
        fraction *= change;
        if (change - 1.0).abs() < BETA_CF_EPSILON {
            break;
        }
    }
    fraction
}

/// The regularized incomplete beta function for `a` and `b` above zero.
pub fn regularized_incomplete_beta(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let front = (log_gamma(a + b) - log_gamma(a) - log_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_continued_fraction(x, a, b) / a
    } else {
        1.0 - front * beta_continued_fraction(1.0 - x, b, a) / b
    }
}

/// The two-sided p-value of Student's t.
pub fn two_sided_t_p_value(t: f64, df: f64) -> f64 {
    if !t.is_finite() {
        return 0.0;
    }
    regularized_incomplete_beta(df / (df + t * t), df * 0.5, 0.5).min(1.0)
}

/// What the plays of one chart say, and how much it counts.
#[derive(Clone, Copy, Debug)]
pub struct Cluster {
    pub value: f64,
    pub weight: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterTest {
    pub estimate: Option<f64>,
    pub standard_error: Option<f64>,
    pub t: Option<f64>,
    pub df: i64,
    pub p_value: f64,
}

/// Tests whether the weighted mean of some charts is zero. Without two charts that differ there is no evidence, and the p-value is 1.
pub fn cluster_robust_test(clusters: &[Cluster]) -> ClusterTest {
    let nothing = ClusterTest {
        estimate: None,
        standard_error: None,
        t: None,
        df: 0,
        p_value: 1.0,
    };
    let total_weight = sum(clusters.iter().map(|cluster| cluster.weight));
    let charts = count(clusters.len());
    if charts == 0 || total_weight <= 0.0 {
        return nothing;
    }
    let estimate = sum(clusters.iter().map(|cluster| cluster.weight * cluster.value)) / total_weight;
    let nothing = ClusterTest {
        estimate: Some(estimate),
        ..nothing
    };
    if charts < 2 {
        return nothing;
    }
    let df = charts - 1;
    let tolerance = CLUSTER_FLAT_TOLERANCE * estimate.abs().max(1.0);
    if clusters.iter().all(|cluster| (cluster.value - estimate).abs() <= tolerance) {
        return ClusterTest {
            standard_error: Some(0.0),
            df,
            ..nothing
        };
    }
    let spread = sum(clusters.iter().map(|cluster| {
        let deviation = cluster.value - estimate;
        (cluster.weight * cluster.weight) * (deviation * deviation)
    }));
    let standard_error = (float(charts) / float(df)).sqrt() * spread.sqrt() / total_weight;
    let tested = ClusterTest {
        standard_error: Some(standard_error),
        df,
        ..nothing
    };
    if standard_error <= 0.0 {
        return tested;
    }
    let t = estimate / standard_error;
    ClusterTest {
        t: Some(t),
        p_value: two_sided_t_p_value(t, float(df)),
        ..tested
    }
}

/// Whether a p-value passes among others, and the value it had to stay below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Correction {
    pub has_passed: bool,
    pub threshold: f64,
}

/// Holds the share of false discoveries among several p-values at `q`, by the method of Benjamini and Hochberg.
pub fn benjamini_hochberg(p_values: &[f64], q: f64) -> Vec<Correction> {
    let total = float(count(p_values.len()));
    let threshold = |rank: usize| float(count(rank)) / total * q;
    let mut order: Vec<usize> = (0..p_values.len()).collect();
    order.sort_by(|left, right| ascending(&p_values[*left], &p_values[*right]));
    let cutoff = (1..=order.len())
        .rev()
        .find(|rank| p_values[order[rank - 1]] <= threshold(*rank))
        .unwrap_or_default();
    let mut corrections = vec![
        Correction {
            has_passed: false,
            threshold: 0.0
        };
        p_values.len()
    ];
    for (rank, index) in (1..).zip(order) {
        corrections[index] = Correction {
            has_passed: rank <= cutoff,
            threshold: threshold(rank),
        };
    }
    corrections
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Monotone {
    Increasing,
    Decreasing,
}

/// The closest values that never go down, or never up, by pooling neighbors that do.
pub fn isotonic_regression(values: &[f64], weights: &[f64], direction: Monotone) -> Vec<f64> {
    #[derive(Clone, Copy)]
    struct Block {
        mean: f64,
        weight: f64,
        size: usize,
    }
    let sign = if direction == Monotone::Increasing { 1.0 } else { -1.0 };
    let mut blocks: Vec<Block> = Vec::new();
    for (value, weight) in values.iter().zip(weights) {
        let mut block = Block {
            mean: sign * value,
            weight: *weight,
            size: 1,
        };
        while let Some(previous) = blocks.pop_if(|previous| previous.mean > block.mean) {
            let weight = previous.weight + block.weight;
            let mean = if weight > 0.0 {
                (previous.mean * previous.weight + block.mean * block.weight) / weight
            } else {
                f64::midpoint(previous.mean, block.mean)
            };
            block = Block {
                mean,
                weight,
                size: previous.size + block.size,
            };
        }
        blocks.push(block);
    }
    blocks
        .into_iter()
        .flat_map(|block| std::iter::repeat_n(sign * block.mean, block.size))
        .collect()
}

/// A point of a fitted curve, by density.
#[derive(Clone, Copy, Debug)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
}

/// Where a curve reaches a level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    /// The first point that has reached it.
    pub index: usize,
    /// The place between that point and the one before it, on a straight line.
    pub x: f64,
}

pub fn first_crossing(points: &[CurvePoint], level: f64, direction: Monotone) -> Option<Crossing> {
    let index = points.iter().position(|point| match direction {
        Monotone::Decreasing => point.y <= level,
        Monotone::Increasing => point.y >= level,
    })?;
    let reached = points[index];
    let x = index.checked_sub(1).map_or(reached.x, |before| {
        let before = points[before];
        before.x + (before.y - level) / (before.y - reached.y) * (reached.x - before.x)
    });
    Some(Crossing { index, x })
}
