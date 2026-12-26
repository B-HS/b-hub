use std::{borrow::Cow, convert::Infallible};

use axum::{
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Path, Request},
    http::request::Parts,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::form_urlencoded;

use crate::{
    domain::Domain,
    error::AppError,
    extract::read_body,
    heavy::{self, Lane},
    javascript::text::trim,
    trip::{Checked, Fields, INVALID, Input, Result, TripError, comparable, uuid},
};

/// Users have identifiers of another form than everything else.
const MAX_USER_ID_LENGTH: usize = 36;
/// Beyond this, JavaScript does not tell whole numbers apart.
const MAX_SAFE_PAGE: u64 = 9_007_199_254_740_991;

/// The body of a request. It is read by the handler, which first makes sure that the visitor may do what it asks for.
pub struct Body(Bytes);

/// What the address of a request asks for. Nothing in it is refused, because visitors may write anything there.
pub struct Search(String);

/// The identifiers in a path. A path that cannot be read leads to nothing.
pub struct Ids<T>(pub T);

impl Body {
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.0).map_err(|_| TripError::malformed_json())
    }

    pub fn read<T: Input>(&self) -> Result<T> {
        Ok(T::read(&self.json()?)?)
    }

    /// Reads a body with a long text. Checking that takes longer than others may be kept waiting.
    pub async fn read_long<T: Input + Send + 'static>(self) -> Result<T> {
        let read = heavy::run(Domain::Trip, Lane::Shared, move || self.read());
        read.await.map_err(AppError::from)?
    }

    /// Reads the only field of a body that says whether something is so.
    pub fn flag(&self, name: &str) -> Result<bool> {
        Ok(Fields::of(&self.json()?)?.flag(name)?)
    }
}

impl<S: Send + Sync> FromRequest<S> for Body {
    type Rejection = TripError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        Ok(Self(read_body(request, state).await?))
    }
}

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Ids<T> {
    type Rejection = TripError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let ids = Path::from_request_parts(parts, state).await;
        ids.map(|Path(ids)| Self(ids)).map_err(|_| AppError::NotFound.into())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Search {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(Self(parts.uri.query().unwrap_or_default().to_owned()))
    }
}

impl Search {
    /// The value of a name. One that is named more than once has none.
    pub fn value(&self, name: &str) -> Option<Cow<'_, str>> {
        let mut values = form_urlencoded::parse(self.0.as_bytes()).filter(|(key, _)| key == name);
        let (_, value) = values.next()?;
        values.next().is_none().then_some(value)
    }

    pub fn page(&self) -> u32 {
        read_page(self.value("page").as_deref())
    }
}

/// Reads a number like `Number` in JavaScript. Pages after the last one are taken for that, however large their numbers are. All that is
/// no page is the first one.
fn read_page(page: Option<&str>) -> u32 {
    let number = page.and_then(|page| read_whole(trim(page)));
    let number = number.filter(|number| (1..=MAX_SAFE_PAGE).contains(number));
    number.map_or(1, |number| u32::try_from(number).unwrap_or(u32::MAX))
}

fn read_whole(text: &str) -> Option<u64> {
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            return u64::from_str_radix(digits, radix).ok().filter(|_| !digits.starts_with('+'));
        }
    }
    let number = text.parse::<f64>().ok().filter(|number| *number >= 0.0 && number.fract() == 0.0)?;
    // Numbers that are too large become the largest one.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it is whole and not negative")]
    Some(number as u64)
}

/// Reads the identifier of something that the server has made, in the form in which it is stored.
pub fn item_id(id: &str) -> Checked<String> {
    uuid(id).map(|id| comparable(&id))
}

pub fn check_user_id(id: &str) -> Checked<()> {
    if id.chars().count() <= MAX_USER_ID_LENGTH {
        Ok(())
    } else {
        Err(INVALID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden;

    #[test]
    fn reads_pages_like_the_original() {
        assert_eq!(read_page(None), 1);
        for (page, expected) in golden::cases(include_str!("../../../tools/compare/golden/trip/pages.json")) {
            let expected = u32::try_from(expected.as_u64().unwrap()).unwrap_or(u32::MAX);
            assert_eq!(read_page(page.as_str()), expected, "{page}");
        }
    }
}
