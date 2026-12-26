//! The ranks that players earn with courses. Bundle S4 writes this.

use std::collections::HashMap;

use serde::Serialize;

use super::{Rbms, error::Result};

/// A dan that others see next to a player.
#[derive(Clone, Debug, Serialize)]
pub struct DisplayedDan {
    pub system: &'static str,
    /// The name of the system.
    pub name: &'static str,
    /// Starts with `A-` when the dan was earned with assistance, because older versions of the game only show the label.
    pub label: String,
    pub assisted: bool,
}

impl Rbms {
    /// The dans that accounts show, by the id of the account. Until this is written nobody shows any.
    #[allow(clippy::unused_async, reason = "bundle S4 reads the database here")]
    pub async fn displayed_dans(&self, _account_ids: &[&str]) -> Result<HashMap<String, Vec<DisplayedDan>>> {
        Ok(HashMap::new())
    }
}
