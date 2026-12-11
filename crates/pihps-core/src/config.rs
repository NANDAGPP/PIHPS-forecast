//! Pipeline configuration, read from a TOML file such as `configs/default.toml`.
//!
//! Every struct rejects unknown keys (`deny_unknown_fields`): a typo like `max_fill_days`
//! fails at load time instead of silently falling back to a default.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{CommodityId, CoreError, Horizon, Level};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub horizons: Vec<Horizon>,
    pub data: DataConfig,
    pub outlier: OutlierConfig,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataConfig {
    pub raw_dir: PathBuf,
    pub processed_path: PathBuf,
    /// Longest gap, in calendar days, bridged by carrying the last price forward.
    pub max_ffill_days: u32,
    /// Series with less history are excluded from training.
    pub min_history_days: u32,
    /// Which PIHPS rows are modelled: group averages or individual items.
    pub model_level: Level,
    pub commodities: Vec<CommodityId>,
}

/// Hampel filter settings for typo detection on log price.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutlierConfig {
    /// Rolling window length in observations; odd so the window is centred.
    pub window: usize,
    /// Threshold in units of the (scaled) median absolute deviation.
    pub k: f64,
}

impl Config {
    pub fn from_toml_str(text: &str) -> Result<Self, CoreError> {
        let config: Config = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    pub fn load(path: &Path) -> Result<Self, CoreError> {
        Self::from_toml_str(&std::fs::read_to_string(path)?)
    }

    /// Checks the rules serde cannot express. Messages name the offending field.
    fn validate(&self) -> Result<(), CoreError> {
        let invalid = |msg: String| Err(CoreError::InvalidConfig(msg));

        if self.horizons.is_empty() {
            return invalid("horizons must not be empty".into());
        }
        let unique: HashSet<_> = self.horizons.iter().collect();
        if unique.len() != self.horizons.len() {
            return invalid("horizons must not contain duplicates".into());
        }
        if self.data.max_ffill_days == 0 {
            return invalid("data.max_ffill_days must be at least 1".into());
        }
        if self.outlier.window < 3 || self.outlier.window.is_multiple_of(2) {
            return invalid(format!(
                "outlier.window must be odd and at least 3, got {}",
                self.outlier.window
            ));
        }
        if self.outlier.k.is_nan() || self.outlier.k <= 0.0 {
            return invalid(format!(
                "outlier.k must be positive, got {}",
                self.outlier.k
            ));
        }
        if self.data.commodities.is_empty() {
            return invalid("data.commodities must not be empty".into());
        }
        for c in &self.data.commodities {
            if c.info().level != self.data.model_level {
                return invalid(format!(
                    "data.commodities contains {c}, which is not at model_level {:?}",
                    self.data.model_level
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreError, Horizon, Level};
    use std::path::Path;

    fn default_text() -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs/default.toml"),
        )
        .unwrap()
    }

    #[test]
    fn default_toml_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs/default.toml");
        let c = Config::load(&path).unwrap();
        assert_eq!(c.horizons, Horizon::all());
        assert_eq!(
            (c.data.max_ffill_days, c.outlier.window, c.outlier.k),
            (7, 15, 5.0)
        );
        assert_eq!(c.data.min_history_days, 365);
        assert_eq!(c.data.model_level, Level::Group);
        assert!(
            c.data
                .commodities
                .iter()
                .any(|c| c.as_str() == "cabai_merah")
        );
    }

    #[test]
    fn unknown_key_is_rejected() {
        let bad = default_text().replace("max_ffill_days", "max_fill_days");
        let msg = Config::from_toml_str(&bad).unwrap_err().to_string();
        assert!(msg.contains("max_fill_days"), "{msg}");
    }

    #[test]
    fn unsupported_horizon_rejected() {
        let bad = default_text().replace("horizons = [1, 7, 14, 28]", "horizons = [30]");
        let msg = Config::from_toml_str(&bad).unwrap_err().to_string();
        assert!(msg.contains("30"), "{msg}");
    }

    #[test]
    fn even_outlier_window_rejected() {
        let bad = default_text().replace("window = 15", "window = 14");
        assert!(matches!(
            Config::from_toml_str(&bad),
            Err(CoreError::InvalidConfig(m)) if m.contains("window")
        ));
    }

    #[test]
    fn commodity_level_mismatch_rejected() {
        let bad = default_text().replace(
            r#"commodities = ["beras", "cabai_merah", "bawang_merah", "minyak_goreng"]"#,
            r#"commodities = ["cabai_merah_keriting"]"#,
        );
        assert!(matches!(
            Config::from_toml_str(&bad),
            Err(CoreError::InvalidConfig(m)) if m.contains("cabai_merah_keriting")
        ));
    }

    #[test]
    fn zero_ffill_and_duplicate_horizons_rejected() {
        let zero = default_text().replace("max_ffill_days = 7", "max_ffill_days = 0");
        assert!(matches!(
            Config::from_toml_str(&zero),
            Err(CoreError::InvalidConfig(_))
        ));
        let dup = default_text().replace("horizons = [1, 7, 14, 28]", "horizons = [7, 7]");
        assert!(matches!(
            Config::from_toml_str(&dup),
            Err(CoreError::InvalidConfig(_))
        ));
    }

    #[test]
    fn missing_file_is_io_error() {
        assert!(matches!(
            Config::load(Path::new("/nonexistent/pihps.toml")),
            Err(CoreError::Io(_))
        ));
    }
}
