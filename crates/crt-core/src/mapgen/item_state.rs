//! The state that BN gives a drawn item: damage, charges, packaging and what
//! is put inside it. See Item_modifier::modify and Single_item_creator in
//! item_group.cpp.
//!
//! A map is drawn before the campaign and its rules are known, and an old
//! campaign must keep the bare items. The draw therefore only records which
//! modifiers apply. The world resolves them later from a seed of their own,
//! so they never disturb the placement stream.
use std::{collections::BTreeSet, sync::Arc};

use anyhow::{ensure, Result};
use serde_json::Value;

use super::{firearms::Loot, item_groups::ItemGroups, spawn_rates::Rate, GunModifier};
use crate::{character::StartingItem, random::Random, Catalog, ItemDefinition, Point, SpawnKind};

/// Separates the draws of this module from those of [`super::FoundFirearm`].
const STREAM: u64 = 0x6974_656d_7374_6174;

/// A seed that one copy of a rule shares with no other rule or square. It
/// does not depend on what the rest of the map places.
pub(super) fn placement_seed(rng: &Random, id: &str, at: Point, copy: u16) -> u64 {
    let place = u64::from(at.x) << 32 | u64::from(at.y) << 16 | u64::from(copy);
    let mut hash = rng.0 ^ 0xcbf2_9ce4_8422_2325;
    for byte in place.to_le_bytes().into_iter().chain(id.bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// What one placement recorded about all copies of its item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundState {
    seed: u64,
    /// Inside out, as BN applies them.
    layers: Vec<Layer>,
    pub(crate) rate: Rate,
}

/// The effect of one item group entry on every item that it creates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Layer {
    /// item::in_its_container, for an entry without a modifier.
    Package,
    Modify(Arc<ItemModifier>),
}

impl Layer {
    /// A modifier without packaging and contents of its own.
    pub(super) fn modify(rule: &GunModifier) -> Self {
        Self::Modify(Arc::new(ItemModifier {
            rule: rule.clone(),
            ..Default::default()
        }))
    }
}

/// The part of an Item_modifier that lies outside a gun or a magazine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ItemModifier {
    pub(super) rule: GunModifier,
    container: Option<Source>,
    contents: Vec<Source>,
    /// BN `custom-flags`. Only the outfit of a new survivor reads them.
    flags: BTreeSet<String>,
    /// Keep liquids loose on the tile instead of wrapping in `default_container` (`#483`).
    loose: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Source {
    Item(String),
    Group(String),
}

/// One item with everything that BN puts inside it.
#[derive(Clone, Debug)]
pub(crate) struct FoundPiece {
    pub(crate) id: String,
    /// The amount of a stack or the load of a tool. None keeps the default.
    pub(crate) charges: Option<u32>,
    /// Whole levels, as the data counts them.
    pub(crate) damage: u32,
    pub(crate) inside: Vec<FoundPiece>,
    /// The same entries as rules for a gun or a magazine.
    pub(crate) guns: Vec<GunModifier>,
    /// The same entries for a tool that takes its power from a cell and for a
    /// gun that is a part of another gun. Only a profession uses them.
    pub(crate) cells: Vec<GunModifier>,
    pub(crate) flags: BTreeSet<String>,
    /// The item that the placement names, and not a package or contents.
    pub(crate) base: bool,
}

/// BN rng. It accepts the bounds in either order.
fn between([a, b]: [i32; 2], rng: &mut Random) -> i32 {
    let (lo, hi) = (a.min(b), a.max(b));
    if lo == hi {
        lo
    } else {
        lo + rng.below(u64::from(hi.abs_diff(lo)) + 1) as i32
    }
}

/// item::charges_per_volume, limited to a count that CRT can store.
fn charges_in(def: &ItemDefinition, capacity_ml: u64) -> i32 {
    let volume = def.volume_ml.max(1) as u128;
    let n = u128::from(capacity_ml) * u128::from(def.stack_size) / volume;
    n.min(u128::from(u16::MAX)) as i32
}

fn capacity(data: &Catalog, vessel: &str) -> u64 {
    data.item_definition(vessel)
        .and_then(|def| def.container)
        .map_or(0, |slot| slot.capacity_ml)
}

impl ItemModifier {
    /// A fixed outer item, distinct from any cargo inserted into it.
    pub(super) fn fixed_container(&self) -> Option<&str> {
        match self.container.as_ref()? {
            Source::Item(id) => Some(id),
            Source::Group(_) => None,
        }
    }

    /// `rule` is what the same entry means for a gun.
    pub(super) fn read(value: &Value, rule: &GunModifier) -> Self {
        let names = |item: &str, group: &str| {
            let list = |key: &str, make: fn(String) -> Source| {
                let raw = &value[key];
                raw.as_array()
                    .map_or_else(|| std::slice::from_ref(raw), Vec::as_slice)
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|id| make(id.to_owned()))
                    .collect::<Vec<_>>()
            };
            let mut all = list(item, Source::Item);
            all.extend(list(group, Source::Group));
            all
        };
        let flags = value["custom-flags"].as_array();
        Self {
            rule: rule.clone(),
            container: names("container-item", "container-group").pop(),
            contents: names("contents-item", "contents-group"),
            flags: flags
                .into_iter()
                .flatten()
                .filter_map(|flag| flag.as_str().map(str::to_owned))
                .collect(),
            loose: false,
        }
    }

    /// The rule, and the container and contents as (is a group, id).
    pub(super) fn parts(&self) -> (&GunModifier, Vec<(bool, &str)>) {
        let parts = self.container.iter().chain(&self.contents);
        let parts = parts.map(|source| match source {
            Source::Item(id) => (false, id.as_str()),
            Source::Group(id) => (true, id.as_str()),
        });
        (&self.rule, parts.collect())
    }

    /// Follow a migration of item ids like the entry itself.
    pub(super) fn rename(&mut self, new_id: impl Fn(&str) -> Option<String>) {
        for source in self.container.iter_mut().chain(&mut self.contents) {
            if let Source::Item(id) = source {
                if let Some(new) = new_id(id) {
                    *id = new;
                }
            }
        }
    }

    fn apply(
        &self,
        data: &Catalog,
        from: Origin<'_>,
        mut item: FoundPiece,
        rng: &mut Random,
    ) -> Result<FoundPiece> {
        let Some(def) = data.item_definition(&item.id) else {
            return Ok(item);
        };
        if item.firearm(data) {
            item.guns.push(self.rule.clone());
        }
        // A device in which an inner group put a cell gets no second one.
        let cell = |inner: &FoundPiece| {
            let def = data.item_definition(&inner.id);
            def.is_some_and(|def| def.battery.is_some())
        };
        let kind = data.item_kind(&item.id);
        let part = kind.and_then(|kind| data.gun_mod_stats(kind));
        if part.is_some_and(|part| part.auxiliary.is_some())
            || def.default_cell.is_some() && !item.inside.iter().any(cell)
        {
            item.cells.push(self.rule.clone());
        }
        item.flags.extend(self.flags.iter().cloned());
        let damage = between(self.rule.damage, rng).max(0) as u32;
        if !def.count_by_charges {
            item.damage = damage.min(def.max_damage);
        }
        let vessel = match &self.container {
            Some(source) => source.first(data, from, rng)?,
            None => None,
        }
        .or_else(|| {
            (!self.loose)
                .then(|| FoundPiece::default_vessel(data, def))
                .flatten()
        });
        // A power cell is a magazine in BN, but CRT keeps its level directly.
        let store = match def.battery {
            Some(cell) => Some((cell.capacity, cell.initial)),
            None => (def.tool_capacity > 0).then_some((def.tool_capacity, def.tool_initial)),
        };
        let mut limit = -1;
        if self.rule.charges[0] != -1 && self.rule.charges[1] == -1 {
            if let Some((capacity, _)) = store {
                limit = i32::try_from(capacity).unwrap_or(i32::MAX);
            }
        }
        if let Some(vessel) = &vessel {
            if limit == -1 && def.count_by_charges {
                limit = charges_in(def, capacity(data, &vessel.id));
            }
        }
        let charges = self.charges(limit, rng);
        if let Some(n) = charges {
            if def.count_by_charges {
                item.charges = Some(n.max(1) as u32);
            } else if let Some((capacity, _)) = store.filter(|_| n > 0 || def.battery.is_none()) {
                item.charges = Some((n.max(0) as u32).min(capacity));
            }
        } else if vessel.is_some() && def.liquid && def.count_by_charges {
            item.charges = Some(limit.max(1) as u32);
        }
        // What is still empty can be filled by the ammo chance of the group.
        let filled = rng.below(100) < u64::from(self.rule.ammo);
        if let Some((capacity, initial)) = store.filter(|_| filled && charges.is_none()) {
            if item.charges.unwrap_or(initial) == 0 {
                item.charges = Some(capacity);
            }
        }
        if let Some(mut vessel) = vessel {
            vessel.inside.push(item);
            item = vessel;
        }
        for source in &self.contents {
            item.inside.extend(source.all(data, from, rng)?);
        }
        Ok(item)
    }

    /// The rolled charges, or None when the entry leaves them alone. `limit`
    /// is what the item or its vessel holds, and -1 if that has no meaning.
    fn charges(&self, limit: i32, rng: &mut Random) -> Option<i32> {
        let [first, second] = self.rule.charges;
        if [first, second] == [-1, -1] {
            return None;
        }
        let min = first.max(0);
        let mut max = if second == -1 { limit } else { second };
        if limit != -1 && (max > limit || (min != 1 && max == -1)) {
            max = limit;
        }
        let n = between([min.min(max), max], rng);
        (n != -1).then_some(n)
    }
}

/// Who draws an item. The same entry can differ between them.
#[derive(Clone, Copy)]
pub(super) struct Origin<'a> {
    /// The contents and containers that the layers name. Those of the
    /// professions are not all known to the maps.
    pub(super) groups: &'a ItemGroups,
    pub(super) profession: bool,
}

impl<'a> Origin<'a> {
    fn map(data: &'a Catalog) -> Self {
        Self {
            groups: &data.item_groups,
            profession: false,
        }
    }

    /// The maps of existing saves have one unit of a chemical in its tank.
    fn packed(self, data: &Catalog, mut item: FoundPiece) -> FoundPiece {
        let def = data.item_definition(&item.id);
        let def = def.filter(|def| def.liquid && def.count_by_charges);
        let vessel = def.and_then(|def| data.item_definition(def.default_container.as_deref()?));
        if !self.profession && vessel.is_some_and(|vessel| vessel.container.is_none()) {
            item.charges = Some(1);
        }
        item.packed(data)
    }
}

impl Source {
    /// Item_spawn_data::create_single, as BN makes a container.
    fn first(
        &self,
        data: &Catalog,
        from: Origin<'_>,
        rng: &mut Random,
    ) -> Result<Option<FoundPiece>> {
        Ok(self.draw(data, from, rng, true)?.into_iter().next())
    }

    fn all(&self, data: &Catalog, from: Origin<'_>, rng: &mut Random) -> Result<Vec<FoundPiece>> {
        self.draw(data, from, rng, false)
    }

    /// The entry that holds this source has no modifier of its own, so each
    /// result still goes into its default container.
    fn draw(
        &self,
        data: &Catalog,
        from: Origin<'_>,
        rng: &mut Random,
        single: bool,
    ) -> Result<Vec<FoundPiece>> {
        let mut made = Vec::new();
        match self {
            Self::Item(id) if id == "null" => {}
            Self::Item(id) => made.push(FoundPiece::new(id)),
            Self::Group(id) => {
                let rows = from.groups.loot(id, rng, &mut usize::from(u16::MAX))?;
                for row in rows {
                    for _ in 0..row.count {
                        made.push(row.resolve_from(data, from, rng)?);
                        if single {
                            break;
                        }
                    }
                    if single {
                        break;
                    }
                }
            }
        }
        Ok(made
            .into_iter()
            .map(|item| from.packed(data, item))
            .collect())
    }
}

impl Loot {
    pub(super) fn resolve(&self, data: &Catalog, rng: &mut Random) -> Result<FoundPiece> {
        self.resolve_from(data, Origin::map(data), rng)
    }

    pub(super) fn resolve_from(
        &self,
        data: &Catalog,
        from: Origin<'_>,
        rng: &mut Random,
    ) -> Result<FoundPiece> {
        resolve_from(data, from, FoundPiece::new(&self.id), &self.layers, rng)
    }
}

pub(super) fn resolve(
    data: &Catalog,
    item: FoundPiece,
    layers: &[Layer],
    rng: &mut Random,
) -> Result<FoundPiece> {
    resolve_from(data, Origin::map(data), item, layers, rng)
}

fn resolve_from(
    data: &Catalog,
    from: Origin<'_>,
    item: FoundPiece,
    layers: &[Layer],
    rng: &mut Random,
) -> Result<FoundPiece> {
    layers.iter().try_fold(item, |item, layer| match layer {
        Layer::Package => Ok(from.packed(data, item)),
        Layer::Modify(rule) => rule.apply(data, from, item, rng),
    })
}

impl FoundPiece {
    pub(crate) fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            charges: None,
            damage: 0,
            inside: Vec::new(),
            guns: Vec::new(),
            cells: Vec::new(),
            flags: BTreeSet::new(),
            base: false,
        }
    }

    /// Guns and magazines take their damage and load from [`GunModifier`].
    pub(crate) fn firearm(&self, data: &Catalog) -> bool {
        data.item_kind(&self.id).is_some_and(|kind| {
            data.gun_stats(kind).is_some() || data.magazine_stats(kind).is_some()
        })
    }

    fn default_vessel(data: &Catalog, def: &ItemDefinition) -> Option<Self> {
        let id = def.default_container.as_deref()?;
        data.has_item(id).then(|| Self::new(id))
    }

    /// item::in_its_container. A liquid fills the vessel to the brim. A tank of
    /// chemicals is a magazine and gets them as they are.
    pub(crate) fn packed(mut self, data: &Catalog) -> Self {
        let Some(def) = data.item_definition(&self.id) else {
            return self;
        };
        let Some(mut vessel) = Self::default_vessel(data, def) else {
            return self;
        };
        let slot = data.item_definition(&vessel.id).and_then(|v| v.container);
        if def.liquid && def.count_by_charges && slot.is_some() {
            self.charges = Some(charges_in(def, capacity(data, &vessel.id)).max(1) as u32);
        }
        vessel.inside.push(self);
        vessel
    }
}

impl super::ItemSource {
    /// One [`StartingItem`] for each item that BN `item_group::items_from`
    /// would make, in order. BN spends other dice, but the chances are equal.
    pub(crate) fn starting_items(
        &self,
        data: &Catalog,
        rng: &mut Random,
    ) -> Result<Vec<StartingItem>> {
        let rows = self.loot(data, rng, &mut usize::from(u16::MAX))?;
        let mut made = Vec::new();
        for row in rows {
            for _ in 0..row.count {
                let piece = row.resolve(data, rng)?;
                ensure!(piece.inside.is_empty(), "a packaged by-product");
                if data.spawn_enabled(SpawnKind::Item, &piece.id) {
                    made.push(StartingItem {
                        id: piece.id,
                        count: 1,
                        charges: piece.charges,
                        damage: (piece.damage > 0).then_some(piece.damage),
                        ..Default::default()
                    });
                }
            }
        }
        Ok(made)
    }
}

impl FoundState {
    pub(super) fn new(seed: u64, layers: Vec<Layer>, rate: Rate) -> Self {
        Self { seed, layers, rate }
    }

    #[cfg(test)]
    pub(crate) fn plain(seed: u64) -> Self {
        Self {
            seed,
            layers: Vec::new(),
            rate: Rate::certain_item(seed),
        }
    }

    /// Exact partial-pack charges for a liquid fixture (`#483`), preserving default rate scaling.
    pub(crate) fn fixed_charges(seed: u64, charges: u32) -> Self {
        let clamped = i32::try_from(charges).unwrap_or(i32::MAX);
        let rule = GunModifier {
            charges: [clamped, clamped],
            ..GunModifier::default()
        };
        Self {
            seed,
            layers: vec![Layer::Modify(Arc::new(ItemModifier {
                rule,
                loose: true,
                ..Default::default()
            }))],
            rate: Rate::certain_item(seed),
        }
    }

    /// The stream of one copy. Copies of a single item rule are identical in
    /// BN, those of an item group are created one by one.
    pub(crate) fn stream(&self, copy: u16) -> Random {
        let copy = if self.rate.identical() { 0 } else { copy };
        Random(self.seed ^ STREAM ^ u64::from(copy).wrapping_mul(0xd6e8_feb8_6659_fd93))
    }

    /// Create the copy with all its packaging and contents.
    pub(crate) fn unpack(&self, data: &Catalog, id: &str, rng: &mut Random) -> Result<FoundPiece> {
        let base = FoundPiece {
            base: true,
            ..FoundPiece::new(id)
        };
        resolve(data, base, &self.layers, rng)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What: a chemical in its tank is one unit on a map and the 800 of its
    /// type in an outfit. Why: BN gives 800, but a deployed save rebuilds its
    /// maps and must find what it had. How: pack one item for each origin.
    #[test]
    fn chemical_tanks_of_old_maps_keep_their_unit() {
        let rows = json!([
            {"type":"ammunition_type","id":"chem","name":"chem","default":"gas"},
            {"type":"MAGAZINE","id":"tank","name":"tank","weight":"1 kg","volume":"1 L",
             "ammo_type":"chem","capacity":800},
            {"type":"AMMO","id":"gas","name":"gas","weight":"1 g","volume":"1 L","phase":"liquid",
             "ammo_type":"chem","container":"tank","count":800,"stack_size":800}
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let map = Origin::map(&data);
        let outfit = Origin {
            profession: true,
            ..map
        };
        for (from, amount) in [(map, Some(1)), (outfit, None)] {
            let piece = from.packed(&data, FoundPiece::new("gas"));
            assert_eq!(piece.id, "tank");
            assert_eq!(piece.inside[0].charges, amount);
        }
        let gas = data.item_definition("gas").unwrap();
        assert_eq!(gas.default_charges, 800);
    }
}
