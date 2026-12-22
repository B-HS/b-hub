use garde::Validate;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::page::Problem;

/// A request like those to the API, made from what a form contains. That way the same rules apply to both.
#[derive(Default)]
pub struct Input(Map<String, Value>);

impl Input {
    /// Adds a value. Nothing becomes `null`, which clears what is stored.
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.0.insert(name.to_owned(), value.into());
        self
    }

    /// Adds a value if there is one.
    pub fn with_some(self, name: &str, value: Option<impl Into<Value>>) -> Self {
        match value {
            Some(value) => self.with(name, value),
            None => self,
        }
    }

    /// Adds a number. Other text is kept, so that it is refused later.
    pub fn with_number(self, name: &str, text: Option<&str>) -> Self {
        self.with_some(
            name,
            text.map(|text| text.parse::<i64>().map_or_else(|_| Value::from(text), Value::from)),
        )
    }

    pub fn check<T: DeserializeOwned + Validate<Context = ()>>(self) -> Result<T, Problem> {
        let request: T = serde_json::from_value(Value::Object(self.0)).map_err(|_| Problem::Validation)?;
        request.validate().map_err(|_| Problem::Validation)?;
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::extract::Patch;

    #[derive(Deserialize, Validate)]
    struct Request {
        #[garde(range(min = 1))]
        port: u16,
        #[serde(default)]
        #[garde(skip)]
        name: Patch<String>,
    }

    #[test]
    fn follows_the_rules_of_requests() {
        let port = |text| {
            Input::default()
                .with_number("port", Some(text))
                .check::<Request>()
                .map(|request| request.port)
        };
        assert_eq!(port("993"), Ok(993));
        for text in ["0", "many", "70000"] {
            assert_eq!(port(text), Err(Problem::Validation), "{text}");
        }
    }

    #[test]
    fn distinguishes_missing_values_from_cleared_ones() {
        let input = || Input::default().with("port", 1);
        let name = |input: Input| input.check::<Request>().unwrap().name;
        assert!(matches!(name(input()), Patch::Keep));
        assert!(matches!(name(input().with_some("name", None::<String>)), Patch::Keep));
        assert!(matches!(name(input().with("name", None::<String>)), Patch::Clear));
    }
}
