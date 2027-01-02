//! One row for each device that CRT knows by name. The rows of earlier
//! releases keep their answers, because the implant fingerprint records them.
//! A row with a [`Kind`] is new and only a game with its gate supports it.

use super::{Bionic, Catalog};
use crate::{world::gates, Wave};
use serde_json::Value;

/// Burns fuel for power.
pub(super) const GENERATOR: u16 = 1;
/// Extends a weapon.
pub(super) const WEAPON: u16 = 1 << 1;
/// A switch of the surgical rules.
pub(super) const ADVANCED: u16 = 1 << 2;
/// A switch of every game.
pub(super) const SWITCH: u16 = 1 << 3;
/// Works without an operation.
pub(super) const SUPPORTED: u16 = 1 << 4;
/// Can be installed by an operation.
pub(super) const SURGICAL: u16 = 1 << 5;
/// Can be installed by an operation of the surgical rules.
pub(super) const RULED: u16 = 1 << 6;
/// Blocks a bad taste.
pub(super) const TASTE: u16 = 1 << 7;

const RELEASED: &[(&str, u16)] = &[
    ("bio_advreactor", GENERATOR),
    ("bio_ankles", SURGICAL),
    ("bio_atomic_battery", GENERATOR),
    ("bio_batteries", GENERATOR | SUPPORTED),
    ("bio_blade", WEAPON),
    ("bio_blindfold", ADVANCED),
    ("bio_claws", WEAPON),
    ("bio_climate", ADVANCED),
    ("bio_cloak", ADVANCED),
    ("bio_dis_acid", RULED),
    ("bio_drain", SURGICAL),
    ("bio_ethanol", GENERATOR | SURGICAL),
    ("bio_evap", ADVANCED),
    ("bio_faraday", ADVANCED),
    ("bio_fuel_cell_gasoline", GENERATOR | SURGICAL),
    ("bio_fuel_cell_hydrogen", GENERATOR),
    ("bio_gas_remover", ADVANCED),
    ("bio_geiger", SUPPORTED),
    ("bio_gills", ADVANCED),
    ("bio_heatsink", ADVANCED),
    ("bio_jointservo", SWITCH),
    ("bio_leaky", RULED),
    ("bio_lighter", RULED),
    ("bio_metabolics", GENERATOR),
    ("bio_monowire", WEAPON),
    ("bio_nanobots", ADVANCED),
    ("bio_noise", RULED),
    ("bio_painkiller", ADVANCED | SURGICAL),
    ("bio_power_weakness", SURGICAL),
    ("bio_razors", RULED),
    ("bio_reactor", GENERATOR),
    ("bio_sleepy", RULED),
    ("bio_surgical_razor", RULED),
    ("bio_syringe", RULED),
    ("bio_taste_blocker", TASTE),
    ("bio_tools", ADVANCED),
    ("bio_torsionratchet", GENERATOR),
    ("bn_bio_solar", GENERATOR),
];

/// The traits that an earlier release tells apart by the id of a device.
pub(super) fn released(id: &str) -> u16 {
    RELEASED
        .iter()
        .find(|row| row.0 == id)
        .map_or(0, |row| row.1)
}

/// How a device of this package works.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    /// Works all the time and needs no power.
    Passive,
    /// Switched on and off. It pays for each turn but the first one.
    Switch,
    /// Acts once for each use.
    Once,
    /// Harms the survivor, by itself or through its data.
    Fault,
}

const ADDED: &[(&str, Kind)] = &[
    ("bio_blood_filter", Kind::Once),
    ("bio_deformity", Kind::Fault),
    ("bio_dis_shock", Kind::Fault),
    ("bio_glowy", Kind::Fault),
    ("bio_grossfood", Kind::Fault),
    ("bio_itchy", Kind::Fault),
    ("bio_leukocyte", Kind::Switch),
    ("bio_nostril", Kind::Fault),
    ("bio_pokedeye", Kind::Fault),
    ("bio_purifier", Kind::Passive),
    ("bio_purifier_active", Kind::Switch),
    ("bio_radscrubber", Kind::Switch),
    ("bio_recycler", Kind::Passive),
    ("bio_shakes", Kind::Fault),
    ("bio_sleep_shutdown", Kind::Fault),
    ("bio_spasm", Kind::Fault),
    ("bio_stiff", Kind::Fault),
    ("bio_thumbs", Kind::Fault),
    ("bio_trip", Kind::Fault),
    ("bio_voice", Kind::Fault),
    ("bio_water_extractor", Kind::Once),
];

pub(crate) fn added(id: &str) -> Option<Kind> {
    ADDED.iter().find(|row| row.0 == id).map(|row| row.1)
}

/// What the data says about a device and only this package reads. Earlier
/// releases did not read these members, so one that cannot be read is empty.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Extras {
    pub included_bionics: Vec<String>,
    /// Comes with another module and has no CBM of its own.
    pub included: bool,
    pub canceled_mutations: Vec<String>,
    pub encumbrance: Vec<(String, u16)>,
    /// Added to the enjoyment of every meal.
    pub food_fun: i16,
    pub no_damage_wake: bool,
    pub no_thermal_wake: bool,
}

impl Extras {
    pub(super) fn read(row: &Value) -> Self {
        fn list<T: serde::de::DeserializeOwned>(value: &Value) -> Vec<T> {
            let entries = value.as_array().into_iter().flatten();
            entries
                .filter_map(|v| serde_json::from_value(v.clone()).ok())
                .collect()
        }
        let mut extras = Self {
            included_bionics: list(&row["included_bionics"]),
            included: row["included"] == true,
            canceled_mutations: list(&row["canceled_mutations"]),
            encumbrance: list(&row["encumbrance"]),
            ..Self::default()
        };
        for e in row["bio_enchantments"].as_array().into_iter().flatten() {
            let flags: Vec<String> = list(&e["flags"]);
            extras.no_damage_wake |= flags.iter().any(|f| f == "NO_DAMAGE_WAKE");
            extras.no_thermal_wake |= flags.iter().any(|f| f == "NO_THERMAL_WAKE");
            for v in e["values"].as_array().into_iter().flatten() {
                if v["value"] == "FOOD_FUN" {
                    let add = v["add"].as_i64().unwrap_or(0).clamp(-1000, 1000);
                    extras.food_fun = extras.food_fun.saturating_add(add as i16);
                }
            }
        }
        extras
    }
}

impl Catalog {
    /// The kind of a device that a game of `wave` supports through this
    /// package. Its rules need an operation and the surgical rules.
    pub(crate) fn added_bionic(&self, b: &Bionic, wave: Option<Wave>) -> Option<Kind> {
        let gate = Wave::try_from(gates::SM_BIONIC_SURVIVAL);
        let open = gate.is_ok_and(|gate| wave.is_some_and(|w| w >= gate));
        added(&b.id).filter(|kind| {
            open && self.implant_rules()
                && (*kind != Kind::Switch || b.flags.contains("BIONIC_TOGGLED") && b.time == 1)
        })
    }

    /// Whether `b` is a generic integral gun-implant bionic (`#727`) beyond
    /// vanilla `bio_shotgun`.
    pub(crate) fn generic_gun_implant(&self, b: &Bionic, wave: Option<Wave>) -> bool {
        b.id != "bio_shotgun"
            && wave.is_some_and(|w| w.reaches(gates::BIONIC_GUN_IMPLANTS))
            && b.flags.contains("BIONIC_TOGGLED")
            && b.flags.contains("BIONIC_WEAPON")
            && b.fake_item
                .as_deref()
                .and_then(|id| self.item_kind(id))
                .and_then(|kind| self.gun_stats(kind))
                .is_some_and(|gun| {
                    gun.integral() && !gun.reload_and_shoot && gun.clip_size >= gun.ammo_to_fire
                })
    }

    /// Whether `b` is a generic `BIONIC_POWER_SOURCE` generator (`#729`) using
    /// supported perpetual or stored fuels (including outdoor `"wind"`).
    pub(crate) fn generic_generator(&self, b: &Bionic, wave: Option<Wave>) -> bool {
        !b.generator()
            && wave.is_some_and(|w| w.reaches(gates::BIONIC_WIND_GENERATORS))
            && b.flags.contains("BIONIC_POWER_SOURCE")
            && b.flags.contains("BIONIC_TOGGLED")
            && b.time == 1
            && b.fuel_efficiency > 0.0
            && !b.fuel_options.is_empty()
            && b.fuel_options.iter().all(|id| {
                matches!(id.as_str(), "wind" | "sunlight" | "muscle" | "metabolism")
                    || self
                        .item_definition(id)
                        .is_some_and(|d| d.fuel_j > 0 && !d.flags.contains("PERPETUAL"))
            })
    }

    /// Whether `b` is a passive slot-only mod bionic (such as Aftershock's
    /// `afs_bio_cranialbomb`) with no active/power/weapon role.
    pub(crate) fn passive_slot_bionic(&self, b: &Bionic, wave: Option<Wave>) -> bool {
        wave.is_some_and(|w| w.reaches(gates::BIONIC_PASSIVE_SLOT_MODS))
            && released(&b.id) == 0
            && added(&b.id).is_none()
            && !matches!(b.id.as_str(), "bio_fingerhack" | "bio_portal_tap")
            && !b.occupied_bodyparts.is_empty()
            && b.activation_j == 0
            && b.upkeep_j == 0
            && b.trigger_j == 0
            && b.time == 0
            && b.fuel_options.is_empty()
            && b.fake_item.is_none()
            && !b.flags.contains("BIONIC_TOGGLED")
            && !b.flags.contains("BIONIC_POWER_SOURCE")
            && !b.flags.contains("BIONIC_WEAPON")
            && !b.flags.contains("BIONIC_FAULTY")
    }

    /// Whether a surgical game of `wave` supports the device at all.
    pub fn bionic_support(&self, b: &Bionic, wave: Option<Wave>) -> bool {
        self.surgical_bionic(b)
            || self.added_bionic(b, wave).is_some()
            || self.generic_gun_implant(b, wave)
            || self.generic_generator(b, wave)
            || self.passive_slot_bionic(b, wave)
            || (!self.bionic_passives(&b.id).is_empty()
                && wave.is_some_and(|w| w.reaches(gates::BIONIC_ENCHANTMENTS)))
    }

    /// The modules of `ids` with everything that comes with them.
    pub fn with_included<'a>(&'a self, ids: &[&'a str], wave: Option<Wave>) -> Vec<&'a str> {
        let mut all = ids.to_vec();
        for &id in ids {
            let Some(b) = self.bionic(id) else {
                continue;
            };
            if self.added_bionic(b, wave).is_some() {
                for other in &b.extras.included_bionics {
                    if !all.contains(&other.as_str()) {
                        all.push(other);
                    }
                }
            }
        }
        all
    }

    /// Changes of the data that only the rules of this package read.
    pub(crate) fn support_hash(&self) -> anyhow::Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        for b in self.bionics().filter(|b| added(&b.id).is_some()) {
            h.record(&(&b.id, &b.extras, &b.env_protec, b.trigger_j, b.time))?;
        }
        Ok(h.finish())
    }
}
