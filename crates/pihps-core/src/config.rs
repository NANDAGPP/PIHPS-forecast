//! Pipeline configuration, read from a TOML file such as `configs/default.toml`.
//!
//! Every struct rejects unknown keys (`deny_unknown_fields`): a typo like `max_fill_days`
//! fails at load time instead of silently falling back to a default.

use std::collections::HashSet;
use std::hash::Hash;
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
        let text = std::fs::read_to_string(path).map_err(|source| CoreError::ReadConfig {
            path: path.to_owned(),
            source,
        })?;
        Self::from_toml_str(&text)
    }

    /// Checks the rules serde cannot express. Messages name the offending field.
    fn validate(&self) -> Result<(), CoreError> {
        let Config {
            horizons,
            data,
            outlier,
        } = self;

        require(is_non_empty_set(horizons), || {
            "horizons must be non-empty and unique".to_owned()
        })?;
        require(data.max_ffill_days > 0, || {
            "data.max_ffill_days must be at least 1".to_owned()
        })?;
        require(is_non_empty_set(&data.commodities), || {
            "data.commodities must be non-empty and unique".to_owned()
        })?;
        for commodity in &data.commodities {
            require(commodity.info().level == data.model_level, || {
                format!(
                    "data.commodities contains {commodity}, which is not at model_level {:?}",
                    data.model_level
                )
            })?;
        }
        require(outlier.window >= 3 && outlier.window % 2 == 1, || {
            format!(
                "outlier.window must be odd and at least 3, got {}",
                outlier.window
            )
        })?;
        require(outlier.k.is_finite() && outlier.k > 0.0, || {
            format!("outlier.k must be positive and finite, got {}", outlier.k)
        })
    }
}

fn require(condition: bool, message: impl FnOnce() -> String) -> Result<(), CoreError> {
    if condition {
        Ok(())
    } else {
        Err(CoreError::InvalidConfig(message()))
    }
}

fn is_non_empty_set<T: Eq + Hash>(values: &[T]) -> bool {
    let unique: HashSet<_> = values.iter().collect();
    !values.is_empty() && unique.len() == values.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = include_str!("../../../configs/default.toml");

    fn error_after_replacing(from: &str, to: &str) -> String {
        assert!(
            DEFAULT.contains(from),
            "default.toml no longer contains {from:?}"
        );
        Config::from_toml_str(&DEFAULT.replace(from, to))
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn default_config_is_valid() {
        let config = Config::from_toml_str(DEFAULT).unwrap();
        assert_eq!(config.horizons, Horizon::all());
        assert_eq!(config.data.max_ffill_days, 14);
        assert_eq!(config.data.min_history_days, 365);
        assert_eq!(config.data.model_level, Level::Group);
        assert_eq!(config.data.commodities.len(), 4);
        assert_eq!((config.outlier.window, config.outlier.k), (15, 5.0));
    }

    #[test]
    fn invalid_values_are_rejected_by_name() {
        let horizons = "horizons = [1, 7, 14, 28]";
        let commodities = r#"["beras", "cabai_merah", "bawang_merah", "minyak_goreng"]"#;
        for (from, to, named) in [
            ("max_ffill_days", "max_fill_days", "max_fill_days"),
            (
                "max_ffill_days = 14",
                "max_ffill_days = 0",
                "max_ffill_days",
            ),
            (horizons, "horizons = []", "horizons"),
            (horizons, "horizons = [7, 7]", "horizons"),
            (horizons, "horizons = [30]", "30"),
            ("window = 15", "window = 14", "window"),
            ("window = 15", "window = 1", "window"),
            ("k = 5.0", "k = 0.0", "outlier.k"),
            ("k = 5.0", "k = inf", "outlier.k"),
            ("k = 5.0", "k = nan", "outlier.k"),
            (commodities, "[]", "commodities"),
            (commodities, r#"["beras", "beras"]"#, "commodities"),
            (
                commodities,
                r#"["cabai_merah_keriting"]"#,
                "cabai_merah_keriting",
            ),
            (commodities, r#"["kopi"]"#, "kopi"),
        ] {
            let message = error_after_replacing(from, to);
            assert!(message.contains(named), "{to}: {message}");
            assert!(message.starts_with("invalid config"), "{to}: {message}");
        }
    }

    #[test]
    fn unreadable_file_is_named() {
        let message = Config::load(Path::new("no/such.toml"))
            .unwrap_err()
            .to_string();
        assert!(message.contains("no/such.toml"), "{message}");
    }
}
