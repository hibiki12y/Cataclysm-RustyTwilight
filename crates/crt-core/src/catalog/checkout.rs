//! The data of this repository for unit tests. Loading it takes longer than
//! most tests, so all tests of a process share one copy.

use std::{path::PathBuf, sync::OnceLock};

use super::Catalog;
use crate::MapLibrary;

pub(crate) fn data_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// The game without mods, and all its maps.
pub(crate) fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load_with_start_maps(&data_root().join("json")).unwrap())
}

pub(crate) fn data() -> &'static Catalog {
    &checkout().0
}

/// Starting implants and the full item groups used by creatures they affect.
pub(crate) fn implants() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data = Catalog::load(&data_root().join("json")).unwrap();
        data.enable_implant_rules();
        data
    })
}

/// The game with the spells of Magical Nights.
pub(crate) fn arcana() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let pack = data_root().join("mods/MagicalNights");
        let mut data = Catalog::load(&data_root().join("json")).unwrap();
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_arcana(&pack).unwrap();
        data
    })
}
