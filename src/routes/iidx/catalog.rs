use axum::extract::State;
use serde::Serialize;

use crate::{
    iidx::{Catalog, Iidx, IidxError},
    response::Success,
};

#[derive(Serialize)]
pub struct CatalogState {
    generation: String,
}

pub async fn list(State(iidx): State<Iidx>) -> Result<Success<Catalog>, IidxError> {
    let catalog = iidx.catalog().await.map_err(IidxError::CatalogUnavailable)?;
    Ok(Success(catalog))
}

pub async fn state(State(iidx): State<Iidx>) -> Result<Success<CatalogState>, IidxError> {
    let generation = iidx.catalog_generation().await.map_err(IidxError::CatalogUnavailable)?;
    Ok(Success(CatalogState { generation }))
}
