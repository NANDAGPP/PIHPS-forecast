//! The PIHPS commodity table.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::normalise;
use crate::CoreError;

/// Whether a PIHPS row is a commodity group (an average) or one of its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Group,
    Item,
}

/// One row of the PIHPS commodity table.
// `id` is unique and comes first, so the derived comparisons are decided by it alone.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

/// In the order PIHPS prints them: each group, then its items.
#[rustfmt::skip] // one commodity per line reads as a table
static COMMODITIES: [CommodityInfo; 31] = [
    group("beras", "Beras", "I"),
    item("beras_kualitas_bawah_i", "Beras Kualitas Bawah I", "beras", "1"),
    item("beras_kualitas_bawah_ii", "Beras Kualitas Bawah II", "beras", "2"),
    item("beras_kualitas_medium_i", "Beras Kualitas Medium I", "beras", "3"),
    item("beras_kualitas_medium_ii", "Beras Kualitas Medium II", "beras", "4"),
    item("beras_kualitas_super_i", "Beras Kualitas Super I", "beras", "5"),
    item("beras_kualitas_super_ii", "Beras Kualitas Super II", "beras", "6"),
    group("daging_ayam", "Daging Ayam", "II"),
    item("daging_ayam_ras_segar", "Daging Ayam Ras Segar", "daging_ayam", "1"),
    group("daging_sapi", "Daging Sapi", "III"),
    item("daging_sapi_kualitas_1", "Daging Sapi Kualitas 1", "daging_sapi", "1"),
    item("daging_sapi_kualitas_2", "Daging Sapi Kualitas 2", "daging_sapi", "2"),
    group("telur_ayam", "Telur Ayam", "IV"),
    item("telur_ayam_ras_segar", "Telur Ayam Ras Segar", "telur_ayam", "1"),
    group("bawang_merah", "Bawang Merah", "V"),
    item("bawang_merah_ukuran_sedang", "Bawang Merah Ukuran Sedang", "bawang_merah", "1"),
    group("bawang_putih", "Bawang Putih", "VI"),
    item("bawang_putih_ukuran_sedang", "Bawang Putih Ukuran Sedang", "bawang_putih", "1"),
    group("cabai_merah", "Cabai Merah", "VII"),
    item("cabai_merah_besar", "Cabai Merah Besar", "cabai_merah", "1"),
    item("cabai_merah_keriting", "Cabai Merah Keriting", "cabai_merah", "2"),
    group("cabai_rawit", "Cabai Rawit", "VIII"),
    item("cabai_rawit_hijau", "Cabai Rawit Hijau", "cabai_rawit", "1"),
    item("cabai_rawit_merah", "Cabai Rawit Merah", "cabai_rawit", "2"),
    group("minyak_goreng", "Minyak Goreng", "IX"),
    item("minyak_goreng_curah", "Minyak Goreng Curah", "minyak_goreng", "1"),
    item("minyak_goreng_kemasan_bermerk_1", "Minyak Goreng Kemasan Bermerk 1", "minyak_goreng", "2"),
    item("minyak_goreng_kemasan_bermerk_2", "Minyak Goreng Kemasan Bermerk 2", "minyak_goreng", "3"),
    group("gula_pasir", "Gula Pasir", "X"),
    item("gula_pasir_kualitas_premium", "Gula Pasir Kualitas Premium", "gula_pasir", "1"),
    item("gula_pasir_lokal", "Gula Pasir Lokal", "gula_pasir", "2"),
];

/// A commodity known to the PIHPS catalog.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub struct CommodityId(&'static CommodityInfo);

impl CommodityId {
    /// Every commodity, in PIHPS table order.
    pub fn all() -> impl Iterator<Item = Self> {
        COMMODITIES.iter().map(Self)
    }

    /// The items only, without the group rows, in PIHPS table order.
    pub fn items() -> impl Iterator<Item = Self> {
        Self::all().filter(|c| c.info().level == Level::Item)
    }

    /// The code PIHPS uses for an item, `com_1` to `com_21` in table order. Groups have
    /// none, because PIHPS does not publish them through the same endpoint.
    pub fn pihps_code(self) -> Option<String> {
        let index = Self::items().position(|item| item == self)?;
        Some(format!("com_{}", index + 1))
    }

    pub fn from_pihps_code(code: &str) -> Result<Self, CoreError> {
        Self::items()
            .find(|item| item.pihps_code().as_deref() == Some(code))
            .ok_or_else(|| CoreError::UnknownItemCode(code.to_owned()))
    }

    pub fn as_str(self) -> &'static str {
        self.0.id
    }

    pub fn info(self) -> &'static CommodityInfo {
        self.0
    }

    /// For the report and the demo page. Only the modelled items have a translation; the
    /// others keep the name PIHPS prints.
    pub fn english_name(self) -> &'static str {
        match self.as_str() {
            "beras_kualitas_medium_i" => "Rice (medium I)",
            "cabai_merah_keriting" => "Curly red chili",
            "bawang_merah_ukuran_sedang" => "Shallot",
            "minyak_goreng_kemasan_bermerk_1" => "Cooking oil (branded 1)",
            _ => self.0.pihps_name,
        }
    }
}

impl FromStr for CommodityId {
    type Err = CoreError;

    /// Accepts an id (`cabai_merah`) or a name as PIHPS prints it (`Cabai Merah`),
    /// ignoring case and stray whitespace.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let wanted = normalise(s);
        Self::all()
            .find(|c| normalise(c.as_str()) == wanted)
            .ok_or_else(|| CoreError::UnknownCommodity(s.to_owned()))
    }
}

impl TryFrom<String> for CommodityId {
    type Error = CoreError;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        id.parse()
    }
}

impl From<CommodityId> for &'static str {
    fn from(id: CommodityId) -> Self {
        id.as_str()
    }
}

impl fmt::Display for CommodityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for CommodityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CommodityId({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn lookup_normalises_whitespace_and_case() {
        for name in ["Cabai Merah Keriting ", "  cabai   merah KERITING"] {
            let id = name.parse::<CommodityId>().unwrap();
            assert_eq!(id.as_str(), "cabai_merah_keriting");
        }
    }

    #[test]
    fn roman_numeral_suffixes_are_distinct() {
        let i = "Beras Kualitas Bawah I".parse::<CommodityId>().unwrap();
        let ii = "Beras Kualitas Bawah II".parse::<CommodityId>().unwrap();
        assert_eq!(i.as_str(), "beras_kualitas_bawah_i");
        assert_eq!(ii.as_str(), "beras_kualitas_bawah_ii");
    }

    #[test]
    fn groups_and_items_are_distinguished() {
        let group = "Cabai Merah".parse::<CommodityId>().unwrap().info();
        let item = "Cabai Merah Besar".parse::<CommodityId>().unwrap().info();
        assert_eq!((group.level, group.group_id), (Level::Group, "cabai_merah"));
        assert_eq!((item.level, item.group_id), (Level::Item, "cabai_merah"));
    }

    #[test]
    fn unknown_name_is_reported_verbatim() {
        assert!(matches!(
            "Kopi".parse::<CommodityId>(),
            Err(CoreError::UnknownCommodity(name)) if name == "Kopi"
        ));
    }

    #[test]
    fn catalog_is_consistent() {
        let ids: HashSet<_> = CommodityId::all().map(CommodityId::as_str).collect();
        assert_eq!(ids.len(), 31, "ids must be unique");

        let (groups, items): (Vec<_>, Vec<_>) =
            CommodityId::all().partition(|c| c.info().level == Level::Group);
        assert_eq!((groups.len(), items.len()), (10, 21));
        assert!(groups.iter().all(|g| g.info().group_id == g.as_str()));
        for item in items {
            assert!(
                groups.iter().any(|g| g.as_str() == item.info().group_id),
                "{item} has no group"
            );
        }
    }

    #[test]
    fn id_and_name_are_interchangeable() {
        for id in CommodityId::all() {
            assert_eq!(id.as_str().parse::<CommodityId>().unwrap(), id);
            assert_eq!(id.info().pihps_name.parse::<CommodityId>().unwrap(), id);
        }
    }

    #[test]
    fn item_codes_follow_the_pihps_table() {
        for (code, id) in [
            ("com_1", "beras_kualitas_bawah_i"),
            ("com_14", "cabai_merah_keriting"),
            ("com_21", "gula_pasir_lokal"),
        ] {
            let item = CommodityId::from_pihps_code(code).unwrap();
            assert_eq!(item.as_str(), id);
            assert_eq!(item.pihps_code().as_deref(), Some(code));
        }
        for unknown in ["com_0", "com_22", "com_01", "14"] {
            assert!(
                matches!(
                    CommodityId::from_pihps_code(unknown),
                    Err(CoreError::UnknownItemCode(code)) if code == unknown
                ),
                "{unknown}"
            );
        }
    }

    #[test]
    fn only_items_have_a_code() {
        assert_eq!(CommodityId::items().count(), 21);
        for commodity in CommodityId::all() {
            let is_item = commodity.info().level == Level::Item;
            assert_eq!(commodity.pihps_code().is_some(), is_item, "{commodity}");
        }
    }

    #[test]
    fn serialises_as_its_id() {
        let id: CommodityId = "cabai_merah".parse().unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"cabai_merah\"");
        assert_eq!(
            serde_json::from_str::<CommodityId>("\"cabai_merah\"").unwrap(),
            id
        );
        assert!(serde_json::from_str::<CommodityId>("\"kopi\"").is_err());
    }

    #[test]
    fn orders_by_id() {
        let mut ids: Vec<_> = CommodityId::all().collect();
        ids.sort();
        assert!(ids.windows(2).all(|w| w[0].as_str() < w[1].as_str()));
    }
}
