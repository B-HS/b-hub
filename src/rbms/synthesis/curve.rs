use super::{random::Random, spec::Shape};

/// The curve is read in steps of half a second.
const STEP_US: f64 = 500_000.0;
/// Densities are taken over two seconds.
const WINDOW_STEPS: usize = 4;
const NOISE_DEVIATION: f64 = 0.2;
/// How much a point moves together with the one before it.
const NOISE_CORRELATION: f64 = 0.5;
/// The sum of so many draws is close enough to a normal distribution, and the same on every machine.
const NORMAL_DRAWS: usize = 12;
const LOWEST_POINT: f64 = 0.3;
const MIN_VARIATION: f64 = 0.16;
const MAX_VARIATION: f64 = 0.19;
const PART_SAMPLES: usize = 10;
const PEAK_OVER_MEDIAN: f64 = 1.45;
const PEAK_STEPS: usize = 3;
/// Keeps the noise apart from the generators of the sections.
const SEED_SALT: u32 = 0x85eb_ca6b;
const BODY_PERCENTILE: f64 = 0.9;
/// The largest part of the time in which a section may be too coarse for the curve.
const MAX_CLIPPED_SHARE: f64 = 0.1;
const SOLVE_ROUNDS: usize = 60;
const SEARCH_HEADROOM: f64 = 4.0;

impl Shape {
    fn points(self) -> [f64; 12] {
        match self {
            Self::Flat => [0.96, 0.99, 1.02, 1.03, 1.02, 1.01, 1.0, 0.96, 0.96, 0.98, 1.0, 1.06],
            Self::Rising => [0.52, 0.63, 0.82, 0.99, 1.09, 1.12, 1.14, 1.11, 1.1, 1.14, 1.16, 1.2],
            Self::Dip => [1.03, 0.97, 0.76, 0.62, 0.71, 0.92, 1.01, 1.09, 1.14, 1.17, 1.22, 1.35],
            Self::FrontDip => [1.1, 1.16, 1.18, 1.04, 0.7, 0.56, 0.63, 0.89, 1.07, 1.17, 1.21, 1.3],
        }
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// Finds the first value, from the smallest on, with which the weights reach a share of all of them.
fn weighted_percentile(values: &[f64], weights: &[f64], share: f64) -> f64 {
    let mut order: Vec<_> = (0..values.len()).collect();
    order.sort_by(|left, right| values[*left].total_cmp(&values[*right]));
    let total: f64 = weights.iter().sum();
    let mut gathered = 0.0;
    let found = order.iter().find(|index| {
        gathered += weights[**index];
        gathered >= share * total
    });
    found.or(order.last()).map_or(0.0, |index| values[*index])
}

/// Finds the density that nine of ten notes do not exceed.
pub fn body_percentile(mut densities: Vec<f64>) -> f64 {
    densities.sort_by(f64::total_cmp);
    let rank = (BODY_PERCENTILE * densities.len() as f64).ceil() as usize;
    densities.get(rank.saturating_sub(1)).copied().unwrap_or(0.0)
}

pub fn noise_seed(seed: u32) -> u32 {
    seed ^ SEED_SALT
}

fn draw_normal(random: &mut Random) -> f64 {
    (0..NORMAL_DRAWS).map(|_| random.draw()).sum::<f64>() - NORMAL_DRAWS as f64 * 0.5
}

/// Reads between the points, each of which lies in the middle of its part.
fn value_at(points: &[f64], position: f64) -> f64 {
    let at = position - 0.5;
    if at <= 0.0 {
        return points[0];
    }
    if at >= (points.len() - 1) as f64 {
        return points[points.len() - 1];
    }
    let low = at.floor() as usize;
    points[low] + (points[low + 1] - points[low]) * (at - low as f64)
}

/// How much the parts of the curve differ from each other.
fn variation(points: &[f64]) -> f64 {
    let parts: Vec<_> = (0..points.len())
        .map(|part| {
            let samples = (0..PART_SAMPLES).map(|sample| value_at(points, part as f64 + (sample as f64 + 0.5) / PART_SAMPLES as f64));
            mean(&samples.collect::<Vec<_>>())
        })
        .collect();
    let average = mean(&parts);
    let squares: Vec<_> = parts.iter().map(|part| (part - average) * (part - average)).collect();
    mean(&squares).sqrt() / average
}

/// Moves the points of a shape by noise, keeps their mean at 1 and holds how much they vary to what real charts do.
fn draw_points(shape: Shape, noise_seed: u32) -> Vec<f64> {
    let mut random = Random::new(noise_seed);
    let innovation = NOISE_DEVIATION * (1.0 - NOISE_CORRELATION * NOISE_CORRELATION).sqrt();
    let mut previous = None;
    let raw: Vec<_> = shape
        .points()
        .into_iter()
        .map(|point| {
            let draw = draw_normal(&mut random);
            let noise = previous.map_or(NOISE_DEVIATION * draw, |previous| NOISE_CORRELATION * previous + innovation * draw);
            previous = Some(noise);
            LOWEST_POINT.max(point + noise)
        })
        .collect();
    let raw_mean = mean(&raw);
    let normal: Vec<_> = raw.into_iter().map(|point| point / raw_mean).collect();
    let spread = variation(&normal);
    let scale = if spread > 0.0 {
        spread.clamp(MIN_VARIATION, MAX_VARIATION) / spread
    } else {
        1.0
    };
    normal
        .into_iter()
        .map(|point| LOWEST_POINT.max(1.0 + (point - 1.0) * scale))
        .collect()
}

/// Lifts the highest steps to a short peak, which real charts have, unless there is one.
fn add_peak(values: &mut [f64]) {
    let peak = weighted_percentile(values, values, 0.5) * PEAK_OVER_MEDIAN;
    let highest = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if highest >= peak {
        return;
    }
    let highest_step = values.iter().position(|value| *value == highest).unwrap_or_default();
    let first = highest_step.min(values.len().saturating_sub(PEAK_STEPS));
    let peak_steps = first..first + PEAK_STEPS;
    for (step, value) in values.iter_mut().enumerate() {
        if peak_steps.contains(&step) {
            *value = peak;
        } else if step + 1 == peak_steps.start || step == peak_steps.end {
            *value = value.max(f64::midpoint(*value, peak));
        }
    }
}

/// How dense the body of a chart is at each time, compared to its mean.
pub struct Curve {
    pub from_us: f64,
    to_us: f64,
    values: Vec<f64>,
}

/// What a section makes of the density that the curve asks for.
pub struct Limit {
    /// The most that can be laid.
    pub ceiling: f64,
    pub modulation: f64,
}

/// The mean density of a body, and the largest one that keeps the shape of the curve.
pub struct Mean {
    pub value: f64,
    pub max: f64,
}

struct Step {
    factor: f64,
    limit: Limit,
    length_us: f64,
}

impl Curve {
    pub fn new(shape: Shape, noise_seed: u32, from_us: f64, to_us: f64) -> Self {
        let points = draw_points(shape, noise_seed);
        let span = (to_us - from_us).max(1.0);
        let part_us = span / points.len() as f64;
        let steps = (span / STEP_US).ceil().max(1.0) as usize;
        let mut values: Vec<_> = (0..steps)
            .map(|step| value_at(&points, ((step as f64 + 0.5) * STEP_US) / part_us))
            .collect();
        add_peak(&mut values);
        Self { from_us, to_us, values }
    }

    pub fn factor_at(&self, time_us: f64) -> f64 {
        let step = ((time_us - self.from_us) / STEP_US).floor().max(0.0) as usize;
        self.values[step.min(self.values.len() - 1)]
    }

    /// Finds the mean with which nine of ten notes do not exceed the target.
    pub fn solve_mean(&self, limit_at: impl Fn(f64) -> Limit, target: f64) -> Mean {
        let steps: Vec<_> = (0..)
            .zip(&self.values)
            .map(|(step, factor)| {
                let from_us = self.from_us + f64::from(step) * STEP_US;
                Step {
                    factor: *factor,
                    limit: limit_at(from_us + 0.5 * STEP_US),
                    length_us: STEP_US.min(self.to_us - from_us).max(0.0),
                }
            })
            .collect();
        let percentile = |mean: f64| {
            let densities: Vec<_> = steps
                .iter()
                .map(|step| (mean * step.factor).min(step.limit.ceiling) * step.limit.modulation)
                .collect();
            let weights: Vec<_> = densities
                .iter()
                .zip(&steps)
                .map(|(density, step)| density * step.length_us)
                .collect();
            weighted_percentile(&windowed(&densities), &weights, BODY_PERCENTILE)
        };
        let lowest_factor = self.values.iter().copied().fold(f64::INFINITY, f64::min);
        let (mut low, mut high) = (0.0, (target / lowest_factor) * SEARCH_HEADROOM);
        for _ in 0..SOLVE_ROUNDS {
            let middle = f64::midpoint(low, high);
            if percentile(middle) < target {
                low = middle;
            } else {
                high = middle;
            }
        }
        let max = max_mean(&steps);
        Mean { value: high.min(max), max }
    }
}

/// Finds the mean at which the sections cut off as much of the curve as they may.
fn max_mean(steps: &[Step]) -> f64 {
    let mut by_headroom: Vec<_> = steps
        .iter()
        .map(|step| (step.limit.ceiling / step.factor, step.length_us))
        .collect();
    by_headroom.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    let body_us: f64 = steps.iter().map(|step| step.length_us).sum();
    let mut cut_us = 0.0;
    let kept = by_headroom.iter().find(|(_, length_us)| {
        cut_us += length_us;
        cut_us > MAX_CLIPPED_SHARE * body_us
    });
    kept.map_or(f64::INFINITY, |(ratio, _)| *ratio)
}

/// Averages each step with its neighbours. The two at the ends of the window lie in it by half.
fn windowed(densities: &[f64]) -> Vec<f64> {
    let reach = WINDOW_STEPS / 2;
    (0..densities.len())
        .map(|step| {
            let (mut sum, mut total) = (0.0, 0.0);
            for tap in 0..=WINDOW_STEPS {
                let density = (step + tap).checked_sub(reach).and_then(|at| densities.get(at));
                if let Some(density) = density {
                    let weight = if tap == 0 || tap == WINDOW_STEPS { 0.5 } else { 1.0 };
                    sum += density * weight;
                    total += weight;
                }
            }
            sum / total
        })
        .collect()
}
