//! BN's world options that scale the amount of generated items: one rate for
//! everything and one for each item category. See place_items and
//! edit_item_for_spawn_rate in mapgen_constructor.cpp, and jmapgen_loot and
//! jmapgen_spawn_item in mapgen.cpp.
//!
//! The map was drawn at the default rate. The world applies the rates later
//! to what was drawn, so a rate below one keeps BN's odds. Above one BN draws
//! the group again on another square, while CRT repeats the items in place.
use super::item_state::FoundPiece;
use crate::{random::Random, Catalog, ItemDefinition};

const STREAM: u64 = 0x7370_6177_6e72_6174;

/// Which rates a mapgen rule obeys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Rate {
    /// Shared by everything from one draw, which stays or goes together.
    seed: u64,
    rule: RateRule,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RateRule {
    /// jmapgen_item_group with a group: both rates.
    Group,
    /// jmapgen_item_group with the id of an item: only the global rate.
    Named,
    /// jmapgen_loot: only the global rate. It scales the repeats, or else
    /// this percentage up to 100. A certain single draw is not scaled.
    Loot(Option<u16>),
    /// jmapgen_spawn_item: the category rate, and the global rate unless the
    /// chance is 100 percent.
    Item { certain: bool },
}

/// A whole number with the mean `n`, BN's roll_remainder.
pub(super) fn roll_remainder(n: f64, rng: &mut Random) -> u32 {
    let whole = n.max(0.0).floor();
    whole as u32 + u32::from(rng.uniform() < n.max(0.0) - whole)
}

pub(super) fn option(data: &Catalog, name: &str) -> f64 {
    data.options()
        .number(name)
        .filter(|n| n.is_finite())
        .map_or(1.0, |n| n.clamp(0.0, 100.0))
}

/// BN's world options `VEHICLE_SPAWNRATE` and `VEHICLE_DAMAGE`.
pub(crate) fn vehicle_rate(data: &Catalog, name: &str) -> f32 {
    option(data, name) as f32
}

/// The chance of a mapgen vehicle in percent. BN leaves a sure one alone.
pub(crate) fn vehicle_chance(data: &Catalog, chance: u32) -> u32 {
    if chance == 100 {
        return chance;
    }
    let rate = vehicle_rate(data, "VEHICLE_SPAWNRATE");
    ((chance as f32 * rate).round() as u32).min(100)
}

/// The rate of the fuel in the tanks of a new vehicle.
pub(crate) fn fuel_rate(data: &Catalog) -> f64 {
    option(data, "ITEM_SPAWNRATE") * option(data, "SPAWN_RATE_fuel")
}

fn perishable(data: &Catalog, item: &FoundPiece) -> bool {
    data.item_kind(&item.id)
        .and_then(|kind| data.food_stats(kind))
        .is_some_and(|food| food.spoils_seconds > 0)
}

/// calc_category in item_factory.cpp, unless the data names a category.
fn category(def: &ItemDefinition) -> &str {
    if let Some(id) = &def.category {
        return id;
    }
    match def.kind.as_str() {
        "GUN" => "guns",
        "MAGAZINE" => "magazines",
        "AMMO" => "ammo",
        "TOOL" | "TOOL_ARMOR" => "tools",
        "ARMOR" => "clothing",
        "COMESTIBLE" => "food",
        "BOOK" => "books",
        "GUNMOD" => "mods",
        "BIONIC_ITEM" => "bionics",
        // Above BN's MELEE_STAT the object counts as a weapon.
        _ if def.bashing.max(def.cutting) > 5 => "weapons",
        _ => "other",
    }
}

/// item_category_spawn_rate. A filled container counts as its contents.
pub(super) fn category_rate(data: &Catalog, item: &FoundPiece) -> f64 {
    let mut named = item;
    while let Some(content) = named.inside.first().filter(|_| {
        data.item_definition(&named.id)
            .is_some_and(|def| def.container.is_some())
    }) {
        named = content;
    }
    let Some(def) = data.item_definition(&named.id) else {
        return 1.0;
    };
    let canned = data
        .item_definition(&item.id)
        .is_some_and(|def| def.preserves)
        && item.inside.first().is_some_and(|c| perishable(data, c));
    let rot = if canned {
        option(data, "SPAWN_RATE_perishables_canned")
    } else if perishable(data, item) {
        option(data, "SPAWN_RATE_perishables")
    } else {
        1.0
    };
    rot * option(data, &format!("SPAWN_RATE_{}", category(def)))
}

impl Rate {
    pub(super) fn new(seed: u64, rule: RateRule) -> Self {
        Self { seed, rule }
    }

    /// A liquid fixture whose rolled charge count applies verbatim at default rate.
    pub(super) fn certain_item(seed: u64) -> Self {
        Self {
            seed,
            rule: RateRule::Item { certain: true },
        }
    }

    /// jmapgen_spawn_item copies one finished item.
    pub(super) fn identical(self) -> bool {
        matches!(self.rule, RateRule::Item { .. })
    }

    /// How many times the whole draw appears.
    fn draws(self, data: &Catalog) -> u32 {
        let rate = option(data, "ITEM_SPAWNRATE");
        let factor = match self.rule {
            RateRule::Group | RateRule::Named | RateRule::Item { certain: false } => rate,
            RateRule::Item { certain: true } => 1.0,
            RateRule::Loot(None) => rate,
            RateRule::Loot(Some(0 | 100)) => 1.0,
            RateRule::Loot(Some(chance)) => {
                let base = f64::from(chance);
                (base * rate).trunc().clamp(1.0, 100.0) / base
            }
        };
        roll_remainder(factor, &mut Random(self.seed ^ STREAM))
    }

    /// The number of copies of this item. The rate of a loose stack changes
    /// its charges instead, and an empty stack does not appear.
    pub(crate) fn apply(self, data: &Catalog, item: &mut FoundPiece, rng: &mut Random) -> u32 {
        let draws = self.draws(data);
        if draws == 0 || !matches!(self.rule, RateRule::Group | RateRule::Item { .. }) {
            return draws;
        }
        let rate = category_rate(data, item);
        let stack = data
            .item_definition(&item.id)
            .filter(|def| def.count_by_charges);
        let Some(def) = stack else {
            return draws * roll_remainder(rate, rng);
        };
        let charges = item.charges.unwrap_or(u32::from(def.default_charges));
        let scaled = roll_remainder(f64::from(charges) * rate, rng);
        if scaled != charges {
            item.charges = Some(scaled);
        }
        draws * u32::from(scaled > 0)
    }
}

/// Whether map generation reads the option with this name.
pub(crate) fn reads(option: &str) -> bool {
    matches!(
        option,
        "ITEM_SPAWNRATE" | "VEHICLE_DAMAGE" | "VEHICLE_SPAWNRATE"
    ) || option.starts_with("SPAWN_RATE_")
}
