use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::kma::Observation;

const DEFAULT_SKY: i32 = 1;
const COMPASS: [&str; 16] = [
    "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW",
];
const COMPASS_STEP_DEGREES: f64 = 22.5;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentWeather {
    temperature: f64,
    humidity: i32,
    rainfall: f64,
    wind_direction: i32,
    wind_speed: f64,
    wind_u: f64,
    wind_v: f64,
    pty: i32,
    wind_direction_text: &'static str,
    pty_text: &'static str,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UltraForecast {
    fcst_date: String,
    fcst_time: String,
    temperature: f64,
    humidity: i32,
    sky: i32,
    pty: i32,
    rainfall: f64,
    lightning: f64,
    wind_direction: i32,
    wind_speed: f64,
    sky_text: &'static str,
    pty_text: &'static str,
    wind_direction_text: &'static str,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortForecast {
    fcst_date: String,
    fcst_time: String,
    temperature: Option<f64>,
    temp_min: Option<f64>,
    temp_max: Option<f64>,
    humidity: Option<i32>,
    sky: i32,
    pty: i32,
    pop: Option<i32>,
    rainfall: Option<String>,
    snowfall: Option<String>,
    wind_direction: i32,
    wind_speed: f64,
    sky_text: &'static str,
    pty_text: &'static str,
    wind_direction_text: &'static str,
    rainfall_text: String,
    snowfall_text: String,
}

/// The reported values of one moment, by category code.
struct Values<'a>(HashMap<&'a str, &'a str>);

impl Values<'_> {
    fn text(&self, category: &str) -> Option<&str> {
        self.0.get(category).copied().filter(|value| !value.is_empty())
    }

    /// Reads the number a value starts with, since some are reported with a unit.
    fn number(&self, category: &str) -> Option<f64> {
        let text = self.text(category)?.trim_start();
        let end = text
            .find(|character: char| !matches!(character, '0'..='9' | '.' | '-' | '+'))
            .unwrap_or(text.len());
        text[..end].parse().ok()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn integer(&self, category: &str) -> Option<i32> {
        self.number(category).map(|number| number as i32)
    }
}

impl CurrentWeather {
    pub fn from_observations(observations: &[Observation]) -> Self {
        let values = Values(
            observations
                .iter()
                .map(|item| (item.category.as_str(), item.obsr_value.as_str()))
                .collect(),
        );
        let number = |category| values.number(category).unwrap_or_default();
        let integer = |category| values.integer(category).unwrap_or_default();
        Self {
            temperature: number("T1H"),
            humidity: integer("REH"),
            rainfall: number("RN1"),
            wind_direction: integer("VEC"),
            wind_speed: number("WSD"),
            wind_u: number("UUU"),
            wind_v: number("VVV"),
            pty: integer("PTY"),
            wind_direction_text: compass_point(integer("VEC")),
            pty_text: precipitation(integer("PTY")),
        }
    }
}

impl UltraForecast {
    pub fn from_observations(observations: &[Observation]) -> Vec<Self> {
        by_time(observations)
            .map(|((date, time), values)| {
                let number = |category| values.number(category).unwrap_or_default();
                let integer = |category| values.integer(category).unwrap_or_default();
                let sky = values.integer("SKY").unwrap_or(DEFAULT_SKY);
                Self {
                    fcst_date: date.to_owned(),
                    fcst_time: time.to_owned(),
                    temperature: number("T1H"),
                    humidity: integer("REH"),
                    sky,
                    pty: integer("PTY"),
                    rainfall: number("RN1"),
                    lightning: number("LGT"),
                    wind_direction: integer("VEC"),
                    wind_speed: number("WSD"),
                    sky_text: sky_condition(sky),
                    pty_text: precipitation(integer("PTY")),
                    wind_direction_text: compass_point(integer("VEC")),
                }
            })
            .collect()
    }
}

impl ShortForecast {
    pub fn from_observations(observations: &[Observation]) -> Vec<Self> {
        by_time(observations)
            .map(|((date, time), values)| {
                let integer = |category| values.integer(category).unwrap_or_default();
                let text = |category| values.text(category).map(str::to_owned);
                let sky = values.integer("SKY").unwrap_or(DEFAULT_SKY);
                Self {
                    fcst_date: date.to_owned(),
                    fcst_time: time.to_owned(),
                    temperature: values.number("TMP"),
                    temp_min: values.number("TMN"),
                    temp_max: values.number("TMX"),
                    humidity: values.integer("REH"),
                    sky,
                    pty: integer("PTY"),
                    pop: values.integer("POP"),
                    rainfall: text("PCP"),
                    snowfall: text("SNO"),
                    wind_direction: integer("VEC"),
                    wind_speed: values.number("WSD").unwrap_or_default(),
                    sky_text: sky_condition(sky),
                    pty_text: short_term_precipitation(integer("PTY")),
                    wind_direction_text: compass_point(integer("VEC")),
                    rainfall_text: text("PCP").unwrap_or_else(|| "강수없음".to_owned()),
                    snowfall_text: text("SNO").unwrap_or_else(|| "적설없음".to_owned()),
                }
            })
            .collect()
    }
}

fn by_time(observations: &[Observation]) -> impl Iterator<Item = ((&str, &str), Values<'_>)> {
    let mut times: BTreeMap<_, HashMap<_, _>> = BTreeMap::new();
    for item in observations {
        let time = (item.fcst_date.as_str(), item.fcst_time.as_str());
        times
            .entry(time)
            .or_default()
            .insert(item.category.as_str(), item.fcst_value.as_str());
    }
    times.into_iter().map(|(time, values)| (time, Values(values)))
}

fn sky_condition(code: i32) -> &'static str {
    match code {
        1 => "맑음",
        3 => "구름많음",
        4 => "흐림",
        _ => "알수없음",
    }
}

fn precipitation(code: i32) -> &'static str {
    match code {
        0 => "없음",
        1 => "비",
        2 => "비/눈",
        3 => "눈",
        5 => "빗방울",
        6 => "빗방울눈날림",
        7 => "눈날림",
        _ => "알수없음",
    }
}

fn short_term_precipitation(code: i32) -> &'static str {
    match code {
        0 => "없음",
        1 => "비",
        2 => "비/눈",
        3 => "눈",
        4 => "소나기",
        _ => "알수없음",
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn compass_point(degrees: i32) -> &'static str {
    let step = (f64::from(degrees.rem_euclid(360)) / COMPASS_STEP_DEGREES).round() as usize;
    COMPASS[step % COMPASS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(category: &str, time: &str, value: &str) -> Observation {
        Observation {
            category: category.to_owned(),
            obsr_value: value.to_owned(),
            fcst_date: "20260101".to_owned(),
            fcst_time: time.to_owned(),
            fcst_value: value.to_owned(),
        }
    }

    #[test]
    fn reads_numbers_with_units_and_words() {
        let current = CurrentWeather::from_observations(&[
            observation("T1H", "", "-1.5"),
            observation("RN1", "", "강수없음"),
            observation("VEC", "", "349"),
            observation("PTY", "", "7"),
        ]);
        assert_eq!((current.temperature, current.rainfall), (-1.5, 0.0));
        assert_eq!((current.wind_direction_text, current.pty_text), ("N", "눈날림"));

        let forecast = UltraForecast::from_observations(&[observation("RN1", "0900", "1.5mm")]);
        assert_eq!((forecast[0].rainfall, forecast[0].sky_text), (1.5, "맑음"));
    }

    #[test]
    fn groups_values_by_time_and_keeps_missing_ones_empty() {
        let forecasts = ShortForecast::from_observations(&[
            observation("TMP", "0900", "3"),
            observation("TMP", "0600", "1"),
            observation("PCP", "0900", "1.0mm"),
            observation("PTY", "0900", "4"),
        ]);
        assert_eq!(
            forecasts.iter().map(|forecast| forecast.fcst_time.as_str()).collect::<Vec<_>>(),
            ["0600", "0900"]
        );
        assert_eq!(
            (forecasts[0].rainfall.as_deref(), forecasts[0].rainfall_text.as_str()),
            (None, "강수없음")
        );
        assert_eq!((forecasts[1].rainfall.as_deref(), forecasts[1].pty_text), (Some("1.0mm"), "소나기"));
        assert_eq!(forecasts[1].temp_min, None);
    }
}
