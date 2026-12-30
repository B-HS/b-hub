use serde::{Deserialize, Deserializer, de::IntoDeserializer};

/// Reads one of the names of an enum. Without this, an object with the name as its only key would be taken for it too.
pub fn deserialize_name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

/// Like [`deserialize_name`], for a field that may be `null`. One that may be missing also needs a default.
pub fn deserialize_optional_name<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    let name = Option::<String>::deserialize(deserializer)?;
    name.map(|name| T::deserialize(name.into_deserializer())).transpose()
}
