use std::{collections::BTreeMap, str::FromStr};

use serde_json::Value;
use takumi::prelude::Style;

/// The properties that badges may change, under the names that scripts use.
const PROPERTIES: [&str; 31] = [
    "color",
    "backgroundColor",
    "fontSize",
    "fontWeight",
    "fontFamily",
    "padding",
    "paddingTop",
    "paddingRight",
    "paddingBottom",
    "paddingLeft",
    "margin",
    "marginTop",
    "marginRight",
    "marginBottom",
    "marginLeft",
    "borderRadius",
    "border",
    "borderColor",
    "borderWidth",
    "textAlign",
    "letterSpacing",
    "lineHeight",
    "opacity",
    "gap",
    "display",
    "alignItems",
    "justifyContent",
    "width",
    "height",
    "maxWidth",
    "maxHeight",
];
/// Properties whose numbers are not lengths.
const WITHOUT_UNIT: [&str; 3] = ["fontWeight", "lineHeight", "opacity"];

/// Accepts `#fff`, `#ffffff` and the names of colors.
pub fn is_color(text: &str, _: &()) -> garde::Result {
    let is_valid = match text.strip_prefix('#') {
        Some(digits) => matches!(digits.len(), 3 | 6) && digits.bytes().all(|digit| digit.is_ascii_hexdigit()),
        None => is_color_name(text),
    };
    if !is_valid {
        return Err(garde::Error::new("must be a hex color or the name of a color"));
    }
    Ok(())
}

fn is_color_name(text: &str) -> bool {
    const KEYWORDS: [&str; 6] = ["currentcolor", "inherit", "initial", "unset", "revert", "revert-layer"];
    let name = text.to_lowercase();
    name.bytes().all(|byte| byte.is_ascii_lowercase())
        && !KEYWORDS.contains(&name.as_str())
        && Style::from_str(&format!("color: {name}")).is_ok()
}

/// Reads declarations from a JSON object. Everything that is not allowed or not understood is left out.
pub fn from_json(text: &str) -> Style {
    let declarations: BTreeMap<String, Value> = serde_json::from_str(text).unwrap_or_default();
    let declarations: Vec<_> = declarations
        .iter()
        .filter(|(property, _)| PROPERTIES.contains(&property.as_str()))
        .filter_map(|(property, value)| declaration(property, value))
        .filter(|declaration| Style::from_str(declaration).is_ok())
        .collect();
    declarations.join(";").parse().unwrap_or_default()
}

fn declaration(property: &str, value: &Value) -> Option<String> {
    let value = match value {
        Value::Number(number) if WITHOUT_UNIT.contains(&property) => number.to_string(),
        Value::Number(number) => format!("{number}px"),
        Value::String(text) if !text.contains([';', '{', '}']) => text.clone(),
        _ => return None,
    };
    let mut name = String::with_capacity(property.len() + 2);
    for char in property.chars() {
        if char.is_ascii_uppercase() {
            name.push('-');
        }
        name.push(char.to_ascii_lowercase());
    }
    Some(format!("{name}: {value}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn accepts_colors() {
        for color in ["#fff", "#A1b2C3", "red", "RebeccaPurple", "transparent"] {
            assert!(is_color(color, &()).is_ok(), "{color}");
        }
        for color in ["", "#ffff", "#ggg", "rgb(0, 0, 0)", "nocolor", "inherit", "currentColor", "red;"] {
            assert!(is_color(color, &()).is_err(), "{color}");
        }
    }

    #[test]
    fn writes_declarations() {
        for (property, value, expected) in [
            ("borderRadius", json!(4), Some("border-radius: 4px")),
            ("lineHeight", json!(1.5), Some("line-height: 1.5")),
            ("padding", json!("1px 2px"), Some("padding: 1px 2px")),
            ("padding", json!("1px; color: red"), None),
            ("padding", json!(null), None),
        ] {
            assert_eq!(declaration(property, &value).as_deref(), expected);
        }
    }
}
