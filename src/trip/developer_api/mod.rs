//! What programs do with the trips of their owners. They exist already, so everything that they see keeps the form that it has.

mod detail;
mod mutation;
mod page;
mod rate;
mod replay;
mod token;

pub use mutation::{Action, Conditions, Mutation, Outcome, etag};
pub use rate::ProgramLimits;
pub use replay::{count_expired_keys, fingerprint, remove_expired_keys};
pub use token::{ApiToken, Authorized, IssuedToken, NewToken, Scope};

/// The description of the addresses, exactly as the site has always served it.
pub const DOCUMENT: &str = include_str!("openapi.json");
