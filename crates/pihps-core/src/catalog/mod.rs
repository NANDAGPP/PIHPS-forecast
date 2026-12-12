//! PIHPS commodity and province catalogs.
//!
//! [`CommodityId`] and [`ProvinceId`] can only be built by a successful catalog lookup, so
//! holding one proves the commodity or province exists: a typo cannot travel further into
//! the pipeline.

mod commodity;
mod province;

use serde::{Deserialize, Serialize};

pub use commodity::{CommodityId, CommodityInfo, Level};
pub use province::ProvinceId;

/// Identifies one price series: a commodity in a province.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SeriesKey {
    pub commodity: CommodityId,
    pub province: ProvinceId,
}

/// Lowercase, treat `_` as a space, collapse whitespace runs, trim. An id and its display
/// name normalise to the same text, so either can be looked up.
fn normalise(s: &str) -> String {
    s.to_lowercase()
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_key_round_trips_through_json() {
        let key = SeriesKey {
            commodity: "cabai_merah".parse().unwrap(),
            province: "papua".parse().unwrap(),
        };
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(json, r#"{"commodity":"cabai_merah","province":"papua"}"#);
        assert_eq!(serde_json::from_str::<SeriesKey>(&json).unwrap(), key);
    }
}
