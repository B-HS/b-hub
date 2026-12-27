use std::{error::Error, time::Duration};

use axum::response::{IntoResponse, Response};

use crate::error::{AppError, Invalid, retry_locked};

/// When it makes sense to try the storage again.
const STORAGE_PAUSE: Duration = Duration::from_secs(5);

pub type Result<T, E = TripError> = std::result::Result<T, E>;

/// Why the application does not do what was asked. The site translates the sentences, which are keys of its messages.
#[derive(Debug)]
pub struct TripError {
    cause: AppError,
    /// The code and the sentence, where the usual ones of the cause say too little.
    wording: Option<(&'static str, &'static str)>,
}

impl TripError {
    /// Refuses with the usual code and a sentence of its own.
    pub fn new(cause: AppError, message: &'static str) -> Self {
        let code = usual_wording(&cause).map_or("INTERNAL_ERROR", |(code, _)| code);
        Self {
            cause,
            wording: Some((code, message)),
        }
    }

    /// Refuses with a code of its own.
    pub fn worded(cause: AppError, code: &'static str, message: &'static str) -> Self {
        Self {
            cause,
            wording: Some((code, message)),
        }
    }

    /// The code that the answer has.
    pub fn code(&self) -> &'static str {
        let wording = self.wording.or_else(|| usual_wording(&self.cause));
        wording.map_or_else(|| self.cause.code(), |(code, _)| code)
    }

    pub fn not_found(message: &'static str) -> Self {
        Self::new(AppError::NotFound, message)
    }

    pub fn trip_not_found() -> Self {
        Self::not_found("error.tripNotFound")
    }

    pub fn invalid(message: &'static str) -> Self {
        Self::new(AppError::invalid(message), message)
    }

    /// The body is no JSON at all.
    pub fn malformed_json() -> Self {
        Self {
            cause: AppError::invalid("the body is not JSON"),
            wording: Some(("MALFORMED_JSON", "error.invalidJson")),
        }
    }

    /// Somebody who is signed in, but has not agreed to the terms and picked a name yet.
    pub fn profile_required() -> Self {
        Self {
            cause: AppError::Forbidden,
            wording: Some(("PROFILE_REQUIRED", "error.forbidden")),
        }
    }

    pub fn consent_required() -> Self {
        Self {
            cause: AppError::Forbidden,
            wording: Some(("CONSENT_REQUIRED", "error.forbidden")),
        }
    }

    /// Comes from a page that is not one of the site.
    pub fn foreign_origin() -> Self {
        Self {
            cause: AppError::Forbidden,
            wording: Some(("ORIGIN_NOT_ALLOWED", "ORIGIN_NOT_ALLOWED")),
        }
    }

    pub fn uploads_not_configured() -> Self {
        Self {
            cause: AppError::ServiceNotConfigured,
            wording: Some(("UPLOAD_NOT_CONFIGURED", "error.uploadNotConfigured")),
        }
    }

    pub fn storage_unavailable() -> Self {
        Self {
            cause: AppError::ServiceUnavailable(STORAGE_PAUSE),
            wording: Some(("FILE_STORAGE_UNAVAILABLE", "error.fileStorageUnavailable")),
        }
    }

    pub fn too_many_uploads() -> Self {
        Self::new(AppError::RateLimitExceeded, "error.uploadRateLimited")
    }

    pub fn internal(message: &'static str, reason: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self::new(AppError::InternalError(reason.into()), message)
    }

    #[cfg(test)]
    pub fn message(&self) -> &'static str {
        self.wording.or_else(|| usual_wording(&self.cause)).unwrap().1
    }
}

impl From<AppError> for TripError {
    fn from(cause: AppError) -> Self {
        Self { cause, wording: None }
    }
}

/// For work that is recorded and not answered.
impl From<TripError> for AppError {
    fn from(error: TripError) -> Self {
        error.cause
    }
}

impl From<sqlx::Error> for TripError {
    fn from(error: sqlx::Error) -> Self {
        AppError::from(error).into()
    }
}

impl IntoResponse for TripError {
    fn into_response(self) -> Response {
        match self.wording {
            Some((code, message)) => self.cause.answer_as(code, message),
            None => answer(self.cause),
        }
    }
}

/// Words a failure for the site, which translates the sentence by its key.
pub fn answer(error: AppError) -> Response {
    match usual_wording(&error) {
        Some((code, message)) => error.answer_as(code, message),
        None => error.into_response(),
    }
}

fn usual_wording(error: &AppError) -> Option<(&'static str, &'static str)> {
    Some(match error {
        AppError::Unauthorized => ("UNAUTHORIZED", "error.unauthorized"),
        AppError::Forbidden => ("FORBIDDEN", "error.forbidden"),
        AppError::NotFound => ("NOT_FOUND", "error.notFound"),
        AppError::MethodNotAllowed => ("METHOD_NOT_ALLOWED", "error.notFound"),
        AppError::ValidationError(Invalid { .. }) => ("VALIDATION_ERROR", "error.invalidInput"),
        AppError::PreconditionFailed => ("PRECONDITION_FAILED", "error.staleResource"),
        AppError::PreconditionRequired => ("PRECONDITION_REQUIRED", "error.ifMatchRequired"),
        AppError::PayloadTooLarge => ("PAYLOAD_TOO_LARGE", "error.requestTooLarge"),
        AppError::RateLimitExceeded => ("RATE_LIMITED", "error.rateLimited"),
        AppError::ServiceNotConfigured => ("SERVICE_NOT_CONFIGURED", "error.internal"),
        AppError::ServiceUnavailable(_) => ("SERVICE_UNAVAILABLE", "error.internal"),
        AppError::InternalError(_) => ("INTERNAL_ERROR", "error.internal"),
        _ => return None,
    })
}

/// Runs a transaction again when another one was in its way. `run` has to start the transaction itself.
pub async fn retry<T, F>(run: impl Fn() -> F) -> Result<T>
where
    F: Future<Output = Result<T>>,
{
    retry_locked(|| {
        let outcome = run();
        async move { separate(outcome.await) }
    })
    .await?
}

/// Sets failures of the database apart from what the application refuses, which stays the same however often it is tried.
fn separate<T>(outcome: Result<T>) -> sqlx::Result<Result<T>> {
    match outcome {
        Err(TripError {
            cause: AppError::InternalError(source),
            wording,
        }) => match source.downcast::<sqlx::Error>() {
            Ok(error) => Err(*error),
            Err(source) => Ok(Err(TripError {
                cause: AppError::InternalError(source),
                wording,
            })),
        },
        outcome => Ok(outcome),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::read_failure;

    #[tokio::test]
    async fn answers_in_its_own_words() {
        for (error, expected) in [
            (AppError::Unauthorized, (401, "UNAUTHORIZED", "error.unauthorized")),
            (AppError::Forbidden, (403, "FORBIDDEN", "error.forbidden")),
            (AppError::NotFound, (404, "NOT_FOUND", "error.notFound")),
            (AppError::MethodNotAllowed, (405, "METHOD_NOT_ALLOWED", "error.notFound")),
            (AppError::invalid("on purpose"), (400, "VALIDATION_ERROR", "error.invalidInput")),
            (AppError::PreconditionFailed, (412, "PRECONDITION_FAILED", "error.staleResource")),
            (
                AppError::PreconditionRequired,
                (428, "PRECONDITION_REQUIRED", "error.ifMatchRequired"),
            ),
            (AppError::PayloadTooLarge, (413, "PAYLOAD_TOO_LARGE", "error.requestTooLarge")),
            (AppError::RateLimitExceeded, (429, "RATE_LIMITED", "error.rateLimited")),
            (AppError::ServiceNotConfigured, (503, "SERVICE_NOT_CONFIGURED", "error.internal")),
            (
                AppError::ServiceUnavailable(Duration::from_secs(1)),
                (503, "SERVICE_UNAVAILABLE", "error.internal"),
            ),
            (
                AppError::InternalError("on purpose".into()),
                (500, "INTERNAL_ERROR", "error.internal"),
            ),
        ] {
            let (status, code, message) = read_failure(answer(error)).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }

    #[tokio::test]
    async fn says_more_where_the_usual_words_are_not_enough() {
        for (error, expected) in [
            (TripError::trip_not_found(), (404, "NOT_FOUND", "error.tripNotFound")),
            (TripError::invalid("error.slugTaken"), (400, "VALIDATION_ERROR", "error.slugTaken")),
            (TripError::malformed_json(), (400, "MALFORMED_JSON", "error.invalidJson")),
            (TripError::foreign_origin(), (403, "ORIGIN_NOT_ALLOWED", "ORIGIN_NOT_ALLOWED")),
            (
                TripError::uploads_not_configured(),
                (503, "UPLOAD_NOT_CONFIGURED", "error.uploadNotConfigured"),
            ),
            (
                TripError::storage_unavailable(),
                (503, "FILE_STORAGE_UNAVAILABLE", "error.fileStorageUnavailable"),
            ),
            (TripError::too_many_uploads(), (429, "RATE_LIMITED", "error.uploadRateLimited")),
            (TripError::profile_required(), (403, "PROFILE_REQUIRED", "error.forbidden")),
            (TripError::consent_required(), (403, "CONSENT_REQUIRED", "error.forbidden")),
            (
                TripError::internal("error.slugGenerateFailed", "on purpose"),
                (500, "INTERNAL_ERROR", "error.slugGenerateFailed"),
            ),
            (sqlx::Error::PoolTimedOut.into(), (500, "INTERNAL_ERROR", "error.internal")),
        ] {
            let (status, code, message) = read_failure(error.into_response()).await;
            assert_eq!((status, code.as_str(), message.as_str()), expected);
        }
    }

    #[test]
    fn sets_failures_of_the_database_apart() {
        assert!(matches!(
            separate::<()>(Err(sqlx::Error::PoolTimedOut.into())),
            Err(sqlx::Error::PoolTimedOut)
        ));
        assert!(matches!(separate::<()>(Err(TripError::trip_not_found())), Ok(Err(_))));
        assert!(matches!(
            separate::<()>(Err(TripError::internal("error.internal", "other"))),
            Ok(Err(_))
        ));
        assert!(matches!(separate(Ok(1)), Ok(Ok(1))));
    }
}
