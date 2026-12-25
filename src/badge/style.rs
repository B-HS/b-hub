use std::str::FromStr;

use serde_json::{Map, Value};
use takumi::prelude::Style;

/// The properties that badges may change.
const PROPERTIES: [&str; 82] = [
    "color",
    "background",
    "background-color",
    "background-image",
    "background-position",
    "background-repeat",
    "background-size",
    "font-size",
    "font-weight",
    "font-family",
    "text-align",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-style",
    "text-shadow",
    "text-transform",
    "letter-spacing",
    "line-height",
    "-webkit-text-stroke",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "border",
    "border-top",
    "border-top-color",
    "border-top-style",
    "border-top-width",
    "border-right",
    "border-right-color",
    "border-right-style",
    "border-right-width",
    "border-bottom",
    "border-bottom-color",
    "border-bottom-style",
    "border-bottom-width",
    "border-left",
    "border-left-color",
    "border-left-style",
    "border-left-width",
    "border-color",
    "border-style",
    "border-width",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
    "display",
    "flex-direction",
    "flex-wrap",
    "align-items",
    "justify-content",
    "gap",
    "row-gap",
    "column-gap",
    "box-sizing",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "opacity",
    "box-shadow",
    "transform",
    "transform-origin",
    "filter",
    "clip-path",
    "mask-image",
];
/// Properties whose numbers are not lengths.
const WITHOUT_UNIT: [&str; 3] = ["font-weight", "line-height", "opacity"];
/// A value can list any number of shadows, gradients and filters, and each of them takes time to draw.
const MAX_VALUE_LENGTH: usize = 500;
const MAX_FUNCTIONS: usize = 8;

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

pub fn may_change(property: &str) -> bool {
    PROPERTIES.contains(&property)
}

/// Whether a value or a class makes the picture depend on a file. An escaped name of a function would hide that.
pub fn names_a_file(text: &str) -> bool {
    text.contains('\\') || text.to_ascii_lowercase().contains("url(")
}

/// Reads declarations from a JSON object. Everything that is not allowed or not understood is left out.
pub fn from_json(text: &str) -> Style {
    let declarations: Map<String, Value> = serde_json::from_str(text).unwrap_or_default();
    let declarations: Vec<_> = declarations
        .iter()
        .filter_map(|(property, value)| declaration(property, value))
        .filter(|declaration| Style::from_str(declaration).is_ok())
        .collect();
    declarations.join(";").parse().unwrap_or_default()
}

/// Returns the name that style sheets use for a property. Scripts have another one, such as `backgroundColor`.
fn css_name(property: &str) -> String {
    let mut name = String::with_capacity(property.len() + 2);
    for char in property.chars() {
        if char.is_ascii_uppercase() {
            name.push('-');
        }
        name.push(char.to_ascii_lowercase());
    }
    name
}

/// Whether a value or a class is short enough to be drawn soon.
pub fn is_simple(value: &str) -> bool {
    value.len() <= MAX_VALUE_LENGTH && value.matches('(').count() <= MAX_FUNCTIONS
}

fn declaration(property: &str, value: &Value) -> Option<String> {
    let name = css_name(property);
    if !may_change(&name) {
        return None;
    }
    let value = match value {
        Value::Number(number) if WITHOUT_UNIT.contains(&name.as_str()) => number.to_string(),
        Value::Number(number) => format!("{number}px"),
        Value::String(text) if !text.contains([';', '{', '}']) && !names_a_file(text) && is_simple(text) => text.clone(),
        _ => return None,
    };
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
            ("background-color", json!("red"), Some("background-color: red")),
            ("WebkitTextStroke", json!("1px red"), Some("-webkit-text-stroke: 1px red")),
            ("borderTopWidth", json!(2), Some("border-top-width: 2px")),
            ("textDecorationLine", json!("underline"), Some("text-decoration-line: underline")),
            ("background", json!("URL(https://example.test/a.png)"), None),
            ("background", json!("\\75rl(https://example.test/a.png)"), None),
            (
                "filter",
                json!("blur(1px) ".repeat(8)),
                Some(&*format!("filter: {}", "blur(1px) ".repeat(8))),
            ),
            ("filter", json!("blur(1px) ".repeat(9)), None),
            ("boxShadow", json!("0 0 9px red,".repeat(50)), None),
            ("zIndex", json!(1), None),
        ] {
            assert_eq!(declaration(property, &value).as_deref(), expected);
        }
    }
}
