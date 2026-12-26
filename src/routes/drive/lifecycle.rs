use axum::extract::State;
use futures_util::FutureExt;
use serde::Serialize;
use serde_json::Value;

use crate::{
    AppState,
    domain::Domain,
    drive::Drive,
    error::Result,
    extract::PreviousScheduler,
    jobs::{DAILY, Job, to_result},
    response::Success,
    routes::jobs::run_for_previous_address,
};

pub const JOBS: [Job; 3] = [EVICT, PROMOTE, CLEAN];

const EVICT: Job = Job {
    domain: Domain::Drive,
    name: "evict-r2",
    overdue_after: DAILY,
    run: |state| async move { to_result(drive_of(&state).evict_unused().await?) }.boxed(),
    preview: |state| async move { to_result(drive_of(&state).count_unused().await?) }.boxed(),
};

const PROMOTE: Job = Job {
    domain: Domain::Drive,
    name: "auto-promote",
    overdue_after: DAILY,
    run: |state| {
        async move {
            let promoted = drive_of(&state).promote_popular().await?;
            to_result(Promoted { promoted })
        }
        .boxed()
    },
    preview: |state| {
        async move {
            let promoted = drive_of(&state).count_popular().await?;
            to_result(Promoted { promoted })
        }
        .boxed()
    },
};

const CLEAN: Job = Job {
    domain: Domain::Drive,
    name: "clean-uploads",
    overdue_after: DAILY,
    run: |state| {
        async move {
            let cleaned = drive_of(&state).clean_uploads().await?;
            to_result(Cleaned { cleaned })
        }
        .boxed()
    },
    preview: |state| {
        async move {
            let cleaned = drive_of(&state).count_abandoned_uploads().await?;
            to_result(Cleaned { cleaned })
        }
        .boxed()
    },
};

#[derive(Serialize)]
pub struct Evicted {
    evicted: usize,
}

#[derive(Serialize)]
struct Promoted {
    promoted: usize,
}

#[derive(Serialize)]
struct Cleaned {
    cleaned: usize,
}

fn drive_of(state: &AppState) -> Drive {
    state.drive.with_database(state.app_databases.jobs.clone())
}

pub async fn evict(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&EVICT, &state, &["missingOnGoogleDrive"]).await
}

/// Files are no longer stored on the machine of the upload server, so there is nothing to evict from there.
pub async fn evict_local(_: PreviousScheduler) -> Success<Evicted> {
    Success(Evicted { evicted: 0 })
}

pub async fn promote(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&PROMOTE, &state, &[]).await
}

pub async fn clean(_: PreviousScheduler, State(state): State<AppState>) -> Result<Success<Value>> {
    run_for_previous_address(&CLEAN, &state, &[]).await
}
