use std::time::Duration;

use crate::{error::AppError, trip::TripError};

/// When it makes sense to ask a service again.
const PAUSE: Duration = Duration::from_mins(1);

/// Why a model did not do what it was asked for. The names are stored with the jobs. What the services say themselves is neither stored nor
/// logged, because they repeat parts of the key and of the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
pub enum Failure {
    #[strum(serialize = "AI_KEY_REQUIRED")]
    KeyRequired,
    #[strum(serialize = "AI_KEY_REJECTED")]
    KeyRejected,
    #[strum(serialize = "AI_MODEL_NOT_FOUND")]
    ModelNotFound,
    #[strum(serialize = "AI_PROVIDER_UNAVAILABLE")]
    ProviderUnavailable,
    #[strum(serialize = "AI_PROVIDER_TIMEOUT")]
    ProviderTimeout,
    #[strum(serialize = "AI_PROPOSAL_UNREADABLE")]
    ProposalUnreadable,
    #[strum(serialize = "AI_JOB_FAILED")]
    JobFailed,
}

impl Failure {
    /// Reads what is stored with a job. Old rows hold other texts, which only say that the job has failed.
    pub fn stored(code: &str) -> Self {
        code.parse().unwrap_or(Self::JobFailed)
    }

    pub fn code(self) -> &'static str {
        self.into()
    }

    fn message(self) -> &'static str {
        match self {
            Self::KeyRequired => "error.aiKeyRequired",
            Self::KeyRejected => "error.aiKeyRejected",
            Self::ModelNotFound => "error.aiModelNotFound",
            Self::ProviderUnavailable | Self::ProviderTimeout => "error.aiProviderUnavailable",
            Self::ProposalUnreadable => "error.aiProposalUnreadable",
            Self::JobFailed => "error.aiJobFailed",
        }
    }
}

impl From<Failure> for TripError {
    fn from(failure: Failure) -> Self {
        let cause = match failure {
            Failure::KeyRequired | Failure::KeyRejected => AppError::Forbidden,
            Failure::ModelNotFound => AppError::invalid(failure.code()),
            Failure::ProviderUnavailable | Failure::ProviderTimeout => AppError::ServiceUnavailable(PAUSE),
            Failure::ProposalUnreadable | Failure::JobFailed => AppError::InternalError(failure.code().into()),
        };
        Self::worded(cause, failure.code(), failure.message())
    }
}
