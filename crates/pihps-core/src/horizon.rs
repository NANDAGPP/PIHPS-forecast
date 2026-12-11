//! Forecast horizons.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// A forecast horizon in days. Only the horizons the models are trained for exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Horizon(u16);

impl Horizon {
    /// One direct model is trained per supported horizon.
    pub const SUPPORTED: [u16; 4] = [1, 7, 14, 28];

    pub fn days(self) -> u16 {
        self.0
    }

    pub fn all() -> [Horizon; 4] {
        Self::SUPPORTED.map(Horizon)
    }
}

impl TryFrom<u16> for Horizon {
    type Error = CoreError;

    fn try_from(days: u16) -> Result<Self, Self::Error> {
        if Self::SUPPORTED.contains(&days) {
            Ok(Horizon(days))
        } else {
            Err(CoreError::UnsupportedHorizon(days))
        }
    }
}

impl From<Horizon> for u16 {
    fn from(h: Horizon) -> u16 {
        h.0
    }
}

impl fmt::Display for Horizon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}d", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreError;

    #[test]
    fn horizon_accepts_supported_rejects_others() {
        assert_eq!(Horizon::try_from(7).unwrap().days(), 7);
        assert!(matches!(
            Horizon::try_from(30),
            Err(CoreError::UnsupportedHorizon(30))
        ));
        let hs: Vec<Horizon> = serde_json::from_str("[1,7,14,28]").unwrap();
        assert_eq!(hs, Horizon::all());
        assert!(serde_json::from_str::<Vec<Horizon>>("[1,30]").is_err());
        assert_eq!(
            serde_json::to_string(&Horizon::all()).unwrap(),
            "[1,7,14,28]"
        );
    }
}
