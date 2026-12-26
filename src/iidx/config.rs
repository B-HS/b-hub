use std::str::FromStr;

use url::Url;

use crate::{
    config::{ConfigError, optional},
    storage::StorageConfig,
};

const EXTENSION_SCHEME: &str = "chrome-extension://";
const EXTENSION_ID_LENGTH: usize = 32;

/// The settings of this application. All of them are optional, so that only what needs a missing one is unavailable. The hub starts
/// without the application when one of them cannot be read.
#[derive(Default)]
pub struct IidxConfig {
    /// Where visitors find the application. Addresses are made with it, because requests can claim any host.
    pub public_url: Option<Url>,
    /// Where uploaded pictures are, which is not where the hub keeps its own.
    pub storage: Option<StorageConfig>,
    pub extension_origins: ExtensionOrigins,
}

/// The browser extensions that may hand records over themselves. The published one does not need this, because a page of the site does it
/// for that one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionOrigins(Vec<String>);

#[derive(Debug)]
pub struct InvalidOrigin;

/// Reads a list with commas in it.
impl FromStr for ExtensionOrigins {
    type Err = InvalidOrigin;

    fn from_str(list: &str) -> Result<Self, InvalidOrigin> {
        let origins = list.split(',').map(str::trim).filter(|origin| !origin.is_empty());
        let origins = origins.map(|origin| {
            let id = origin.strip_prefix(EXTENSION_SCHEME).ok_or(InvalidOrigin)?;
            let is_id = id.len() == EXTENSION_ID_LENGTH && id.bytes().all(|letter| matches!(letter, b'a'..=b'p'));
            is_id.then(|| origin.to_owned()).ok_or(InvalidOrigin)
        });
        origins.collect::<Result<_, _>>().map(Self)
    }
}

impl ExtensionOrigins {
    pub fn contain(&self, origin: &str) -> bool {
        self.0.iter().any(|known| known == origin)
    }
}

impl IidxConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            public_url: optional("IIDX_PUBLIC_URL")?,
            storage: storage(
                optional("IIDX_R2_URL")?,
                optional("IIDX_R2_ACCESS_KEY")?,
                optional("IIDX_R2_SECRET_KEY")?,
            )?,
            extension_origins: optional("IIDX_EXTENSION_ORIGINS")?.unwrap_or_default(),
        })
    }
}

/// The address ends with the name of the bucket. Without one of the settings there is no storage, as in the original.
fn storage(
    address: Option<Url>,
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
) -> Result<Option<StorageConfig>, ConfigError> {
    let (Some(address), Some(access_key_id), Some(secret_access_key)) = (address, access_key_id, secret_access_key) else {
        return Ok(None);
    };
    let path = address.path().trim_end_matches('/');
    let (parent, bucket) = path.rsplit_once('/').unwrap_or_default();
    if bucket.is_empty() {
        return Err(ConfigError::Invalid("IIDX_R2_URL"));
    }
    let bucket = bucket.to_owned();
    let mut endpoint = address.clone();
    endpoint.set_path(parent);
    Ok(Some(StorageConfig {
        endpoint,
        access_key_id,
        secret_access_key,
        bucket,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_extensions_of_the_list() {
        let (first, second) = (
            format!("{EXTENSION_SCHEME}{}", "a".repeat(32)),
            format!("{EXTENSION_SCHEME}{}", "p".repeat(32)),
        );
        let origins: ExtensionOrigins = format!(" {first} ,,{second},").parse().unwrap();
        assert!(origins.contain(&first) && origins.contain(&second));
        for origin in ["", "null", &format!("{EXTENSION_SCHEME}{}", "b".repeat(32))] {
            assert!(!origins.contain(origin), "{origin}");
        }
        assert_eq!(" , ".parse::<ExtensionOrigins>().unwrap(), ExtensionOrigins::default());
        for list in [
            "https://iidx.example.test",
            &first[..first.len() - 1],
            &format!("{first}/"),
            &first.replace('a', "q"),
            &format!("{first},x"),
        ] {
            assert!(list.parse::<ExtensionOrigins>().is_err(), "{list}");
        }
    }

    #[test]
    fn finds_the_bucket_at_the_end_of_the_address() {
        let read = |address: &str, secret: Option<&str>| {
            let secret = secret.map(str::to_owned);
            storage(Some(address.parse().unwrap()), Some("id".to_owned()), secret)
        };
        for (address, endpoint, bucket) in [
            ("https://storage.example.test/pictures", "https://storage.example.test/", "pictures"),
            (
                "https://storage.example.test/pictures/",
                "https://storage.example.test/",
                "pictures",
            ),
            ("http://127.0.0.1:1/r2/pictures", "http://127.0.0.1:1/r2", "pictures"),
        ] {
            let found = read(address, Some("secret")).unwrap().unwrap();
            assert_eq!((found.endpoint.as_str(), found.bucket.as_str()), (endpoint, bucket));
        }
        assert!(read("https://storage.example.test", Some("secret")).is_err());
        assert!(read("https://storage.example.test/pictures", None).unwrap().is_none());
    }
}
