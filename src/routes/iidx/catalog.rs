use axum::extract::State;
use serde::Serialize;

use crate::{
    iidx::{Catalog, CatalogSource, Iidx, IidxError, extract::IidxAdmin},
    response::Success,
};

#[derive(Serialize)]
pub struct CatalogState {
    generation: String,
}

#[derive(Serialize)]
pub struct Synced {
    source: CatalogSource,
}

pub async fn list(State(iidx): State<Iidx>) -> Result<Success<Catalog>, IidxError> {
    let catalog = iidx.catalog().await.map_err(IidxError::CatalogUnavailable)?;
    Ok(Success(catalog))
}

pub async fn state(State(iidx): State<Iidx>) -> Result<Success<CatalogState>, IidxError> {
    let generation = iidx.catalog_generation().await.map_err(IidxError::CatalogUnavailable)?;
    Ok(Success(CatalogState { generation }))
}

/// Fetches the tables now, for an administrator who does not want to wait for the daily job.
pub async fn sync(State(iidx): State<Iidx>, _: IidxAdmin) -> Result<Success<Synced>, IidxError> {
    let source = iidx.sync_catalog().await?;
    Ok(Success(Synced { source }))
}
