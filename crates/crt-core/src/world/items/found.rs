//! Resolve only mapgen-derived item modifiers. Profession equipment, imports,
//! crafting and abandoned gear must retain their original ammunition and dirt.
//!
//! From wave 2 every item of a map also gets the damage, charges, packaging
//! and amount that BN would give it, see [`crate::mapgen::FoundState`]. From
//! `B_SEALED_CANS` preserving unsealable containers keep their solid contents
//! nested inside so canned food stays fresh until opened.
use std::{borrow::Cow, collections::BTreeMap};

use super::{
    ammunition::{Ammunition, Load},
    Item, World,
};
use crate::{
    character::StartingItem,
    mapgen::{FoundPiece, GunModifier},
    random::Random,
    Catalog, FoundFirearm, FoundState, GunStats, Point, Spawn,
};
use anyhow::{Context, Result};

/// One placement whose state waits for the rules of a campaign.
#[derive(Clone, Debug)]
pub(super) struct Found {
    first: u64,
    count: u16,
    firearm: Option<FoundFirearm>,
    state: Option<FoundState>,
}

impl Found {
    pub(super) fn new(first: u64, spawn: &Spawn) -> Result<Self> {
        Ok(Self {
            first,
            count: spawn.count.try_into()?,
            firearm: spawn.firearm.as_deref().cloned(),
            state: spawn.state.as_deref().cloned(),
        })
    }
}

/// One physical item to put on the ground.
pub(super) struct Put {
    pub(super) gear: StartingItem,
    pub(super) damage: u32,
    pub(super) guns: Vec<GunModifier>,
    base: bool,
    /// A liquid that lies on the square without a vessel.
    pub(super) loose: bool,
}

impl Put {
    fn new(item: &FoundPiece) -> Self {
        Self {
            gear: StartingItem {
                id: item.id.clone(),
                count: 1,
                charges: item.charges.map(|n| n.min(u32::from(u16::MAX))),
                ..Default::default()
            },
            damage: item.damage,
            guns: item.guns.clone(),
            base: item.base,
            loose: false,
        }
    }

    fn pour(&mut self, data: &Catalog, vessel: &str) -> bool {
        pour(data, &mut self.gear, vessel)
    }
}

/// Fill `vessel` with this liquid and return true, if CRT can keep it there.
/// A factory seal is not refillable but holds its first contents.
pub(super) fn pour(data: &Catalog, gear: &mut StartingItem, vessel: &str) -> bool {
    let sealed = || {
        let def = data.item_definition(vessel)?;
        let slot = def.container.filter(|slot| slot.watertight)?;
        let liquid = data.item_definition(&gear.id)?;
        let charges = gear.charges.unwrap_or(u32::from(liquid.default_charges));
        let fits = !def.count_by_charges
            && charges > 0
            && liquid.volume_for(charges.try_into().ok()?) <= slot.capacity_ml;
        let sealed = !slot.seals;
        let opens = || {
            let opened = def.unseals_into.as_deref()?;
            data.item_definition(opened)?
                .container
                .filter(|c| c.watertight && c.capacity_ml >= slot.capacity_ml)
        };
        (fits && (!sealed || opens().is_some())).then_some(sealed)
    };
    let Some(sealed) = sealed() else {
        return false;
    };
    gear.container = Some(vessel.to_owned());
    if sealed {
        gear.flags.insert("bn_sealed".into());
    }
    true
}

/// Stackable non-liquid materials (such as `paper`) that mapgen can draw with
/// hundreds of charges. Packing them into one stack per placement keeps large
/// sites like `office_tower_hiddenlab` from exploding into tens of thousands
/// of single-sheet objects, matching BN `item::count_by_charges`.
pub(super) fn is_charge_stackable(data: &Catalog, kind: Item) -> bool {
    data.definition_for_item(kind).is_some_and(|d| {
        d.stackable
            && d.count_by_charges
            && !d.liquid
            && data.weapon_stats(kind).is_none()
            && data.armor_stats(kind).is_none()
            && data.food_stats(kind).is_none()
            && d.tool_capacity == 0
            && d.battery.is_none()
            && !matches!(
                d.id.as_str(),
                "money_bundle" | "FMCNote" | "RobofacCoin" | "FlatCoin" | "coin_quarter"
            )
    })
}

fn is_liquid(data: &Catalog, item: &FoundPiece) -> bool {
    data.item_definition(&item.id)
        .is_some_and(|def| def.liquid && def.count_by_charges)
}

/// Whether a container preserves solid contents behind a one-way factory seal
/// (`can_medium`, `can_food`, `jar_glass_sealed`, `plastic_bag_vac`, etc.).
pub(in crate::world) fn seals_solids(def: &crate::ItemDefinition) -> bool {
    !def.count_by_charges
        && def.preserves
        && def.unseals_into.is_some()
        && def.container.is_some_and(|slot| !slot.seals)
}

fn sealed_solid_child<'a>(
    data: &'a Catalog,
    content: &FoundPiece,
) -> Option<(&'a crate::ItemDefinition, StartingItem)> {
    if is_liquid(data, content) || content.damage > 0 || !content.guns.is_empty() {
        return None;
    }
    let def = data.item_definition(&content.id)?;
    let mut gear = StartingItem {
        id: content.id.clone(),
        count: 1,
        charges: content.charges.map(|n| n.min(u32::from(u16::MAX))),
        ..Default::default()
    };
    if !content.inside.is_empty() {
        if !seals_solids(def) {
            return None;
        }
        for inner in &content.inside {
            if !data.spawn_enabled(crate::SpawnKind::Item, &inner.id) {
                continue;
            }
            let (idef, child) = sealed_solid_child(data, inner)?;
            if !super::nesting::stays_inside(def, idef, &child) {
                return None;
            }
            gear.contents.push(child);
        }
        if gear.contents.is_empty() {
            return None;
        }
    }
    Some((def, gear))
}

/// List the item, its packages and its contents as separate objects. Only a
/// liquid stays inside a vessel.
#[cfg(test)]
pub(super) fn separate(
    data: &Catalog,
    item: &FoundPiece,
    vessel: Option<&str>,
    out: &mut Vec<Put>,
) {
    separate_with(data, item, vessel, false, out);
}

/// Like [`separate`], and when `seal_solids` is true keeps non-liquid solids
/// nested inside factory-sealed preserving containers (`B_SEALED_CANS`).
pub(super) fn separate_with(
    data: &Catalog,
    item: &FoundPiece,
    vessel: Option<&str>,
    seal_solids: bool,
    out: &mut Vec<Put>,
) {
    if !data.spawn_enabled(crate::SpawnKind::Item, &item.id) {
        return;
    }
    if is_liquid(data, item) {
        let default = data
            .item_definition(&item.id)
            .and_then(|def| def.default_container.as_deref());
        let mut put = Put::new(item);
        // Without any vessel BN leaves the liquid on the floor.
        for vessel in vessel
            .into_iter()
            .chain(default.filter(|_| vessel.is_some()))
        {
            if put.pour(data, vessel) {
                return out.push(put);
            }
        }
        put.loose = true;
        return out.push(put);
    }
    if let [content] = &item.inside[..] {
        if is_liquid(data, content) && data.spawn_enabled(crate::SpawnKind::Item, &content.id) {
            let mut filled = Put::new(content);
            if filled.pour(data, &item.id) {
                return out.push(filled);
            }
        }
    }
    if seal_solids && !item.inside.is_empty() {
        if let Some(def) = data.item_definition(&item.id).filter(|d| seals_solids(d)) {
            let mut children = Vec::new();
            let mut all_fit = true;
            for content in &item.inside {
                if !data.spawn_enabled(crate::SpawnKind::Item, &content.id) {
                    continue;
                }
                match sealed_solid_child(data, content) {
                    Some((cdef, child)) if super::nesting::stays_inside(def, cdef, &child) => {
                        children.push(child);
                    }
                    _ => {
                        all_fit = false;
                        break;
                    }
                }
            }
            if all_fit && !children.is_empty() {
                let mut put = Put::new(item);
                put.gear.contents = children;
                out.push(put);
                return;
            }
        }
    }
    let mut put = Put::new(item);
    // Taking the contents out breaks a factory seal.
    let opened = data
        .item_definition(&item.id)
        .and_then(|def| def.unseals_into.as_deref())
        .filter(|id| !item.inside.is_empty() && data.has_item(id));
    if let Some(opened) = opened {
        put.gear.id = opened.to_owned();
    }
    out.push(put);
    for content in &item.inside {
        separate_with(data, content, Some(&item.id), seal_solids, out);
    }
}

fn pick([a, b]: [i32; 2], rng: &mut Random) -> u16 {
    let range = a.abs_diff(b);
    let n = i64::from(a.min(b))
        + if range == 0 {
            0
        } else {
            rng.below(u64::from(range) + 1) as i64
        };
    n.clamp(0, i64::from(u16::MAX)) as u16
}

impl Ammunition {
    pub(super) fn import_ground(&mut self, incoming: Self, offset: u64) {
        for (id, mut parts) in incoming.mods {
            for p in &mut parts {
                p.id += offset;
            }
            self.mods.insert(id + offset, parts);
        }
        for (id, mut mag) in incoming.installed {
            mag.id += offset;
            self.installed.insert(id + offset, mag);
        }
        self.loads.extend(
            incoming
                .loads
                .into_iter()
                .map(|(id, val)| (id + offset, val)),
        );
        self.modes.extend(
            incoming
                .modes
                .into_iter()
                .map(|(id, mode)| (id + offset, mode)),
        );
        self.preferred.extend(
            incoming
                .preferred
                .into_iter()
                .map(|(id, source)| (id + offset, source + offset)),
        );
        self.condition.extend(
            incoming
                .condition
                .into_iter()
                .map(|(id, val)| (id + offset, val)),
        );
    }
}

impl<'a> World<'a> {
    /// Put one created item with its packages and contents on a square, outside of the found
    /// items of a map. One list of ids for each object that lies there.
    pub(in crate::world) fn put_piece(&mut self, at: Point, piece: &FoundPiece) -> Vec<Vec<u64>> {
        let seal_solids = self.in_wave(crate::world::gates::B_SEALED_CANS);
        let mut puts = Vec::new();
        separate_with(self.map.catalog(), piece, None, seal_solids, &mut puts);
        let mut placed = Vec::new();
        for put in puts {
            let Ok(ids) = self.put_found(at, &put) else {
                continue;
            };
            if let Some(&id) = ids.first() {
                let kind = self.items.batch(id).expect("placed item").1.kind;
                let damage =
                    (put.damage * self.damage_unit(kind)).min(self.found_damage_limit(kind, false));
                if damage > 0 {
                    self.items.isolate(id).damage = damage;
                }
                placed.push(ids);
            }
        }
        placed
    }

    /// The guns of a campaign without the rules of wave 2.
    pub(in crate::world) fn prepare_found_guns(&mut self) -> Result<()> {
        for found in std::mem::take(&mut self.items.found) {
            self.load_found_guns(&found)?;
        }
        Ok(())
    }

    fn load_found_guns(&mut self, found: &Found) -> Result<()> {
        let Some(firearm) = &found.firearm else {
            return Ok(());
        };
        let mut rng = Random(firearm.seed ^ 0x666f_756e_645f_676e);
        for n in 0..found.count {
            let id = found.first + u64::from(n);
            let Some((_, batch)) = self.items.batch(id) else {
                continue;
            };
            for rule in &firearm.modifiers {
                self.apply_gun_modifier(id, batch.kind, rule, &mut rng)?;
            }
        }
        Ok(())
    }

    /// Record a new placement, or resolve it at once if the rules are known.
    pub(super) fn find_spawn(&mut self, found: Found) -> Result<()> {
        if self.in_wave(2) {
            return self.settle_items(vec![found], None, false);
        }
        if found.firearm.is_some() || found.state.is_some() {
            self.items.found.push(found);
            if self.gun_wear {
                self.prepare_found_guns()?;
            }
        }
        Ok(())
    }

    /// Resolve the items of this new map by the rules of the campaign that
    /// enters it.
    pub(in crate::world) fn settle_found(&mut self, campaign: &World<'_>) -> Result<()> {
        if campaign.in_wave(2) {
            let found = std::mem::take(&mut self.items.found);
            return self.settle_items(found, Some(campaign), false);
        }
        // Earlier campaigns find full packs only.
        self.items.portions.clear();
        if campaign.gun_wear {
            self.prepare_found_guns()?;
        }
        Ok(())
    }

    /// Take over what waits on a site that was copied into this map. `ids`
    /// maps the first id of each placement.
    pub(in crate::world) fn adopt_found(&mut self, site: &World<'_>, ids: &BTreeMap<u64, u64>) {
        if self.in_wave(2) {
            let found = site.items.found.iter().filter_map(|found| {
                Some(Found {
                    first: *ids.get(&found.first)?,
                    ..found.clone()
                })
            });
            self.items.found.extend(found);
        }
    }

    /// Resolve the site that [`Self::adopt_found`] brought into the valley.
    pub(in crate::world) fn settle_found_start(&mut self) -> Result<()> {
        if self.in_wave(2) {
            let found = std::mem::take(&mut self.items.found);
            self.settle_items(found, None, true)?;
        }
        Ok(())
    }

    /// How much of [`super::Batch::damage`] makes one level. Wrecks and gun
    /// parts that wear out keep the thousandths of BN.
    pub(super) fn damage_unit(&self, kind: Item) -> u32 {
        let part = self.map.catalog().gun_mod_stats(kind);
        if self.wreck_limit(kind).is_some() || part.is_some_and(|part| part.wear.is_some()) {
            1000
        } else {
            1
        }
    }

    /// The most damage that a save of this campaign accepts for the item.
    /// `starting` is a site that the campaign chooses before its first turn.
    pub(super) fn found_damage_limit(&self, kind: Item, starting: bool) -> u32 {
        let data = self.map.catalog();
        let def = self.item_definition(kind);
        let mut limit = self
            .weapon_durability(kind)
            .map_or(0, |d| d.max_damage)
            .max(self.armor_profile(kind).map_or(0, |p| p.max_damage))
            .max(self.additional_damage_limit(kind))
            .max(
                def.and_then(|d| d.pet_armor.as_ref())
                    .map_or(0, |a| a.max_damage),
            );
        if starting {
            // The last rules for clothing are not on yet, but always follow.
            limit = [
                data.extremity_gear(kind).map(|(_, p)| p.max_damage),
                data.respirator(kind).map(|(_, p, _)| p.max_damage),
            ]
            .into_iter()
            .flatten()
            .fold(limit, u32::max);
        }
        limit
    }

    /// The rules come from `campaign`, or from this world if it is played.
    fn settle_items(
        &mut self,
        all: Vec<Found>,
        campaign: Option<&World<'_>>,
        starting: bool,
    ) -> Result<()> {
        let data = self.map.catalog();
        let rules = campaign.unwrap_or(self);
        let guns = rules.gun_wear;
        let stack_materials = rules.in_wave(crate::world::gates::W_MAPGEN_RULES);
        let seal_solids = rules.in_wave(crate::world::gates::B_SEALED_CANS);
        let default_mag_count =
            rules.ranged_enabled() && rules.in_wave(crate::world::gates::ITEMS_DEFAULT_MAG_COUNT);
        let mut placed = Vec::new();
        for found in all {
            let Some(state) = &found.state else {
                if guns {
                    self.load_found_guns(&found)?;
                }
                continue;
            };
            let Some((_, batch)) = self.items.batch(found.first) else {
                continue;
            };
            let Some(at) = batch.position else { continue };
            let limit = |w: &Self, kind| campaign.unwrap_or(w).found_damage_limit(kind, starting);
            // A count of bandages is one pack of so many uses.
            let pack = batch.kind == Item::Bandage;
            for n in 0..found.count {
                let id = found.first + u64::from(if pack { 0 } else { n });
                if self.items.batch(id).is_none() {
                    continue;
                }
                let mut rng = state.stream(n);
                let mut item = state.unpack(data, data.item_id(batch.kind), &mut rng)?;
                let copies = state.rate.apply(data, &mut item, &mut rng);
                let mut puts = Vec::new();
                separate_with(data, &item, None, seal_solids, &mut puts);
                let mut raw = Some(id);
                for _ in 0..copies {
                    for put in &puts {
                        let reuse = raw.filter(|_| put.base && !pack);
                        let ids = match reuse
                            .filter(|&id| self.keep_found(id, put, stack_materials))
                        {
                            Some(id) => {
                                raw = None;
                                vec![id]
                            }
                            None => self.put_found_with(at, put, stack_materials, seal_solids)?,
                        };
                        let Some(&id) = ids.first() else { continue };
                        let kind = self.items.batch(id).expect("found item").1.kind;
                        let damage = put.damage * campaign.unwrap_or(self).damage_unit(kind);
                        let damage = damage.min(limit(self, kind));
                        if damage > 0 {
                            self.items.isolate(id).damage = damage;
                        }
                        if guns {
                            for rule in &put.guns {
                                self.apply_gun_modifier(id, kind, rule, &mut rng)?;
                            }
                        }
                        if default_mag_count
                            && put.gear.charges != Some(0)
                            && !put.guns.iter().any(|r| r.charges != [-1, -1])
                        {
                            self.load_new_magazine(id, id, kind, None);
                        }
                        placed.extend(ids);
                    }
                }
                if let Some(id) = raw {
                    self.dismiss_item(id);
                }
            }
        }
        self.join_stacks(&placed, stack_materials);
        Ok(())
    }

    /// Give the placed object its charges, so that it keeps its id. False if
    /// it needs a vessel or more than one pack.
    fn keep_found(&mut self, id: u64, put: &Put, stack_materials: bool) -> bool {
        let kind = self.items.batch(id).expect("placed item").1.kind;
        let data = self.map.catalog();
        if put.gear.container.is_some()
            || !put.gear.contents.is_empty()
            || put.gear.id != data.item_id(kind)
        {
            return false;
        }
        let Some(charges) = put.gear.charges else {
            return true;
        };
        let Some(def) = data.definition_for_item(kind) else {
            return true;
        };
        if def.battery.is_some() || def.tool_capacity > 0 {
            self.items.isolate(id).stored_charges = Some(charges);
            return true;
        }
        let full = u32::from(def.default_charges);
        if !def.count_by_charges || charges == full {
            return true;
        }
        if charges > full
            && data.ammo_stats(kind).is_none()
            && !(stack_materials && is_charge_stackable(data, kind))
        {
            return false;
        }
        self.items.isolate(id);
        self.items.portions.insert(id, charges as u16);
        true
    }

    pub(super) fn put_found(&mut self, at: Point, put: &Put) -> Result<Vec<u64>> {
        let stack_materials = self.in_wave(crate::world::gates::W_MAPGEN_RULES);
        let seal_solids = self.in_wave(crate::world::gates::B_SEALED_CANS);
        self.put_found_with(at, put, stack_materials, seal_solids)
    }

    fn put_found_with(
        &mut self,
        at: Point,
        put: &Put,
        stack_materials: bool,
        seal_solids: bool,
    ) -> Result<Vec<u64>> {
        if !put.loose {
            return self.place_found_stack(
                at,
                std::slice::from_ref(&put.gear),
                stack_materials,
                seal_solids,
            );
        }
        let data = self.map.catalog();
        let kind = data.item_kind(&put.gear.id).context("missing liquid")?;
        let full = data
            .definition_for_item(kind)
            .map_or(1, |d| d.default_charges);
        let charges = put.gear.charges.map_or(full, |n| n as u16).max(1);
        Ok(self.place_loose_liquid(at, kind, charges, None)?.collect())
    }

    /// map::add_item_or_charges merges equal stacks on a square. CRT keeps a
    /// pile of rounds (and stackable materials under `W_MAPGEN_RULES`) in one
    /// object, and other stacks in full packs with at most one opened pack.
    fn join_stacks(&mut self, ids: &[u64], stack_materials: bool) {
        let data = self.map.catalog();
        let mut stacks = BTreeMap::<_, Vec<u64>>::new();
        for &id in ids {
            let Some((_, batch)) = self.items.batch(id) else {
                continue;
            };
            let counted = data
                .definition_for_item(batch.kind)
                .is_some_and(|def| def.count_by_charges && def.default_charges > 0);
            if let Some(at) = batch.position.filter(|_| counted && batch.damage == 0) {
                let key = (at.y, at.x, batch.kind, batch.born_at, batch.rot_delta);
                stacks.entry(key).or_default().push(id);
            }
        }
        for ((.., kind, _, _), ids) in stacks {
            if kind == Item::Bandage {
                self.join_bandages(&ids);
                continue;
            }
            let full = data
                .definition_for_item(kind)
                .map_or(1, |def| def.default_charges);
            let most = if data.ammo_stats(kind).is_some()
                || (stack_materials && is_charge_stackable(data, kind))
            {
                u16::MAX
            } else {
                full
            };
            let amount = |w: &Self, id| w.items.portions.get(&id).copied().unwrap_or(full);
            let mut left: u64 = ids.iter().map(|&id| u64::from(amount(self, id))).sum();
            for id in ids {
                let n = left.min(u64::from(most)) as u16;
                left -= u64::from(n);
                if n == 0 {
                    self.dismiss_item(id);
                } else if n != amount(self, id) {
                    self.items.isolate(id);
                    if n == full {
                        self.items.portions.remove(&id);
                    } else {
                        self.items.portions.insert(id, n);
                    }
                }
            }
        }
    }

    fn join_bandages(&mut self, ids: &[u64]) {
        let Some((&first, rest)) = ids.split_first() else {
            return;
        };
        for id in rest {
            // The totals count uses, so they stay as they are.
            if let Some(pack) = self.items.remove_batch(*id) {
                let target = self.items.batches.get_mut(&first).expect("pack");
                target.count += pack.count;
                let (kind, pos) = (target.kind, target.position);
                if let Some(p) = pos {
                    self.items.add_ground(p, kind, u32::from(pack.count));
                }
            }
        }
    }

    /// Use the parts on this physical item. New zones already have their
    /// factory parts, but acquire the campaign's combat state only on entry.
    pub(super) fn spawn_gun(&self, id: u64, kind: Item) -> Result<Option<Cow<'a, GunStats>>> {
        let data = self.map.catalog();
        let Some(base) = data.gun_stats(kind) else {
            return Ok(None);
        };
        if !self.gun_mods_enabled {
            return Ok(Some(Cow::Borrowed(base)));
        }
        // Only campaigns with gun wear resolve found guns before combat starts.
        let rules = if self.ranged_enabled() {
            self.gun_mod_rules()
        } else {
            crate::catalog::GunModRules::Wear
        };
        let mut gun = data
            .gun_with_parts_aux(
                kind,
                &self.mod_kinds(id),
                rules,
                &[],
                self.auxiliary_guns_enabled(),
                self.gun_slings_enabled(),
            )
            .map_err(|err| {
                anyhow::anyhow!("invalid equipment for {}: {err:?}", data.item_id(kind))
            })?;
        let caliber = gun.ammo_types.first();
        let converted = caliber != base.ammo_types.first();
        if converted || gun.magazines != base.magazines {
            // A BN adaptor supplies its first compatible magazine. Without
            // an adaptor keep the JSON order of the original defaults.
            let magazine = caliber
                .and_then(|ty| gun.magazines.get(ty))
                .and_then(|ids| ids.first())
                .cloned();
            gun.to_mut().default_magazine = magazine;
        }
        if converted {
            let ammo = gun.ammo_types.first().and_then(|ty| {
                data.caliber_ammo(ty).into_iter().find(|name| {
                    data.item_kind(name)
                        .and_then(|item| data.ammo_stats(item))
                        .is_some_and(|round| round.default_for_type)
                })
            });
            gun.to_mut().default_ammo = ammo.map(str::to_owned);
        }
        Ok(Some(gun))
    }

    /// A speedloader fills an integral cylinder and is never installed.
    pub(super) fn spawn_magazine(&self, gun: &GunStats) -> Option<Item> {
        let data = self.map.catalog();
        let name = gun.default_magazine.as_deref()?;
        let mag = data.item_kind(name)?;
        (gun.accepts_magazine(name)
            && data.magazine_stats(mag).is_some()
            && !data.definition_for_item(mag)?.flags.contains("SPEEDLOADER"))
        .then_some(mag)
    }

    pub(super) fn apply_gun_modifier(
        &mut self,
        id: u64,
        kind: Item,
        rule: &GunModifier,
        rng: &mut Random,
    ) -> Result<()> {
        let data = self.map.catalog();
        let Some(def) = data.definition_for_item(kind) else {
            return Ok(());
        };
        let equipped = self.spawn_gun(id, kind)?;
        let gun = equipped.as_deref();
        let mag = data.magazine_stats(kind);
        if gun.is_none() && mag.is_none() {
            return Ok(());
        }
        self.items.isolate(id).damage = u32::from(pick(rule.damage, rng)).min(def.max_damage);
        if gun.is_some_and(|g| !g.reliability.primitive && !g.reliability.non_fouling) {
            let dirt = pick(rule.dirt, rng).min(10_000);
            let unlubricated =
                dirt == 0 && rng.below(10) == 0 && !def.flags.contains("NEEDS_NO_LUBE");
            let mut state = self
                .items
                .ammo
                .condition
                .get(&id)
                .copied()
                .unwrap_or_default();
            if dirt > 0 {
                state.dirt = dirt;
            }
            state.unlubricated |= unlubricated;
            self.set_gun_condition(id, state);
        }
        let existing = self.items.ammo.installed.get(&id).copied();
        let default_mag = gun.and_then(|g| self.spawn_magazine(g));
        let existing_mag = existing.map(|m| m.batch.kind);
        let capacity = mag
            .map(|m| m.capacity)
            .or_else(|| {
                existing_mag
                    .or(default_mag)
                    .and_then(|m| data.magazine_stats(m).map(|s| s.capacity))
            })
            .or_else(|| gun.map(|g| g.clip_size))
            .unwrap_or(0);
        let charges = match rule.charges {
            [-1, -1] => None,
            [lo, -1] => Some(pick(
                [lo.min(i32::from(capacity)), i32::from(capacity)],
                rng,
            )),
            [lo, hi] => Some(pick([lo.max(0).min(hi), hi], rng)),
        };
        let auto_load = rng.below(100) < u64::from(rule.ammo)
            && charges.is_none()
            && !self
                .items
                .ammo
                .loads
                .contains_key(&existing.map_or(id, |m| m.id));
        let spawn_mag = rng.below(100) < u64::from(rule.magazine);
        let load = auto_load || charges.is_some_and(|n| n > 0);
        let ammo = if !load {
            None
        } else if let Some(name) = &rule.ammo_item {
            data.item_kind(name)
        } else if let Some(group) = &rule.ammo_group {
            data.item_groups
                .roll(group, rng, &mut usize::from(u16::MAX))?
                .first()
                .and_then(|(name, _)| data.item_kind(name))
        } else {
            gun.and_then(|g| g.default_ammo.as_deref())
                .or_else(|| mag.and_then(|m| m.default_ammo.as_deref()))
                .and_then(|name| data.item_kind(name))
        };
        let mut holder = existing.map_or(id, |m| m.id);
        let mut installed = existing_mag;
        if let (Some(gun), Some(default)) = (
            gun,
            default_mag.filter(|_| existing.is_none() && (spawn_mag || ammo.is_some())),
        ) {
            // A positive explicit count can require a larger compatible magazine.
            let selected = self.found_magazine(gun, default, ammo, charges.unwrap_or(0));
            if spawn_mag || ammo.is_some_and(|a| self.accepts_round(gun, Some(selected), a)) {
                holder = self.insert_items(selected, 1, None)?;
                self.install_magazine(id, holder);
                installed = Some(selected);
            }
        }
        let Some(ammo) = ammo else { return Ok(()) };
        let Some(round) = data.ammo_stats(ammo) else {
            return Ok(());
        };
        if !gun.is_some_and(|g| self.accepts_round(g, installed, ammo))
            && !mag.is_some_and(|m| m.accepts_ammo(round))
        {
            return Ok(());
        }
        let inserted = installed.and_then(|m| data.magazine_stats(m));
        let capacity = inserted.map_or(capacity, |m| m.capacity);
        let rounds = charges
            .or_else(|| {
                inserted
                    .filter(|m| m.count > 0 && !spawn_mag && existing.is_none())
                    .map(|m| m.count)
            })
            .unwrap_or(capacity)
            .min(capacity);
        if rounds > 0 {
            self.items.ammo.loads.insert(holder, Load { ammo, rounds });
        }
        Ok(())
    }

    fn found_magazine(
        &self,
        gun: &GunStats,
        default: Item,
        ammo: Option<Item>,
        charges: u16,
    ) -> Item {
        let data = self.map.catalog();
        let Some(ammo) = ammo else { return default };
        if data
            .magazine_stats(default)
            .is_some_and(|m| m.capacity >= charges)
        {
            return default;
        }
        gun.magazines
            .values()
            .flatten()
            .filter_map(|name| {
                let kind = data.item_kind(name)?;
                let capacity = data.magazine_stats(kind)?.capacity;
                self.accepts_round(gun, Some(kind), ammo).then_some((
                    capacity < charges,
                    capacity.abs_diff(charges),
                    name,
                    kind,
                ))
            })
            .min()
            .map_or(default, |(_, _, _, kind)| kind)
    }
}

#[cfg(test)]
mod default_mag_tests {
    use super::*;
    use crate::{MapSpec, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
        })
    }

    fn world_at(wave: Wave) -> World<'static> {
        let data = data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": [".....", "....."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w
    }

    /// Why: ground-spawned magazines with a positive BN `count` (such as garage
    /// `weldtank` and `tinyweldtank`, `#387`) must spawn filled with their
    /// default ammo (`oxyacetylene`), while explicit empty overrides and
    /// pre-gate worlds stay empty.
    /// Setup: settle `weldtank`, `tinyweldtank`, and explicit-empty variants on
    /// `Wave::CURRENT` and `Wave::of_release("0.270.0")`.
    #[test]
    fn ground_magazines_load_default_count_and_respect_empty_and_wave() {
        let data = data();
        let weldgas = data.item_kind("oxyacetylene").unwrap();
        let at = Point { x: 2, y: 1 };

        let mut cur = world_at(Wave::CURRENT);
        for (item_id, expected) in [("weldtank", 240u16), ("tinyweldtank", 60u16)] {
            let kind = data.item_kind(item_id).unwrap();
            let id = cur.insert_items(kind, 1, Some(at)).unwrap();
            let found = Found {
                first: id,
                count: 1,
                firearm: None,
                state: Some(FoundState::plain(42)),
            };
            cur.settle_items(vec![found], None, false).unwrap();
            let load = cur.items.ammo.loads.get(&id).map(|l| (l.ammo, l.rounds));
            assert_eq!(load, Some((weldgas, expected)), "{item_id}");
        }

        // Explicit `charges: 0` on the spawned piece must remain empty.
        let wt = data.item_kind("weldtank").unwrap();
        let empty_id = cur.insert_items(wt, 1, Some(at)).unwrap();
        cur.settle_items(
            vec![Found {
                first: empty_id,
                count: 1,
                firearm: None,
                state: Some(FoundState::fixed_charges(42, 0)),
            }],
            None,
            false,
        )
        .unwrap();
        assert!(!cur.items.ammo.loads.contains_key(&empty_id));

        // Pre-gate wave (`0.270.0`) preserves empty ground magazines.
        let mut old = world_at(Wave::of_release("0.270.0").unwrap());
        let old_id = old.insert_items(wt, 1, Some(at)).unwrap();
        old.settle_items(
            vec![Found {
                first: old_id,
                count: 1,
                firearm: None,
                state: Some(FoundState::plain(42)),
            }],
            None,
            false,
        )
        .unwrap();
        assert!(!old.items.ammo.loads.contains_key(&old_id));

        // Vehicle-cargo helper also populates `weldtank` with 240 rounds.
        let cargo_id = cur.insert_items(wt, 1, None).unwrap();
        cur.load_new_magazine(cargo_id, cargo_id, wt, None);
        assert_eq!(
            cur.items
                .ammo
                .loads
                .get(&cargo_id)
                .map(|l| (l.ammo, l.rounds)),
            Some((weldgas, 240))
        );
    }
}
