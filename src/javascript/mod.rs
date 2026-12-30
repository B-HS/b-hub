//! Rules of JavaScript that stored values and answers of the original servers follow.

mod instant;
pub mod json;
pub mod number;
pub mod text;
mod uuid;

pub use instant::is_utc_instant;
pub use uuid::is_uuid;
