use futures_util::FutureExt;
use serde::Serialize;

use crate::{
    AppState,
    domain::Domain,
    drive::Drive,
    jobs::{DAILY, Job, to_result},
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
