use std::{collections::HashMap, str::FromStr};

use garde::Validate;
use url::form_urlencoded;

use super::BadgeDescription;
use crate::error::{AppError, Result};

/// What is used for the parameters that an address leaves out.
#[derive(Clone, Copy, Debug)]
pub enum Defaults {
    /// An address without parameters shows an example.
    Example,
    /// The size is required, and a badge without text shows only its icon.
    Blank,
}

/// The parameters of an address. When one is repeated, the first counts.
struct Parameters(HashMap<String, String>);

impl Parameters {
    fn new(query: &str) -> Self {
        let mut parameters = HashMap::new();
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            parameters.entry(name.into_owned()).or_insert_with(|| value.into_owned());
        }
        Self(parameters)
    }

    fn text(&mut self, name: &str) -> Option<String> {
        self.0.remove(name)
    }

    /// The other name of a parameter wins, even without a value.
    fn renamed(&mut self, other_name: &str, name: &str) -> Option<String> {
        self.text(other_name).or_else(|| self.text(name))
    }

    /// Finds nothing when the parameter is not a number.
    fn number(&mut self, name: &str) -> Option<i64> {
        leading_integer(&self.text(name)?)
    }

    fn side(&mut self, name: &str, default: Option<u32>) -> Result<u32> {
        let side = match self.text(name) {
            Some(text) => leading_integer(&text).map(positive),
            None => default,
        };
        side.ok_or_else(|| AppError::ValidationError(format!("{name}: a whole number is required")))
    }
}

/// Reads the number at the start of a text, such as `250` in `250px`.
fn leading_integer(text: &str) -> Option<i64> {
    let text = text.trim_start();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let length = digits.bytes().take_while(u8::is_ascii_digit).count();
    if length == 0 {
        return None;
    }
    let size = digits[..length].parse().unwrap_or(i64::MAX);
    Some(if text.starts_with('-') { -size } else { size })
}

/// Reads one of a few values, which are new and so need no patience.
fn chosen<T: FromStr>(name: &str, text: Option<String>, default: T) -> Result<T> {
    let Some(text) = text else {
        return Ok(default);
    };
    text.parse()
        .map_err(|_| AppError::ValidationError(format!("{name}: unknown value {text}")))
}

/// Numbers that do not fit become one that no rule accepts.
fn positive(number: i64) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

impl BadgeDescription {
    /// Reads the address of a badge. Many are in use already, so this accepts everything they may contain.
    pub fn from_query(query: &str, defaults: Defaults) -> Result<Self> {
        let mut parameters = Parameters::new(query);
        let example = Self::default();
        let (width, height, text) = match defaults {
            Defaults::Example => (Some(example.width), Some(example.height), example.text),
            Defaults::Blank => (None, None, String::new()),
        };
        let badge = Self {
            width: parameters.side("width", width)?,
            height: parameters.side("height", height)?,
            text: parameters.text("text").unwrap_or(text),
            font: parameters.text("font").unwrap_or(example.font),
            font_size: parameters.number("fontSize").filter(|size| *size != 0).map(positive),
            font_weight: parameters
                .number("fontWeight")
                .map_or(example.font_weight, |weight| u16::try_from(weight).unwrap_or(u16::MAX)),
            color: parameters.renamed("textColor", "color").unwrap_or(example.color),
            background_color: parameters.renamed("bgColor", "backgroundColor").unwrap_or(example.background_color),
            icon: parameters.text("icon").unwrap_or(example.icon),
            icon_url: parameters.renamed("cIcon", "iconUrl").unwrap_or(example.icon_url),
            icon_size: parameters.number("iconSize").filter(|size| *size > 0).map_or(0, positive),
            tailwind: parameters.text("tailwind").unwrap_or(example.tailwind),
            css: parameters.text("css").unwrap_or(example.css),
            format: chosen("format", parameters.text("format"), example.format)?,
            scale: chosen("scale", parameters.text("scale"), example.scale)?,
        };
        badge.validate().map_err(|report| AppError::ValidationError(report.to_string()))?;
        Ok(badge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::badge::Format;

    fn read(query: &str) -> Option<BadgeDescription> {
        BadgeDescription::from_query(query, Defaults::Example).ok()
    }

    #[test]
    fn fills_in_what_is_left_out() {
        assert_eq!(read("_t=1&foo=bar"), Some(BadgeDescription::default()));
        for query in ["", "width=250", "height=50", "width=wide&height=50"] {
            assert!(BadgeDescription::from_query(query, Defaults::Blank).is_err(), "{query}");
        }
        let blank = BadgeDescription::from_query("width=250&height=50", Defaults::Blank).unwrap();
        let expected = BadgeDescription {
            width: 250,
            height: 50,
            text: String::new(),
            ..BadgeDescription::default()
        };
        assert_eq!(blank, expected);
    }

    #[test]
    fn prefers_the_other_names() {
        let badge = read("color=red&textColor=blue&bgColor=%23000&backgroundColor=red&iconUrl=a&cIcon=").unwrap();
        assert_eq!((badge.color.as_str(), badge.background_color.as_str()), ("blue", "#000"));
        assert_eq!(badge.icon_url, "");
        assert!(read("color=red&textColor=").is_none());
    }

    #[test]
    fn takes_the_first_of_repeated_parameters() {
        assert_eq!(read("text=One&text=Two").unwrap().text, "One");
    }

    #[test]
    fn reads_numbers_like_scripts_do() {
        for (text, expected) in [
            ("250", Some(250)),
            ("250px", Some(250)),
            ("250.7", Some(250)),
            (" +250", Some(250)),
            ("-5", Some(-5)),
            ("1e3", Some(1)),
            ("99999999999999999999", Some(i64::MAX)),
            ("", None),
            ("wide", None),
            ("- 5", None),
        ] {
            assert_eq!(leading_integer(text), expected, "{text}");
        }
    }

    #[test]
    fn replaces_unreadable_numbers() {
        let badge = read("fontSize=big&fontWeight=bold&iconSize=big").unwrap();
        assert_eq!(badge, BadgeDescription::default());
        assert_eq!(read("fontSize=0&iconSize=-5").unwrap(), BadgeDescription::default());
        for query in [
            "width=",
            "width=0",
            "width=-1",
            "height=4097",
            "fontSize=7",
            "fontSize=-20",
            "fontWeight=0",
            "fontWeight=99999999",
        ] {
            assert!(read(query).is_none(), "{query}");
        }
    }

    #[test]
    fn reads_the_format_and_scale() {
        let read = |query| read(query).map(|badge| (badge.format, badge.scale));
        assert_eq!(read(""), Some((Format::Png, 1)));
        assert_eq!(read("format=svg"), Some((Format::Svg, 1)));
        assert_eq!(read("format=png&scale=3"), Some((Format::Png, 3)));
        for query in ["format=webp", "format=", "scale=2x", "scale=4", "scale="] {
            assert_eq!(read(query), None, "{query}");
        }
    }
}
