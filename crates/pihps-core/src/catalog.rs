//! PIHPS commodity and province catalogs.
//!
//! [`CommodityId`] and [`ProvinceId`] wrap a `&'static` reference into the catalog tables
//! below. The only way to build one is a successful lookup, so holding an id proves the
//! commodity or province exists: a typo cannot travel further into the pipeline.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::CoreError;

/// Whether a PIHPS row is a commodity group (an average) or one of its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Group,
    Item,
}

/// One row of the PIHPS commodity table.
#[derive(Debug)]
pub struct CommodityInfo {
    /// Stable snake_case id, e.g. `cabai_merah_keriting`.
    pub id: &'static str,
    /// The name exactly as PIHPS prints it (without stray whitespace).
    pub pihps_name: &'static str,
    pub level: Level,
    /// The group this row belongs to; a group is its own group.
    pub group_id: &'static str,
    /// Row number in the PIHPS table: a Roman numeral for groups, `1`, `2`, ... for items.
    pub number: &'static str,
}

const fn group(id: &'static str, pihps_name: &'static str, number: &'static str) -> CommodityInfo {
    CommodityInfo {
        id,
        pihps_name,
        level: Level::Group,
        group_id: id,
        number,
    }
}

const fn item(
    id: &'static str,
    pihps_name: &'static str,
    group_id: &'static str,
    number: &'static str,
) -> CommodityInfo {
    CommodityInfo {
        id,
        pihps_name,
        level: Level::Item,
        group_id,
        number,
    }
}

/// All PIHPS commodities in the order PIHPS prints them.
pub static COMMODITIES: [CommodityInfo; 31] = [
    group("beras", "Beras", "I"),
    item(
        "beras_kualitas_bawah_i",
        "Beras Kualitas Bawah I",
        "beras",
        "1",
    ),
    item(
        "beras_kualitas_bawah_ii",
        "Beras Kualitas Bawah II",
        "beras",
        "2",
    ),
    item(
        "beras_kualitas_medium_i",
        "Beras Kualitas Medium I",
        "beras",
        "3",
    ),
    item(
        "beras_kualitas_medium_ii",
        "Beras Kualitas Medium II",
        "beras",
        "4",
    ),
    item(
        "beras_kualitas_super_i",
        "Beras Kualitas Super I",
        "beras",
        "5",
    ),
    item(
        "beras_kualitas_super_ii",
        "Beras Kualitas Super II",
        "beras",
        "6",
    ),
    group("daging_ayam", "Daging Ayam", "II"),
    item(
        "daging_ayam_ras_segar",
        "Daging Ayam Ras Segar",
        "daging_ayam",
        "1",
    ),
    group("daging_sapi", "Daging Sapi", "III"),
    item(
        "daging_sapi_kualitas_1",
        "Daging Sapi Kualitas 1",
        "daging_sapi",
        "1",
    ),
    item(
        "daging_sapi_kualitas_2",
        "Daging Sapi Kualitas 2",
        "daging_sapi",
        "2",
    ),
    group("telur_ayam", "Telur Ayam", "IV"),
    item(
        "telur_ayam_ras_segar",
        "Telur Ayam Ras Segar",
        "telur_ayam",
        "1",
    ),
    group("bawang_merah", "Bawang Merah", "V"),
    item(
        "bawang_merah_ukuran_sedang",
        "Bawang Merah Ukuran Sedang",
        "bawang_merah",
        "1",
    ),
    group("bawang_putih", "Bawang Putih", "VI"),
    item(
        "bawang_putih_ukuran_sedang",
        "Bawang Putih Ukuran Sedang",
        "bawang_putih",
        "1",
    ),
    group("cabai_merah", "Cabai Merah", "VII"),
    item("cabai_merah_besar", "Cabai Merah Besar", "cabai_merah", "1"),
    item(
        "cabai_merah_keriting",
        "Cabai Merah Keriting",
        "cabai_merah",
        "2",
    ),
    group("cabai_rawit", "Cabai Rawit", "VIII"),
    item("cabai_rawit_hijau", "Cabai Rawit Hijau", "cabai_rawit", "1"),
    item("cabai_rawit_merah", "Cabai Rawit Merah", "cabai_rawit", "2"),
    group("minyak_goreng", "Minyak Goreng", "IX"),
    item(
        "minyak_goreng_curah",
        "Minyak Goreng Curah",
        "minyak_goreng",
        "1",
    ),
    item(
        "minyak_goreng_kemasan_bermerk_1",
        "Minyak Goreng Kemasan Bermerk 1",
        "minyak_goreng",
        "2",
    ),
    item(
        "minyak_goreng_kemasan_bermerk_2",
        "Minyak Goreng Kemasan Bermerk 2",
        "minyak_goreng",
        "3",
    ),
    group("gula_pasir", "Gula Pasir", "X"),
    item(
        "gula_pasir_kualitas_premium",
        "Gula Pasir Kualitas Premium",
        "gula_pasir",
        "1",
    ),
    item("gula_pasir_lokal", "Gula Pasir Lokal", "gula_pasir", "2"),
];

/// One Indonesian province as PIHPS names it.
#[derive(Debug)]
pub struct ProvinceInfo {
    pub id: &'static str,
    pub name: &'static str,
}

const fn province(id: &'static str, name: &'static str) -> ProvinceInfo {
    ProvinceInfo { id, name }
}

/// The 38 provinces, including the four Papua provinces created in 2022.
pub static PROVINCES: [ProvinceInfo; 38] = [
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
    province("papua_selatan", "Papua Selatan"),
    province("papua_tengah", "Papua Tengah"),
    province("papua_pegunungan", "Papua Pegunungan"),
    province("papua_barat_daya", "Papua Barat Daya"),
];

/// Lowercase, treat `_` as a space, collapse whitespace runs, trim.
fn normalise(s: &str) -> String {
    s.to_lowercase()
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Implements equality, hashing, ordering, `Display`, `Debug` and serde for an id newtype
/// by delegating to its string id. Two ids are equal exactly when their ids are equal.
macro_rules! id_newtype_impls {
    ($ty:ident) => {
        impl PartialEq for $ty {
            fn eq(&self, other: &Self) -> bool {
                self.as_str() == other.as_str()
            }
        }
        impl Eq for $ty {}
        impl Hash for $ty {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.as_str().hash(state);
            }
        }
        impl PartialOrd for $ty {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for $ty {
            fn cmp(&self, other: &Self) -> Ordering {
                self.as_str().cmp(other.as_str())
            }
        }
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
        impl fmt::Debug for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({:?})", stringify!($ty), self.as_str())
            }
        }
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let s = String::deserialize(deserializer)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

/// A commodity known to the PIHPS catalog.
#[derive(Clone, Copy)]
pub struct CommodityId(&'static CommodityInfo);

impl CommodityId {
    /// Looks up a name as PIHPS prints it, ignoring case and stray whitespace.
    pub fn from_pihps_name(name: &str) -> Result<Self, CoreError> {
        let wanted = normalise(name);
        COMMODITIES
            .iter()
            .find(|c| normalise(c.pihps_name) == wanted)
            .map(CommodityId)
            .ok_or_else(|| CoreError::UnknownCommodity(name.to_owned()))
    }

    pub fn as_str(self) -> &'static str {
        self.0.id
    }

    pub fn info(self) -> &'static CommodityInfo {
        self.0
    }
}

impl FromStr for CommodityId {
    type Err = CoreError;

    /// Parses a snake_case id such as `cabai_merah`. Use [`CommodityId::from_pihps_name`]
    /// for names as they appear in PIHPS files.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let id = s.trim();
        COMMODITIES
            .iter()
            .find(|c| c.id == id)
            .map(CommodityId)
            .ok_or_else(|| CoreError::UnknownCommodity(s.to_owned()))
    }
}

id_newtype_impls!(CommodityId);

/// A province known to the catalog.
#[derive(Clone, Copy)]
pub struct ProvinceId(&'static ProvinceInfo);

impl ProvinceId {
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
        PROVINCES
            .iter()
            .find(|p| normalise(p.id) == wanted || normalise(p.name) == wanted)
            .map(ProvinceId)
            .ok_or_else(|| CoreError::UnknownProvince {
                input: s.to_owned(),
            })
    }
}

id_newtype_impls!(ProvinceId);

/// Identifies one price series: a commodity in a province.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SeriesKey {
    pub commodity: CommodityId,
    pub province: ProvinceId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreError;
    use std::collections::HashSet;

    #[test]
    fn commodity_lookup_normalises_whitespace_and_case() {
        for s in ["Cabai Merah Keriting ", "  cabai   merah KERITING"] {
            assert_eq!(
                CommodityId::from_pihps_name(s).unwrap().as_str(),
                "cabai_merah_keriting"
            );
        }
    }

    #[test]
    fn roman_numeral_suffixes_are_distinct() {
        let i = CommodityId::from_pihps_name("Beras Kualitas Bawah I").unwrap();
        let ii = CommodityId::from_pihps_name("Beras Kualitas Bawah II").unwrap();
        assert_ne!(i, ii);
        assert_eq!(i.as_str(), "beras_kualitas_bawah_i");
        assert_eq!(ii.as_str(), "beras_kualitas_bawah_ii");
    }

    #[test]
    fn group_and_item_levels() {
        assert_eq!(
            CommodityId::from_pihps_name("Cabai Merah")
                .unwrap()
                .info()
                .level,
            Level::Group
        );
        let item = CommodityId::from_pihps_name("Cabai Merah Besar")
            .unwrap()
            .info();
        assert_eq!((item.level, item.group_id), (Level::Item, "cabai_merah"));
    }

    #[test]
    fn unknown_commodity_is_error_with_name() {
        assert!(matches!(
            CommodityId::from_pihps_name("Kopi"),
            Err(CoreError::UnknownCommodity(s)) if s == "Kopi"
        ));
    }

    #[test]
    fn catalog_shape() {
        let groups: Vec<_> = COMMODITIES
            .iter()
            .filter(|c| c.level == Level::Group)
            .collect();
        let items: Vec<_> = COMMODITIES
            .iter()
            .filter(|c| c.level == Level::Item)
            .collect();
        assert_eq!((groups.len(), items.len()), (10, 21));

        let ids: HashSet<_> = COMMODITIES.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), COMMODITIES.len(), "commodity ids must be unique");

        let group_ids: HashSet<_> = groups.iter().map(|g| g.id).collect();
        for item in &items {
            assert!(
                group_ids.contains(item.group_id),
                "{} has unknown group {}",
                item.id,
                item.group_id
            );
        }
        for group in &groups {
            assert_eq!(group.group_id, group.id, "a group is its own group");
        }
    }

    #[test]
    fn commodity_id_parses_ids_only() {
        let id: CommodityId = "cabai_merah".parse().unwrap();
        assert_eq!(id.info().pihps_name, "Cabai Merah");
        assert!(matches!(
            "Cabai Merah".parse::<CommodityId>(),
            Err(CoreError::UnknownCommodity(_))
        ));
    }

    #[test]
    fn province_accepts_id_and_display_name() {
        for s in ["jawa_barat", "Jawa Barat", " JAWA_BARAT "] {
            assert_eq!(s.parse::<ProvinceId>().unwrap().as_str(), "jawa_barat");
        }
        let diy: ProvinceId = "DI Yogyakarta".parse().unwrap();
        assert_eq!(diy.as_str(), "di_yogyakarta");
        assert_eq!(diy.name(), "DI Yogyakarta");
    }

    #[test]
    fn unknown_province_error_mentions_example() {
        let msg = "Jabar".parse::<ProvinceId>().unwrap_err().to_string();
        assert!(msg.contains("Jabar") && msg.contains("jawa_barat"), "{msg}");
    }

    #[test]
    fn province_catalog_has_38_unique_ids() {
        assert_eq!(PROVINCES.len(), 38);
        let ids: HashSet<_> = PROVINCES.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 38);
    }

    #[test]
    fn ids_serialise_as_strings() {
        let id: CommodityId = "cabai_merah".parse().unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"cabai_merah\"");
        assert_eq!(
            serde_json::from_str::<CommodityId>("\"cabai_merah\"").unwrap(),
            id
        );

        let key = SeriesKey {
            commodity: id,
            province: "papua".parse().unwrap(),
        };
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(json, r#"{"commodity":"cabai_merah","province":"papua"}"#);
        assert_eq!(serde_json::from_str::<SeriesKey>(&json).unwrap(), key);
        assert!(serde_json::from_str::<ProvinceId>("\"atlantis\"").is_err());
    }
}
