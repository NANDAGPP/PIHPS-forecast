//! The provinces PIHPS reports on.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::normalise;
use crate::CoreError;

// `id` is unique and comes first, so the derived comparisons are decided by it alone.
#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
struct ProvinceInfo {
    id: &'static str,
    name: &'static str,
}

const fn province(id: &'static str, name: &'static str) -> ProvinceInfo {
    ProvinceInfo { id, name }
}

/// Without the four provinces split from Papua in 2022: PIHPS does not report them. Should
/// it start to, ingest stops at the unknown name instead of dropping their prices.
static PROVINCES: [ProvinceInfo; 34] = [
    province("aceh", "Aceh"),
    province("sumatera_utara", "Sumatera Utara"),
    province("sumatera_barat", "Sumatera Barat"),
    province("riau", "Riau"),
    province("jambi", "Jambi"),
    province("sumatera_selatan", "Sumatera Selatan"),
    province("bengkulu", "Bengkulu"),
    province("lampung", "Lampung"),
    province("kepulauan_bangka_belitung", "Kepulauan Bangka Belitung"),
    province("kepulauan_riau", "Kepulauan Riau"),
    province("dki_jakarta", "DKI Jakarta"),
    province("jawa_barat", "Jawa Barat"),
    province("jawa_tengah", "Jawa Tengah"),
    province("di_yogyakarta", "DI Yogyakarta"),
    province("jawa_timur", "Jawa Timur"),
    province("banten", "Banten"),
    province("bali", "Bali"),
    province("nusa_tenggara_barat", "Nusa Tenggara Barat"),
    province("nusa_tenggara_timur", "Nusa Tenggara Timur"),
    province("kalimantan_barat", "Kalimantan Barat"),
    province("kalimantan_tengah", "Kalimantan Tengah"),
    province("kalimantan_selatan", "Kalimantan Selatan"),
    province("kalimantan_timur", "Kalimantan Timur"),
    province("kalimantan_utara", "Kalimantan Utara"),
    province("sulawesi_utara", "Sulawesi Utara"),
    province("sulawesi_tengah", "Sulawesi Tengah"),
    province("sulawesi_selatan", "Sulawesi Selatan"),
    province("sulawesi_tenggara", "Sulawesi Tenggara"),
    province("gorontalo", "Gorontalo"),
    province("sulawesi_barat", "Sulawesi Barat"),
    province("maluku", "Maluku"),
    province("maluku_utara", "Maluku Utara"),
    province("papua", "Papua"),
    province("papua_barat", "Papua Barat"),
];

/// A province known to the catalog.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub struct ProvinceId(&'static ProvinceInfo);

impl ProvinceId {
    /// Every province, roughly west to east.
    pub fn all() -> impl Iterator<Item = Self> {
        PROVINCES.iter().map(Self)
    }

    pub fn as_str(self) -> &'static str {
        self.0.id
    }

    /// Display name, e.g. `DI Yogyakarta`.
    pub fn name(self) -> &'static str {
        self.0.name
    }
}

impl FromStr for ProvinceId {
    type Err = CoreError;

    /// Accepts an id (`jawa_barat`) or a display name (`Jawa Barat`), ignoring case and
    /// stray whitespace, so a folder named either way resolves to the same province.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let wanted = normalise(s);
        Self::all()
            .find(|p| normalise(p.as_str()) == wanted)
            .ok_or_else(|| CoreError::UnknownProvince {
                input: s.to_owned(),
            })
    }
}

impl TryFrom<String> for ProvinceId {
    type Error = CoreError;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        id.parse()
    }
}

impl From<ProvinceId> for &'static str {
    fn from(id: ProvinceId) -> Self {
        id.as_str()
    }
}

impl fmt::Display for ProvinceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for ProvinceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ProvinceId({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn accepts_id_and_display_name() {
        for s in ["jawa_barat", "Jawa Barat", " JAWA_BARAT "] {
            assert_eq!(s.parse::<ProvinceId>().unwrap().as_str(), "jawa_barat");
        }
        let diy: ProvinceId = "DI Yogyakarta".parse().unwrap();
        assert_eq!(
            (diy.as_str(), diy.name()),
            ("di_yogyakarta", "DI Yogyakarta")
        );
    }

    #[test]
    fn id_and_name_are_interchangeable() {
        for id in ProvinceId::all() {
            assert_eq!(id.as_str().parse::<ProvinceId>().unwrap(), id);
            assert_eq!(id.name().parse::<ProvinceId>().unwrap(), id);
        }
    }

    #[test]
    fn unknown_province_error_shows_a_valid_example() {
        let message = "Jabar".parse::<ProvinceId>().unwrap_err().to_string();
        assert!(
            message.contains("Jabar") && message.contains("jawa_barat"),
            "{message}"
        );
    }

    #[test]
    fn catalog_has_the_34_reported_provinces() {
        let ids: HashSet<_> = ProvinceId::all().map(ProvinceId::as_str).collect();
        assert_eq!(ids.len(), 34);
        assert!(ids.contains("papua") && ids.contains("papua_barat"));
        for unreported in [
            "papua_selatan",
            "papua_tengah",
            "papua_pegunungan",
            "papua_barat_daya",
        ] {
            assert!(unreported.parse::<ProvinceId>().is_err(), "{unreported}");
        }
    }

    #[test]
    fn rejects_unknown_province_in_json() {
        assert!(serde_json::from_str::<ProvinceId>("\"atlantis\"").is_err());
    }
}
