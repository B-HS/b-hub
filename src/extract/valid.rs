use axum::{
    body::{Bytes, HttpBody},
    extract::{FromRequest, FromRequestParts, Multipart, Path, Query, Request},
    http::{
        HeaderMap, StatusCode,
        header::{CONTENT_TYPE, COOKIE},
        request::Parts,
    },
};
use garde::Validate;
use serde::de::DeserializeOwned;

use super::reason::{self, Reason};
use crate::error::{AppError, Invalid, InvalidField, Result};

const JSON: &str = "application/json";
/// Some programs begin a text with this, which is not part of it.
pub const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

/// A JSON object body that has been deserialized and passed its `Validate` rules.
pub struct ValidJson<T>(pub T);

/// One JSON object body that was read as two types. Both find their own mistakes at the right place, which
/// `#[serde(flatten)]` cannot do.
pub struct ValidParts<A, B>(pub A, pub B);

/// The bytes of a JSON body, for endpoints that clients may also call without one.
pub struct JsonBytes(pub Bytes);

/// A form with files.
pub struct FormData(pub Multipart);

/// Query parameters that have been deserialized and passed their `Validate` rules.
pub struct ValidQuery<T>(pub T);

/// The identifier in the path of a route with a single parameter.
pub struct Id<T = i32>(pub T);

impl<T, S> FromRequest<S> for ValidJson<T>
where
    T: DeserializeOwned + Validate<Context = ()>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let body = read_body(request, state).await?;
        parse(&body).map(Self).map_err(AppError::ValidationError)
    }
}

impl<A, B, S> FromRequest<S> for ValidParts<A, B>
where
    A: DeserializeOwned + Validate<Context = ()>,
    B: DeserializeOwned + Validate<Context = ()>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let body = read_body(request, state).await?;
        parse_parts(&body).map(|(a, b)| Self(a, b)).map_err(AppError::ValidationError)
    }
}

impl<S: Send + Sync> FromRequest<S> for JsonBytes {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        read_body(request, state).await.map(Self)
    }
}

impl<S: Send + Sync> FromRequest<S> for FormData {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let form = Multipart::from_request(request, state).await;
        form.map(Self).map_err(|rejection| AppError::invalid(rejection.body_text()))
    }
}

impl<T, S> FromRequestParts<S> for ValidQuery<T>
where
    T: DeserializeOwned + Validate<Context = ()>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let Query(value) =
            Query::<T>::try_from_uri(&parts.uri).map_err(|rejection| AppError::ValidationError(reason::from_query(&rejection)))?;
        reason::check(&value).map_err(AppError::ValidationError)?;
        Ok(Self(value))
    }
}

impl<T, S> FromRequestParts<S> for Id<T>
where
    T: DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let Path(id) = Path::from_request_parts(parts, state).await.map_err(|rejection| {
            AppError::ValidationError(Invalid {
                reason: rejection.body_text(),
                fields: vec![InvalidField::new("id", Reason::InvalidFormat)],
            })
        })?;
        Ok(Self(id))
    }
}

/// Whether the body of a request may be read as JSON. Foreign sites can make browsers send any other type of content together
/// with the cookies of a user.
pub fn may_read_json(request: &Request) -> bool {
    let headers = request.headers();
    !headers.contains_key(COOKIE) || request.body().is_end_stream() || is_json(headers)
}

/// Reads a whole body, up to the limit that applies to the route.
pub async fn read_body<S: Send + Sync>(request: Request, state: &S) -> Result<Bytes> {
    if !may_read_json(&request) {
        return Err(AppError::invalid("the body must be sent as application/json"));
    }
    Bytes::from_request(request, state).await.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            AppError::PayloadTooLarge
        } else {
            AppError::invalid(rejection.body_text())
        }
    })
}

/// Whether a request says that its body is JSON.
pub fn is_json(headers: &HeaderMap) -> bool {
    let content_type = headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    let (essence, _) = content_type.split_once(';').unwrap_or((content_type, ""));
    essence.trim().eq_ignore_ascii_case(JSON)
}

/// Reads a JSON object and checks its `Validate` rules.
pub fn parse_json<T: DeserializeOwned + Validate<Context = ()>>(body: &[u8]) -> Result<T> {
    parse(body).map_err(AppError::ValidationError)
}

/// Derived `Deserialize` implementations also accept arrays in place of objects, so those are rejected first.
fn parse<T: DeserializeOwned + Validate<Context = ()>>(body: &[u8]) -> Result<T, Invalid> {
    if !body.trim_ascii_start().starts_with(b"{") {
        return Err(Invalid {
            reason: "the body must be a JSON object".to_owned(),
            fields: Vec::new(),
        });
    }
    let value = reason::from_json(body)?;
    reason::check(&value)?;
    Ok(value)
}

/// Reads both parts, so that the client hears about the mistakes in either of them at once.
fn parse_parts<A, B>(body: &[u8]) -> Result<(A, B), Invalid>
where
    A: DeserializeOwned + Validate<Context = ()>,
    B: DeserializeOwned + Validate<Context = ()>,
{
    match (parse(body), parse(body)) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Ok(_), Err(invalid)) | (Err(invalid), Ok(_)) => Err(invalid),
        (Err(mut invalid), Err(other)) => {
            if other.reason != invalid.reason {
                invalid.reason = format!("{}, {}", invalid.reason, other.reason);
            }
            let new = other.fields.into_iter().filter(|field| !invalid.fields.contains(field));
            let new: Vec<_> = new.collect();
            invalid.fields.extend(new);
            Err(invalid)
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{HeaderValue, header::AUTHORIZATION},
    };
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize, Validate)]
    #[garde(allow_unvalidated)]
    struct Named {
        #[garde(length(chars, min = 1, max = 2))]
        name: String,
    }

    #[derive(Debug, Deserialize, Validate)]
    #[garde(allow_unvalidated)]
    struct Revised {
        #[garde(range(min = 1))]
        revision: i32,
        #[garde(inner(length(chars, min = 1)))]
        name: Option<String>,
    }

    fn request(headers: &[(axum::http::HeaderName, &'static str)], body: &'static str) -> Request {
        let mut request = Request::new(Body::from(body));
        let headers = headers.iter().map(|(name, value)| (name.clone(), HeaderValue::from_static(value)));
        request.headers_mut().extend(headers);
        request
    }

    #[test]
    fn accepts_a_valid_object() {
        assert_eq!(
            parse_json::<Named>(r#" {"name":"가나","extra":1}"#.as_bytes()).unwrap().name,
            "가나"
        );
    }

    #[test]
    fn rejects_everything_else() {
        for body in [
            "",
            "null",
            r#"["가"]"#,
            "{}",
            r#"{"name":1}"#,
            r#"{"name":""}"#,
            r#"{"name":"가나다"}"#,
            "{bad",
            r#"{"name":"가"} x"#,
        ] {
            assert!(parse::<Named>(body.as_bytes()).is_err(), "{body}");
        }
    }

    #[test]
    fn names_the_mistakes_in_both_parts() {
        let paths = |body: &str| -> Vec<(String, Reason)> {
            let invalid = parse_parts::<Named, Revised>(body.as_bytes()).unwrap_err();
            invalid.fields.into_iter().map(|field| (field.path, field.reason)).collect()
        };
        let (named, revised) = parse_parts::<Named, Revised>(r#"{"name":"a","revision":1}"#.as_bytes()).unwrap();
        assert_eq!(
            (named.name, revised.revision, revised.name.as_deref()),
            ("a".to_owned(), 1, Some("a"))
        );
        assert_eq!(
            paths("{}"),
            [("name".to_owned(), Reason::Required), ("revision".to_owned(), Reason::Required)]
        );
        assert_eq!(
            paths(r#"{"name":"가나다","revision":0}"#),
            [("name".to_owned(), Reason::TooLong), ("revision".to_owned(), Reason::OutOfRange)]
        );
        assert_eq!(
            paths(r#"{"name":"","revision":1}"#),
            [("name".to_owned(), Reason::TooShort)],
            "a mistake that both find is named once"
        );
        assert_eq!(paths("{bad"), []);
    }

    #[tokio::test]
    async fn accepts_only_json_from_browsers() {
        const BODY: &str = r#"{"name":"a"}"#;
        for content_type in ["application/json", "application/json; charset=utf-8", "Application/JSON"] {
            let request = request(&[(COOKIE, "a=1"), (CONTENT_TYPE, content_type)], BODY);
            assert!(ValidJson::<Named>::from_request(request, &()).await.is_ok(), "{content_type}");
        }
        for content_type in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "multipart/form-data",
            "application/jsonp",
            "",
        ] {
            let request = request(&[(COOKIE, "a=1"), (CONTENT_TYPE, content_type)], BODY);
            let result = ValidJson::<Named>::from_request(request, &()).await;
            assert!(matches!(result, Err(AppError::ValidationError(_))), "{content_type}");
        }
        let request = request(&[(COOKIE, "a=1")], BODY);
        assert!(ValidJson::<Named>::from_request(request, &()).await.is_err());
    }

    #[tokio::test]
    async fn accepts_a_missing_body_where_it_may_be_left_out() {
        let read = async |headers: &[_], body| JsonBytes::from_request(request(headers, body), &()).await;
        for headers in [&[][..], &[(COOKIE, "a=1")], &[(COOKIE, "a=1"), (CONTENT_TYPE, "text/plain")]] {
            assert!(read(headers, "").await.is_ok_and(|JsonBytes(body)| body.is_empty()), "{headers:?}");
        }
        assert!(read(&[(COOKIE, "a=1"), (CONTENT_TYPE, JSON)], "{}").await.is_ok());
        assert!(read(&[(CONTENT_TYPE, "text/plain")], "{}").await.is_ok());
        assert!(read(&[(COOKIE, "a=1"), (CONTENT_TYPE, "text/plain")], "{}").await.is_err());
        assert!(read(&[(COOKIE, "a=1")], "{}").await.is_err());
        assert!(
            ValidJson::<Named>::from_request(request(&[(COOKIE, "a=1")], ""), &())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn refuses_forms_in_the_envelope() {
        for content_type in ["application/json", "multipart/form-data", ""] {
            let result = FormData::from_request(request(&[(CONTENT_TYPE, content_type)], ""), &()).await;
            assert!(matches!(result, Err(AppError::ValidationError(_))), "{content_type}");
        }
        let form = request(&[(CONTENT_TYPE, "multipart/form-data; boundary=a")], "--a--\r\n");
        assert!(FormData::from_request(form, &()).await.is_ok());
    }

    #[tokio::test]
    async fn accepts_any_type_of_content_from_devices() {
        const BODY: &str = r#"{"name":"a"}"#;
        for headers in [&[][..], &[(CONTENT_TYPE, "text/plain")], &[(AUTHORIZATION, "Bearer a")]] {
            let result = ValidJson::<Named>::from_request(request(headers, BODY), &()).await;
            assert!(result.is_ok(), "{headers:?}");
        }
    }
}
