use axum::extract::State;
use serde::Serialize;

use crate::{drive::Drive, error::Result, extract::Scheduler, response::Success};

#[derive(Serialize)]
pub struct Evicted {
    evicted: usize,
}

#[derive(Serialize)]
pub struct Promoted {
    promoted: usize,
}

pub async fn evict(_: Scheduler, State(drive): State<Drive>) -> Result<Success<Evicted>> {
    let evicted = drive.evict_unused().await?;
    Ok(Success(Evicted { evicted }))
}

/// Files are no longer stored on the machine of the upload server, so there is nothing to evict from there.
pub async fn evict_local(_: Scheduler) -> Success<Evicted> {
    Success(Evicted { evicted: 0 })
}

pub async fn promote(_: Scheduler, State(drive): State<Drive>) -> Result<Success<Promoted>> {
    let promoted = drive.promote_popular().await?;
    Ok(Success(Promoted { promoted }))
}
