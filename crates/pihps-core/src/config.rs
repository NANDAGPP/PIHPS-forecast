//! Pipeline configuration, read from a TOML file such as `configs/default.toml`.
//!
//! Every struct rejects unknown keys (`deny_unknown_fields`): a typo like `max_fill_days`
//! fails at load time instead of silently falling back to a default.

use std::collections::HashSet;
use std::hash::Hash;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{CommodityId, CoreError, Horizon, Level};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub horizons: Vec<Horizon>,
    pub data: DataConfig,
    pub outlier: OutlierConfig,
    pub holiday: HolidayConfig,
    pub models: ModelsConfig,
    pub evaluation: EvaluationConfig,
    pub output: OutputConfig,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataConfig {
    pub raw_dir: PathBuf,
    pub processed_path: PathBuf,
    /// Longest gap, in calendar days, bridged by carrying the last price forward.
    pub max_ffill_days: u32,
    /// The items to model. Groups are not allowed: the raw data does not contain them.
    pub commodities: Vec<CommodityId>,
}

/// Typo detection: a price is compared with the median of the observed prices before it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutlierConfig {
    /// How many previous observed prices the median covers.
    pub window: usize,
    /// A price more than this many times above or below the median is an outlier.
    pub max_ratio: f64,
}

/// Detection of holidays on which PIHPS repeated the previous prices.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HolidayConfig {
    /// A province is only judged on days when it reports at least this many items.
    pub min_items: usize,
    /// Share of reporting provinces that must repeat every price for the day to count.
    pub min_province_share: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelsConfig {
    pub ridge_alpha: f64,
    /// How many days before the training cutoff decide the shrinkage towards naive.
    pub shrinkage_days: u32,
    pub gbm: GbmConfig,
}

/// Gradient boosting settings. They are fixed in advance, never tuned on test data.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GbmConfig {
    pub trees: usize,
    pub learning_rate: f32,
    pub max_depth: usize,
    /// Fewest training rows in a leaf.
    pub min_leaf_weight: f32,
    pub l2: f32,
}

/// Walk-forward evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationConfig {
    /// Days between the first usable origin and the first cutoff.
    pub initial_train_days: u32,
    pub refit_every_days: u32,
    /// Days of past out-of-sample errors used to build prediction intervals.
    pub calibration_days: u32,
    pub interval_levels: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputConfig {
    pub reports_dir: PathBuf,
    pub artifacts_path: PathBuf,
    /// One file per day on which forecasts were logged.
    pub predictions_dir: PathBuf,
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
            holiday,
            models,
            evaluation,
            output: _,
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
            require(commodity.info().level == Level::Item, || {
                format!("data.commodities contains {commodity}, which is a group, not an item")
            })?;
        }
        require(outlier.window > 0, || {
            "outlier.window must be at least 1".to_owned()
        })?;
        require(
            outlier.max_ratio.is_finite() && outlier.max_ratio > 1.0,
            || {
                format!(
                    "outlier.max_ratio must be finite and above 1, got {}",
                    outlier.max_ratio
                )
            },
        )?;
        let item_count = CommodityId::items().count();
        require((1..=item_count).contains(&holiday.min_items), || {
            format!(
                "holiday.min_items must be between 1 and {item_count}, got {}",
                holiday.min_items
            )
        })?;
        let share = holiday.min_province_share;
        require(share > 0.0 && share <= 1.0, || {
            format!("holiday.min_province_share must be above 0 and at most 1, got {share}")
        })?;
        models.validate()?;
        evaluation.validate()
    }
}

impl ModelsConfig {
    fn validate(&self) -> Result<(), CoreError> {
        let gbm = &self.gbm;
        for (name, valid) in [
            ("models.ridge_alpha", is_positive(self.ridge_alpha)),
            ("models.shrinkage_days", self.shrinkage_days > 0),
            ("models.gbm.trees", gbm.trees > 0),
            (
                "models.gbm.learning_rate",
                is_positive(gbm.learning_rate.into()),
            ),
            ("models.gbm.max_depth", gbm.max_depth > 0),
            (
                "models.gbm.min_leaf_weight",
                is_positive(gbm.min_leaf_weight.into()),
            ),
            ("models.gbm.l2", gbm.l2.is_finite() && gbm.l2 >= 0.0),
        ] {
            require(valid, || format!("{name} is out of range"))?;
        }
        Ok(())
    }
}

impl EvaluationConfig {
    fn validate(&self) -> Result<(), CoreError> {
        for (name, days) in [
            ("initial_train_days", self.initial_train_days),
            ("refit_every_days", self.refit_every_days),
            ("calibration_days", self.calibration_days),
        ] {
            require(days > 0, || format!("evaluation.{name} must be at least 1"))?;
        }
        let levels = &self.interval_levels;
        let valid = levels.iter().all(|level| *level > 0.0 && *level < 1.0);
        require(valid && !levels.is_empty(), || {
            "evaluation.interval_levels must be non-empty and between 0 and 1".to_owned()
        })
    }
}

fn is_positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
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
        assert_eq!(config.data.commodities.len(), 4);
        assert_eq!((config.outlier.window, config.outlier.max_ratio), (15, 4.0));
        assert_eq!(config.holiday.min_items, 10);
        assert_eq!(config.holiday.min_province_share, 0.5);
    }

    #[test]
    fn invalid_values_are_rejected_by_name() {
        let horizons = "horizons = [1, 7, 14, 28]";
        let commodities = r#"[
    "beras_kualitas_medium_i",
    "cabai_merah_keriting",
    "bawang_merah_ukuran_sedang",
    "minyak_goreng_kemasan_bermerk_1",
]"#;
        let share = "min_province_share = 0.5";
        for (from, to, named) in [
            ("max_ffill_days", "max_fill_days", "max_fill_days"),
            (
                "max_ffill_days = 14",
                "max_ffill_days = 0",
                "max_ffill_days",
            ),
            (
                "max_ffill_days = 14",
                "max_ffill_days = 14\nmin_history_days = 365",
                "min_history_days",
            ),
            (horizons, "horizons = []", "horizons"),
            (horizons, "horizons = [7, 7]", "horizons"),
            (horizons, "horizons = [30]", "30"),
            ("window = 15", "window = 0", "window"),
            ("max_ratio = 4.0", "max_ratio = 1.0", "outlier.max_ratio"),
            ("max_ratio = 4.0", "max_ratio = inf", "outlier.max_ratio"),
            ("max_ratio = 4.0", "max_ratio = nan", "outlier.max_ratio"),
            ("min_items = 10", "min_items = 0", "holiday.min_items"),
            ("min_items = 10", "min_items = 22", "holiday.min_items"),
            (
                share,
                "min_province_share = 0.0",
                "holiday.min_province_share",
            ),
            (
                share,
                "min_province_share = 1.5",
                "holiday.min_province_share",
            ),
            (
                share,
                "min_province_share = nan",
                "holiday.min_province_share",
            ),
            ("ridge_alpha = 100.0", "ridge_alpha = -1.0", "ridge_alpha"),
            ("trees = 300", "trees = 0", "trees"),
            ("l2 = 1.0", "l2 = nan", "l2"),
            (
                "calibration_days = 365",
                "calibration_days = 0",
                "calibration_days",
            ),
            ("[0.8, 0.95]", "[0.8, 1.0]", "interval_levels"),
            ("[0.8, 0.95]", "[]", "interval_levels"),
            (commodities, "[]", "commodities"),
            (
                commodities,
                r#"["cabai_rawit_merah", "cabai_rawit_merah"]"#,
                "commodities",
            ),
            (commodities, r#"["cabai_merah"]"#, "cabai_merah"),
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
