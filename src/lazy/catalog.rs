use std::sync::LazyLock;

use serde::Serialize;
use serde_json::Value;

/// When the list was last changed. It has to follow the file.
const UPDATED_AT: &str = "2026-07-17T14:39:21.000Z";

static RECIPES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../assets/lazy/catalog.json")).expect("the list of recipes is valid JSON"));

/// The recipes that every installed application comes with.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    recipes: &'static Value,
    updated_at: &'static str,
}

impl Catalog {
    pub fn read() -> Self {
        Self {
            recipes: &RECIPES,
            updated_at: UPDATED_AT,
        }
    }
}
