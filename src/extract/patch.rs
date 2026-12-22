use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A field of a partial update, where leaving it out means something else than sending `null`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Patch<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

impl<T> Patch<T> {
    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Set(value) => Some(value),
            Self::Keep | Self::Clear => None,
        }
    }

    pub fn or_keep(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Keep => current,
            Self::Clear => None,
            Self::Set(value) => Some(value),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Option::deserialize(deserializer)?.map_or(Self::Clear, Self::Set))
    }
}

/// Fields that were kept are left out with `skip_serializing_if = "Patch::is_keep"`.
impl<T: Serialize> Serialize for Patch<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value().serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Changes {
        #[serde(default)]
        count: Patch<i32>,
    }

    #[test]
    fn tells_missing_fields_from_null() {
        for (body, expected) in [
            ("{}", Patch::Keep),
            (r#"{"count":null}"#, Patch::Clear),
            (r#"{"count":2}"#, Patch::Set(2)),
        ] {
            assert_eq!(serde_json::from_str::<Changes>(body).unwrap().count, expected);
        }
        assert_eq!(Patch::Keep.or_keep(Some(1)), Some(1));
        assert_eq!(Patch::Clear.or_keep(Some(1)), None);
    }
}
