//! Reads what functions of the original servers returned, for tests that compare their own results with it.

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Golden {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    input: Value,
    output: Value,
}

/// Lists the inputs with their results.
pub fn cases(file: &str) -> Vec<(Value, Value)> {
    let golden: Golden = serde_json::from_str(file).unwrap();
    assert!(!golden.cases.is_empty());
    golden.cases.into_iter().map(|case| (case.input, case.output)).collect()
}
