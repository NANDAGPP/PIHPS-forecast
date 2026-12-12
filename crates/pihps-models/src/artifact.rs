//! What training leaves behind for the forecasting service.

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use pihps_core::files::replace_atomically;
use pihps_core::{CommodityId, Horizon};
use serde::{Deserialize, Serialize};

use crate::{ModelError, ShrunkModel};

/// What to add to a predicted log change to get the ends of its interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Offsets {
    /// The share of outcomes the interval should contain, such as 0.8.
    pub level: f64,
    pub lower: f64,
    pub upper: f64,
}

/// The model that serves one commodity and horizon.
#[derive(Serialize, Deserialize)]
pub struct Artifact {
    pub commodity: CommodityId,
    pub horizon: Horizon,
    /// The last day whose prices the model has seen.
    pub trained_until: NaiveDate,
    pub model: ShrunkModel,
    pub intervals: Vec<Offsets>,
}

/// All serving models, in one file, so that they can never come from different runs.
#[derive(Serialize, Deserialize)]
pub struct Artifacts {
    /// Identifies the processed data the models were trained on.
    pub data_sha256: String,
    pub models: Vec<Artifact>,
}

impl Artifacts {
    pub fn save(&self, path: &Path) -> Result<(), ModelError> {
        replace_atomically(path, |file| Ok(serde_json::to_writer(file, self)?))
            .map_err(|source| file_error(path, source))
    }

    pub fn load(path: &Path) -> Result<Self, ModelError> {
        let json = fs::read_to_string(path).map_err(|source| file_error(path, source))?;
        serde_json::from_str(&json).map_err(|source| file_error(path, source.into()))
    }
}

fn file_error(path: &Path, source: std::io::Error) -> ModelError {
    ModelError::File {
        path: path.to_owned(),
        source,
    }
}
