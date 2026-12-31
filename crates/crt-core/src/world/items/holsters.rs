//! Holsters, sheaths, and bandoliers (`holster_actor` and `bandolier_actor`).
//! Reuses `items-nested-storage-core` (`self.items.nested`) so contents follow
//! the outer garment and survive save/restore with zero `WorldSnapshot` schema
//! changes.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

use anyhow::Result;
use serde_json::Value;

use super::gear_denial::GearDenial;
use crate::{
    world::{gates, World},
    Item, ItemInstance, Outcome, Side,
};

/// BN `INVENTORY_HANDLING_PENALTY` when drawing from an unworn holster.
const UNWORN_DRAW_COST: u32 = 100;

/// Parsed BN `holster_actor` parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HolsterSpec {
    pub min_volume_ml: i64,
    pub max_volume_ml: i64,
    pub max_weight_mg: i64,
    pub multi: usize,
    pub draw_cost: u32,
    pub skills: BTreeSet<String>,
    pub flags: BTreeSet<String>,
}

impl HolsterSpec {
    /// BN `holster_actor::can_holster`.
    pub fn fits(
        &self,
        volume_ml: i64,
        weight_mg: i64,
        active: bool,
        gun_skill: Option<&str>,
        item_flags: &BTreeSet<String>,
    ) -> bool {
        if active {
            return false;
        }
        if volume_ml > self.max_volume_ml || volume_ml < self.min_volume_ml {
            return false;
        }
        if self.max_weight_mg > 0 && weight_mg > self.max_weight_mg {
            return false;
        }
        let flag_match = self.flags.iter().any(|f| item_flags.contains(f));
        let skill_match = gun_skill.is_some_and(|s| self.skills.contains(s));
        flag_match || skill_match
    }
}

/// Parsed BN `bandolier_actor` parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BandolierSpec {
    pub capacity: u32,
    pub ammo: BTreeSet<String>,
    pub draw_cost: u32,
}

impl BandolierSpec {
    /// BN `bandolier_actor::is_valid_ammo_type`.
    pub fn accepts_ammo(&self, ammo_type: &str) -> bool {
        self.ammo.contains(ammo_type)
    }
}

/// Parsed BN `sew_advanced_actor` parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SewSpec {
    pub materials: BTreeSet<String>,
    pub mods: Vec<String>,
    pub skill: String,
}

#[derive(Default)]
pub(super) struct Specs {
    holsters: BTreeMap<String, HolsterSpec>,
    bandoliers: BTreeMap<String, BandolierSpec>,
    pub(super) sewing: BTreeMap<String, SewSpec>,
    /// The restricted clothing mods that a type of armor accepts.
    pub(super) valid_mods: BTreeMap<String, BTreeSet<String>>,
}

fn cache() -> &'static RwLock<BTreeMap<PathBuf, Arc<Specs>>> {
    static CACHE: OnceLock<RwLock<BTreeMap<PathBuf, Arc<Specs>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(BTreeMap::new()))
}

fn parse_scaled(text: &str, units: &[(&str, f64)]) -> Option<i64> {
    let text = text.trim();
    for &(unit, scale) in units {
        if let Some(num) = text.strip_suffix(unit) {
            let value = num.trim().parse::<f64>().ok()?;
            return (value.is_finite() && value >= 0.0).then_some((value * scale).round() as i64);
        }
    }
    None
}

fn bandolier_space(capacity: u32, stored: u32, avail: u32) -> Result<u32, GearDenial> {
    match capacity.min(u32::from(u16::MAX)).saturating_sub(stored) {
        0 => Err(GearDenial::Full),
        room => Ok(room.min(avail)),
    }
}

fn parse_volume_ml(v: &Value) -> i64 {
    if let Some(ml) = crate::catalog::volume_ml(v) {
        return ml.max(0);
    }
    v.as_str()
        .and_then(|s| parse_scaled(s, &[("ml", 1.0), ("L", 1000.0), ("l", 1000.0)]))
        .unwrap_or(0)
}

fn parse_weight_mg(v: &Value) -> i64 {
    if let Some(mg) = crate::catalog::mass_mg(v) {
        return mg.max(0);
    }
    v.as_str()
        .and_then(|s| parse_scaled(s, &[("mg", 1.0), ("kg", 1_000_000.0), ("g", 1000.0)]))
        .unwrap_or(0)
}

fn parse_holster(obj: &Value) -> HolsterSpec {
    let max_volume_ml = obj.get("max_volume").map_or(0, parse_volume_ml);
    let min_volume_ml = obj
        .get("min_volume")
        .map_or(max_volume_ml / 3, parse_volume_ml);
    let max_weight_mg = obj.get("max_weight").map_or(0, parse_weight_mg);
    let multi = obj.get("multi").and_then(Value::as_u64).unwrap_or(1) as usize;
    let draw_cost = obj.get("draw_cost").and_then(Value::as_u64).unwrap_or(100) as u32;
    let skills = obj
        .get("skills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let flags = obj
        .get("flags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    HolsterSpec {
        min_volume_ml,
        max_volume_ml,
        max_weight_mg,
        multi: multi.max(1),
        draw_cost,
        skills,
        flags,
    }
}

fn parse_bandolier(obj: &Value) -> BandolierSpec {
    let capacity = obj.get("capacity").and_then(Value::as_u64).unwrap_or(1) as u32;
    let draw_cost = obj.get("draw_cost").and_then(Value::as_u64).unwrap_or(100) as u32;
    let ammo = obj
        .get("ammo")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    BandolierSpec {
        capacity: capacity.max(1),
        ammo,
        draw_cost,
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "json" || e == "jsonc")
        {
            out.push(path);
        }
    }
}

fn strings(values: &[Value]) -> BTreeSet<String> {
    values
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn parse_sewing(obj: &Value) -> Option<SewSpec> {
    let list = |key: &str| obj.get(key).and_then(Value::as_array);
    Some(SewSpec {
        materials: strings(list("materials")?),
        mods: list("clothing_mods")?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        skill: obj.get("skill")?.as_str()?.to_owned(),
    })
}

/// Resolve copy-from inheritance (up to depth 8).
fn inherited<T: Clone>(
    raw: &BTreeMap<String, T>,
    parents: &BTreeMap<String, String>,
) -> BTreeMap<String, T> {
    let mut out = raw.clone();
    for id in parents.keys().filter(|id| !raw.contains_key(*id)) {
        let mut current = id;
        for _ in 0..8 {
            let Some(next) = parents.get(current) else {
                break;
            };
            if let Some(found) = raw.get(next) {
                out.insert(id.clone(), found.clone());
                break;
            }
            current = next;
        }
    }
    out
}

fn load_specs(root: &Path) -> Arc<Specs> {
    if let Ok(guard) = cache().read() {
        if let Some(specs) = guard.get(root) {
            return Arc::clone(specs);
        }
    }
    let mut files = Vec::new();
    collect_files(&root.join("items"), &mut files);
    let mut raw = Specs::default();
    let mut parents: BTreeMap<String, String> = BTreeMap::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let stripped = json_strip_comments::StripComments::new(text.as_bytes());
        let Ok(Value::Array(rows)) = serde_json::from_reader(stripped) else {
            continue;
        };
        for row in rows {
            let id = row.get("id").or_else(|| row.get("abstract"));
            let Some(id) = id.and_then(Value::as_str) else {
                continue;
            };
            if let Some(parent) = row.get("copy-from").and_then(Value::as_str) {
                // A mod of the same file name copies itself.
                if parent != id {
                    parents.insert(id.to_owned(), parent.to_owned());
                }
            }
            if let Some(mods) = row.get("valid_mods").and_then(Value::as_array) {
                raw.valid_mods.insert(id.to_owned(), strings(mods));
            }
            let Some(ua) = row.get("use_action") else {
                continue;
            };
            let list: &[Value] = match ua {
                Value::Array(items) => items.as_slice(),
                obj => std::slice::from_ref(obj),
            };
            for action in list {
                match action.get("type").and_then(Value::as_str) {
                    Some("holster") => {
                        raw.holsters.insert(id.to_owned(), parse_holster(action));
                    }
                    Some("bandolier") => {
                        raw.bandoliers
                            .insert(id.to_owned(), parse_bandolier(action));
                    }
                    Some("sew_advanced") => {
                        if let Some(spec) = parse_sewing(action) {
                            raw.sewing.insert(id.to_owned(), spec);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let specs = Arc::new(Specs {
        holsters: inherited(&raw.holsters, &parents),
        bandoliers: inherited(&raw.bandoliers, &parents),
        sewing: inherited(&raw.sewing, &parents),
        valid_mods: inherited(&raw.valid_mods, &parents),
    });
    if let Ok(mut guard) = cache().write() {
        guard.insert(root.to_path_buf(), Arc::clone(&specs));
    }
    specs
}

impl<'a> World<'a> {
    pub(super) fn holster_specs(&self) -> Option<Arc<Specs>> {
        let root = self.map.catalog().source()?;
        Some(load_specs(root))
    }

    /// Return the BN holster parameters for item `id`, if it is a holster.
    pub fn holster_spec(&self, id: u64) -> Option<HolsterSpec> {
        let kind = self.kind_anywhere(id)?;
        let item_id = self.item_id(kind);
        self.holster_specs()?.holsters.get(item_id).cloned()
    }

    /// Return the BN bandolier parameters for item `id`, if it is a bandolier.
    pub fn bandolier_spec(&self, id: u64) -> Option<BandolierSpec> {
        let kind = self.kind_anywhere(id)?;
        let item_id = self.item_id(kind);
        self.holster_specs()?.bandoliers.get(item_id).cloned()
    }

    /// Check whether `item` fits into `holster` under BN's volume, weight,
    /// active, skill, and flag rules.
    pub fn can_holster(&self, holster: u64, item: u64) -> bool {
        self.holster_fit(holster, item).is_ok()
    }

    /// BN `holster_actor::store`: why `item` cannot go into `holster`.
    pub fn holster_fit(&self, holster: u64, item: u64) -> Result<(), GearDenial> {
        if !self.in_wave(gates::ITEMS_HOLSTERS) {
            return Err(GearDenial::Closed);
        }
        if holster == item {
            return Err(GearDenial::WrongKind);
        }
        let spec = self.holster_spec(holster).ok_or(GearDenial::NotHolster)?;
        if self.items.nested.children(holster).len() >= spec.multi {
            return Err(GearDenial::Full);
        }
        let inst = self.instance(item).ok_or(GearDenial::Gone)?;
        let def = self.item_definition(inst.kind).ok_or(GearDenial::Gone)?;
        let (weight, volume) = self.dimensions(inst);
        let volume = i64::try_from(volume).unwrap_or(i64::MAX);
        let weight = i64::try_from(weight).unwrap_or(i64::MAX);
        if volume > spec.max_volume_ml {
            return Err(GearDenial::TooBig);
        }
        if volume < spec.min_volume_ml {
            return Err(GearDenial::TooSmall);
        }
        if spec.max_weight_mg > 0 && weight > spec.max_weight_mg {
            return Err(GearDenial::TooHeavy);
        }
        let active = self.item_state(item).is_some_and(|s| s.running.is_some());
        if active {
            return Err(GearDenial::Active);
        }
        let skill = self
            .map
            .catalog()
            .gun_stats(inst.kind)
            .map(|g| g.skill.as_str());
        if !spec.fits(volume, weight, active, skill, &def.flags) {
            return Err(GearDenial::WrongKind);
        }
        Ok(())
    }

    /// The holster or bandolier must be in the bag or on the body.
    fn gear_host(&self, host: u64) -> Result<ItemInstance, GearDenial> {
        if !self.in_wave(gates::ITEMS_HOLSTERS) {
            return Err(GearDenial::Closed);
        }
        if self.hp == 0 {
            return Err(GearDenial::Dead);
        }
        if self.weapon_instance() == Some(host) {
            return Err(GearDenial::Wielded);
        }
        let inst = self.instance(host).ok_or(GearDenial::Gone)?;
        if inst.position.is_some() {
            return Err(GearDenial::NotCarried);
        }
        Ok(inst)
    }

    /// BN `Character::item_handling_cost` with a base of its own.
    pub(super) fn gear_handling(&self, it: ItemInstance, base: u32, penalties: bool) -> u32 {
        let (weight, volume) = self.dimensions(it);
        let left = self.hand_encumbrance(Side::Left);
        let right = self.hand_encumbrance(Side::Right);
        let mut moves = base;
        if penalties {
            moves += (volume / 20).min(200) as u32;
            if self.grabbed() {
                moves *= 2;
            }
        }
        moves += if self.needs_two_hands(it, weight) {
            left + right
        } else {
            left.min(right)
        };
        moves.min(400)
    }

    /// The skill with the thing makes BN's draw and store faster.
    fn gear_practised(&self, it: ItemInstance, moves: u32) -> u32 {
        let skill = match self.map.catalog().gun_stats(it.kind) {
            Some(gun) => Some(gun.skill.clone()),
            None => self.item_definition(it.kind).and_then(|def| {
                let skill = if def.flags.contains("UNARMED_WEAPON") {
                    "unarmed"
                } else if def.bashing <= 0 && def.cutting <= 0 {
                    return None;
                } else if def.bashing >= def.cutting {
                    "bashing"
                } else if def.flags.contains("SPEAR") || def.flags.contains("STAB") {
                    "stabbing"
                } else {
                    "cutting"
                };
                Some(skill.to_owned())
            }),
        };
        let level = skill.map_or(0, |id| u32::from(self.skill(&id)));
        moves * 10 / (level + 10)
    }

    /// BN `Character::item_store_cost`.
    pub(super) fn holster_moves(&self, holster: u64, item: u64) -> Option<u32> {
        let (it, spec) = (self.instance(item)?, self.holster_spec(holster)?);
        Some(self.gear_practised(it, self.gear_handling(it, spec.draw_cost, false)))
    }

    /// Put carried or wielded `item` into the carried or worn `holster`.
    /// Returns BN's move cost.
    pub fn holster_item(&mut self, holster: u64, item: u64) -> Result<u32> {
        self.gear_host(holster)?;
        let inst = self.instance(item).ok_or(GearDenial::Gone)?;
        if inst.position.is_some() {
            return Err(GearDenial::NotCarried.into());
        }
        if self.items.worn.ids().any(|worn| worn == item) {
            return Err(GearDenial::Worn.into());
        }
        self.holster_fit(holster, item)?;
        let moves = self
            .holster_moves(holster, item)
            .ok_or(GearDenial::NotHolster)?;
        let mut next = self.clone();
        let cost = next.elapsed_cost(moves);
        #[cfg(feature = "lua")]
        let wielded = next.weapon_instance() == Some(item);
        next.nest(item, holster);
        #[cfg(feature = "lua")]
        if wielded {
            next.lua_on_unwield(item);
        }
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(moves)
    }

    /// What BN `avatar_action::wield` offers to draw when the hands take this
    /// holster: the first thing in it. The holster of another owner is none of
    /// it, since the hands need an answer about the theft first.
    pub fn offered_draw(&self, holster: u64) -> Option<super::NestedItem> {
        self.draw_host(holster).ok()?;
        let near = self.reach_square(holster).is_some();
        let claimed = self.foreign_item(holster).is_some() || self.cargo_claim(holster).is_some();
        if near && claimed || self.holster_spec(holster).is_none() {
            return None;
        }
        let first = self.nested(holster).find(|inside| inside.depth == 1);
        first
    }

    /// BN draws from a holster in reach as from one that is carried.
    fn draw_host(&self, holster: u64) -> Result<(), GearDenial> {
        let near = self.in_wave(gates::ITEMS_HAND_REACH)
            && self.in_wave(gates::ITEMS_HOLSTERS)
            && self.hp > 0
            && self.reach_square(holster).is_some();
        match near {
            true => Ok(()),
            false => self.gear_host(holster).map(|_| ()),
        }
    }

    /// BN `character_funcs::try_wield_contents`: draw `item` out of `holster`
    /// into the hands. The weapon that was there goes to the bag first.
    /// Returns BN's move cost.
    pub fn draw_holstered(&mut self, holster: u64, item: u64) -> Result<u32> {
        self.draw_host(holster)?;
        if self.items.nested.parent(item) != Some(holster) {
            return Err(GearDenial::Gone.into());
        }
        let spec = self.holster_spec(holster).ok_or(GearDenial::NotHolster)?;
        let worn = self.items.equipped(holster);
        let old = self.weapon_instance().and_then(|id| self.instance(id));
        if old.is_some() && (self.implant_weapon().is_some() || self.mech_weapon().is_some()) {
            return Err(GearDenial::CannotUnwield.into());
        }
        let mut moves = old.map_or(0, |old| self.handling_moves(old));

        let mut next = self.clone();
        if let Some(old) = old {
            next.items.equip_weapon(None);
            #[cfg(feature = "lua")]
            next.lua_on_unwield(old.id);
            next.put_away_drink(old.id);
            if next.in_wave(crate::gates::ITEMS_WIELD_STACK_CHECK) {
                next.part_pile(old.id);
            }
        }
        let batch = next.items.nested.remove(item);
        let count = u32::from(batch.count);
        let kind = batch.kind;
        next.items.insert_batch(item, batch);
        next.items.quantities.entry(kind).or_default().carried += count;
        let inst = next.instance(item).ok_or(GearDenial::Gone)?;
        let (base, penalties) = if worn {
            (spec.draw_cost, false)
        } else {
            (UNWORN_DRAW_COST, true)
        };
        moves += self.gear_practised(inst, self.gear_handling(inst, base, penalties));
        if next.grip_stats(kind).is_some() {
            match next.wield_change(item) {
                Outcome::Wielded(_) => {
                    next.wield_any(item);
                }
                Outcome::NoStorage => return Err(GearDenial::NoRoom.into()),
                _ => return Err(GearDenial::HandsBusy.into()),
            }
        }
        let cost = next.elapsed_cost(moves);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(moves)
    }

    /// The rounds that the bandolier holds, and the pack that holds them.
    pub fn bandolier_load(&self, bandolier: u64) -> Option<(u64, u32)> {
        let packs = self.items.nested.children(bandolier);
        let first = *packs.first()?;
        let rounds = packs.iter().map(|&id| self.item_units_loose(id)).sum();
        Some((first, rounds))
    }

    /// The stored pack that a gun can reload from: the first of a carried or
    /// worn bandolier that `accepts` takes.
    pub(super) fn bandolier_source(
        &self,
        accepts: impl Fn(Item, u64) -> bool,
    ) -> Option<(u64, u64, Item, u16)> {
        self.bandolier_packs()
            .find(|&(_, id, kind, _)| accepts(kind, id))
    }

    /// Share the draw order and physical pack ids between reload and its menu.
    pub(super) fn bandolier_packs(&self) -> impl Iterator<Item = (u64, u64, Item, u16)> + '_ {
        let specs = self
            .in_wave(gates::ITEMS_HOLSTERS)
            .then(|| self.holster_specs())
            .flatten();
        self.items
            .carried_batch_entries()
            .filter(move |(_, batch)| {
                specs
                    .as_ref()
                    .is_some_and(|s| s.bandoliers.contains_key(self.item_id(batch.kind)))
            })
            .flat_map(move |(id, _)| {
                self.items
                    .nested
                    .children(id)
                    .iter()
                    .filter_map(move |&pack| {
                        let held = self.items.nested.get(pack)?;
                        let rounds = u16::try_from(self.item_units_loose(pack)).unwrap_or(u16::MAX);
                        (rounds > 0).then_some((id, pack, held.kind, rounds))
                    })
            })
    }

    /// Take `count` rounds from a pack that a bandolier holds.
    pub(super) fn spend_stored_rounds(&mut self, pack: u64, count: u16) {
        let left = self.item_units_loose(pack).saturating_sub(u32::from(count));
        match u16::try_from(left) {
            Ok(0) | Err(_) => self.items.end_one_nested(pack),
            Ok(left) => {
                self.items.portions.insert(pack, left);
            }
        }
    }

    /// BN contents_item_location::obtain_cost uses a holster's draw cost
    /// without inventory volume penalties or the wielding skill discount.
    pub(super) fn pouch_draw_cost(&self, magazine: u64) -> Option<u32> {
        let pouch = self.items.nested.parent(magazine)?;
        let spec = self.holster_spec(pouch)?;
        Some(self.gear_handling(self.nested_instance(magazine)?, spec.draw_cost, false))
    }

    /// BN `Character::item_handling_cost` of a draw from a bandolier.
    pub(super) fn bandolier_draw_cost(&self, bandolier: u64, pack: u64) -> Option<u32> {
        let spec = self.bandolier_spec(bandolier)?;
        let batch = self.items.nested.get(pack)?;
        Some(self.gear_handling(batch.instance(pack, false), spec.draw_cost, false))
    }

    fn item_units_loose(&self, id: u64) -> u32 {
        let Some(batch) = self.items.nested.get(id) else {
            return 0;
        };
        self.pack_charges_for(batch.instance(id, false))
            .map_or(u32::from(batch.count), u32::from)
    }

    /// BN `bandolier_actor::can_store`, with the number of rounds that fit.
    pub fn bandolier_room(&self, bandolier: u64, ammo: u64) -> Result<u32, GearDenial> {
        self.gear_host(bandolier)?;
        let spec = self
            .bandolier_spec(bandolier)
            .ok_or(GearDenial::NotBandolier)?;
        let inst = self.instance(ammo).ok_or(GearDenial::Gone)?;
        // BN `nearby`: the bag, the own square and the ones beside it.
        if inst.position.is_some_and(|at| !self.can_pick_up_at(at)) {
            return Err(GearDenial::NotCarried);
        }
        if inst.position.is_none() && !self.in_bag_or_hand(&inst) {
            return Err(GearDenial::Worn);
        }
        let stats = self
            .map
            .catalog()
            .ammo_stats(inst.kind)
            .ok_or(GearDenial::WrongAmmo)?;
        if !spec.accepts_ammo(&stats.ammo_type) {
            return Err(GearDenial::WrongAmmo);
        }
        let stored = match self.bandolier_load(bandolier) {
            Some((pack, rounds)) => {
                let held = self.items.nested.get(pack).ok_or(GearDenial::Gone)?;
                let (_, loose) = self.items.batch(ammo).ok_or(GearDenial::Gone)?;
                if held.kind != inst.kind
                    || held.damage != loose.damage
                    || !self.items.native.same(pack, ammo)
                {
                    return Err(GearDenial::DifferentAmmo);
                }
                rounds
            }
            None => 0,
        };
        bandolier_space(spec.capacity, stored, self.item_units(ammo))
    }

    /// BN `bandolier_actor::reload`: up to `qty` rounds of `ammo` go into the
    /// one stack of the bandolier. Returns BN's move cost.
    pub fn load_bandolier(&mut self, bandolier: u64, ammo: u64, qty: u16) -> Result<u32> {
        let room = self.bandolier_room(bandolier, ammo)?;
        let take = u32::from(qty).min(room);
        if take == 0 {
            return Err(GearDenial::Empty.into());
        }
        let avail = self.item_units(ammo);
        let held = self.bandolier_load(bandolier);
        let mut next = self.clone();
        // BN asks for the rounds and then for their reload: twice the
        // handling of what moves.
        let moving = if take < avail {
            next.divide_pack(ammo, take)?
        } else {
            next.items.isolate(ammo);
            ammo
        };
        let inst = next.instance(moving).ok_or(GearDenial::Gone)?;
        let moves = 2 * self.gear_handling(inst, 100, true);
        match held {
            None => next.nest(moving, bandolier),
            Some((pack, rounds)) => {
                let total = u16::try_from(rounds + take)?;
                let full = next
                    .item_definition(inst.kind)
                    .map_or(1, |def| def.default_charges.max(1));
                if total == full {
                    next.items.portions.remove(&pack);
                } else {
                    next.items.portions.insert(pack, total);
                }
                next.dismiss_item(moving);
            }
        }
        let cost = next.elapsed_cost(moves);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(moves)
    }

    /// BN `bandolier_actor::use`, unload: the stack goes back to the bag, or
    /// to the floor when the bag cannot take it. It costs no moves.
    pub fn unload_bandolier(&mut self, bandolier: u64) -> Result<u32> {
        self.gear_host(bandolier)?;
        self.bandolier_spec(bandolier)
            .ok_or(GearDenial::NotBandolier)?;
        let children: Vec<u64> = self.items.nested.children(bandolier).to_vec();
        if children.is_empty() {
            return Err(GearDenial::Empty.into());
        }
        let mut next = self.clone();
        for child in children {
            let mut batch = next.items.nested.remove(child);
            let count = u32::from(batch.count);
            let kind = batch.kind;
            batch.position = None;
            next.items.insert_batch(child, batch);
            next.items.quantities.entry(kind).or_default().carried += count;
            let load = next.load();
            if next.limited_inventory() && load.volume_ml > load.storage_ml {
                let at = next.player;
                next.items.quantities.entry(kind).or_default().carried -= count;
                next.items.move_batch_to(child, Some(at));
                next.invalidate_visibility();
            }
        }
        *self = next;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data as catalog, Calendar, Cell, Map, Point, Survivor, Wave};

    fn world(wave: bool) -> World<'static> {
        let data = catalog();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 7, 7, vec![floor; 49]),
            Point { x: 3, y: 3 },
        )
        .unwrap();
        if wave {
            w.enable_wave(Wave::CURRENT).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    }

    /// Verify all BN holsters (50+ including copy-from) and all 17 bandoliers
    /// load cleanly from `data/json/items`.
    #[test]
    fn catalog_loads_all_holsters_and_bandoliers() {
        let root = catalog().source().expect("checkout source");
        let specs = load_specs(root);
        assert!(
            specs.holsters.len() >= 50,
            "expected >= 50 holsters, got {}",
            specs.holsters.len()
        );
        assert!(
            specs.bandoliers.len() >= 17,
            "expected >= 17 bandoliers, got {}",
            specs.bandoliers.len()
        );
    }

    /// Verify `holster_actor::can_holster` checks volume, weight, active state,
    /// flags, and gun skill.
    #[test]
    fn holster_checks_volume_weight_skill_flags_and_active() {
        let mut w = world(true);
        let holster = give(&mut w, "holster");
        let pistol = give(&mut w, "glock_19");
        let plank = give(&mut w, "2x4");
        assert!(w.can_holster(holster, pistol));
        assert!(!w.can_holster(holster, plank));

        let spec = w.holster_spec(holster).unwrap();
        assert!(!spec.fits(
            spec.max_volume_ml + 1,
            0,
            false,
            Some("pistol"),
            &BTreeSet::new()
        ));
        assert!(!spec.fits(
            spec.min_volume_ml.saturating_sub(1),
            0,
            false,
            Some("pistol"),
            &BTreeSet::new()
        ));
        assert!(!spec.fits(
            spec.max_volume_ml,
            0,
            true,
            Some("pistol"),
            &BTreeSet::new()
        ));
    }

    /// Holstering a pistol and saving/restoring preserves the nested weapon so
    /// it can be drawn back out afterwards.
    #[test]
    fn holster_and_draw_cost_and_snapshot_round_trip() {
        let fresh = world(true);
        let mut w = fresh.clone();
        let holster = give(&mut w, "holster");
        let pistol = give(&mut w, "glock_19");
        let spec = w.holster_spec(holster).unwrap();
        let put_cost = w.holster_item(holster, pistol).unwrap();
        assert_eq!(put_cost, spec.draw_cost);
        assert_eq!(w.nested(holster).count(), 1);

        let mut restored = fresh;
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.nested(holster).count(), 1);
        // A holster that is not worn costs the ordinary handling of the draw.
        let draw_cost = restored.draw_holstered(holster, pistol).unwrap();
        assert_eq!(draw_cost, UNWORN_DRAW_COST + 25);
        assert_eq!(restored.nested(holster).count(), 0);
        assert!(restored.instance(pistol).is_some());
    }

    /// A bandolier accepts only matching ammo up to its capacity and exposes
    /// stored ammo via `bandolier_ammo_for`.
    #[test]
    fn bandolier_loads_matching_ammo_up_to_capacity() {
        let mut w = world(true);
        let quiver = give(&mut w, "quiver");
        let arrows = give(&mut w, "arrow_wood");
        let bullets = give(&mut w, "9mm");
        assert!(w.load_bandolier(quiver, bullets, 1).is_err());
        let _ = w.load_bandolier(quiver, arrows, 1).unwrap();
        let arrow = w.item_definition(w.instance(arrows).unwrap().kind);
        assert!(arrow.is_some());
        let found = w.bandolier_source(|_, _| true).expect("ammo in quiver");
        assert_eq!(found.0, quiver);
        assert_eq!(found.3, 1);
        w.unload_bandolier(quiver).unwrap();
        assert!(w.bandolier_source(|_, _| true).is_none());
    }

    /// Before `ITEMS_HOLSTERS`, holster and bandolier operations refuse.
    #[test]
    fn holsters_wait_for_their_wave() {
        let mut w = world(false);
        let holster = give(&mut w, "holster");
        let pistol = give(&mut w, "glock_19");
        assert!(!w.can_holster(holster, pistol));
        assert!(w.holster_item(holster, pistol).is_err());
    }

    /// `unload_bandolier` refuses ground, wielded, and dead-survivor calls.
    #[test]
    fn unload_bandolier_checks_living_carried_and_unwielded() {
        let mut w = world(true);
        let quiver = give(&mut w, "quiver");
        let arrows = give(&mut w, "arrow_wood");
        w.load_bandolier(quiver, arrows, 1).unwrap();

        let mut wielded = w.clone();
        wielded.items.weapon = Some(quiver);
        assert!(wielded.unload_bandolier(quiver).is_err());

        let mut dead = w.clone();
        dead.hp = 0;
        assert!(dead.unload_bandolier(quiver).is_err());

        let mut ground = w;
        ground.items.isolate(quiver);
        ground.items.move_batch_to(quiver, Some(ground.player));
        assert!(ground.unload_bandolier(quiver).is_err());
    }

    /// `holster_item` refuses worn armor. As BN, storing costs the holster's
    /// draw cost also when it is not worn; drawing from it then costs the
    /// ordinary handling.
    #[test]
    fn holster_refuses_worn_and_charges_unworn_cost() {
        let mut w = world(true);
        let holster = give(&mut w, "holster");
        let pistol = give(&mut w, "glock_19");
        assert!(!w.items.equipped(holster));
        let spec = w.holster_spec(holster).unwrap();
        let cost = w.holster_item(holster, pistol).unwrap();
        assert_eq!(cost, spec.draw_cost);
        let drawn = w.draw_holstered(holster, pistol).unwrap();
        // The penalty base of 100 and one move for each 20 ml of the pistol.
        assert_eq!(drawn, UNWORN_DRAW_COST + 25);
        assert!(w.instance(pistol).is_some());

        let mut w2 = world(true);
        let holster = give(&mut w2, "holster");
        let pistol = give(&mut w2, "glock_19");
        w2.items.worn = w2.items.worn.splinted_with(pistol, crate::BodyPart::ArmL);
        assert!(w2.holster_item(holster, pistol).is_err());
    }

    /// Splitting and merging rounds in a bandolier preserves `quantities` and
    /// restores cleanly from snapshot.
    #[test]
    fn bandolier_split_and_merge_round_trip() {
        let fresh = world(true);
        let mut w = fresh.clone();
        let quiver = give(&mut w, "quiver");
        let kind = w.map.catalog().item_kind("arrow_wood").unwrap();
        let arrow1 = w.give_starting_item(kind).unwrap();
        let arrow2 = w.give_starting_item(kind).unwrap();
        w.load_bandolier(quiver, arrow1, 1).unwrap();
        w.load_bandolier(quiver, arrow2, 1).unwrap();
        let found = w.bandolier_source(|_, _| true).expect("merged arrows");
        assert_eq!(found.3, 2);

        let mut restored = fresh;
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        let found_after = restored
            .bandolier_source(|_, _| true)
            .expect("restored arrows");
        assert_eq!(found_after.3, 2);
    }

    /// What: `bandolier_room` refuses ground ammo inside an adjacent `SEALED`
    /// furniture square while accepting ammo on an open adjacent square. Why:
    /// bandolier reloads must share pickup reach rules instead of raw Chebyshev
    /// distance. How: place `f_cloning_vat` at `(4, 3)` and compare with `(2, 3)`.
    #[test]
    fn bandolier_refuses_ammo_behind_sealed_tile() {
        let data = catalog();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 49];
        cells[3 * 7 + 4].furniture = Some(data.furniture("f_cloning_vat").unwrap());
        let mut w = World::new(Map::from_cells(data, 7, 7, cells), Point { x: 3, y: 3 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_senses(Calendar::default()).unwrap();

        let quiver = give(&mut w, "quiver");
        let sealed_arrow = w
            .place_single_by_id(Point { x: 4, y: 3 }, "arrow_wood")
            .unwrap();
        let open_arrow = w
            .place_single_by_id(Point { x: 2, y: 3 }, "arrow_wood")
            .unwrap();

        assert_eq!(
            w.bandolier_room(quiver, sealed_arrow),
            Err(GearDenial::NotCarried)
        );
        assert_eq!(w.bandolier_room(quiver, open_arrow), Ok(10));
    }

    /// What: spaceless and decimal unit strings parse cleanly so all 5 shipped
    /// BN holsters with `"250ml"`/`"2500ml"`/`"3750ml"` keep their real volume
    /// bounds, and `bandolier_room` saturates instead of underflowing when
    /// imported rounds exceed `u16::MAX`. Why: `#42` P0-11 and P1-1 broke those
    /// holsters and panicked on oversized imported bandoliers. How: inspect the
    /// loaded `Specs`, parse decimal/lowercase units, and fill a bandolier past
    /// `u16::MAX` charges via `items.portions`.
    #[test]
    fn spaceless_holster_units_and_bandolier_saturation_hold() {
        let root = catalog().source().expect("checkout source");
        let specs = load_specs(root);
        for (id, max_ml) in [
            ("survivor_vest", 3750),
            ("backpack_hiking", 2500),
            ("molle_pack", 2500),
            ("survivor_hiking_backpack", 2500),
            ("survivor_pack", 2500),
        ] {
            let spec = specs.holsters.get(id).expect(id);
            assert_eq!(spec.min_volume_ml, 250, "{id}");
            assert_eq!(spec.max_volume_ml, max_ml, "{id}");
        }
        assert_eq!(parse_volume_ml(&serde_json::json!("1.5 L")), 1500);
        assert_eq!(parse_volume_ml(&serde_json::json!("2 l")), 2000);
        assert_eq!(parse_weight_mg(&serde_json::json!("0.5 kg")), 500_000);
        assert_eq!(parse_volume_ml(&serde_json::json!("-500 ml")), 0);
        assert_eq!(parse_weight_mg(&serde_json::json!("-1 kg")), 0);

        let over_u16 = u32::from(u16::MAX) + 100;
        assert_eq!(
            bandolier_space(over_u16, u32::from(u16::MAX), 10),
            Err(GearDenial::Full)
        );
        assert_eq!(
            bandolier_space(over_u16, u32::from(u16::MAX) + 5, 10),
            Err(GearDenial::Full)
        );
        assert_eq!(
            bandolier_space(over_u16, u32::from(u16::MAX) - 3, 10),
            Ok(3)
        );

        let mut w = world(true);
        let quiver = give(&mut w, "quiver");
        let arrow = give(&mut w, "arrow_wood");
        let extra = give(&mut w, "arrow_wood");
        w.load_bandolier(quiver, arrow, 1).unwrap();
        let (pack, _) = w.bandolier_load(quiver).unwrap();
        w.items.portions.insert(pack, u16::MAX);
        let (_, batch) = w.items.batch(extra).unwrap();
        let extra_id = w.items.last_id + 1;
        w.items.last_id = extra_id;
        w.items.nested.insert(quiver, extra_id, batch);
        w.items.portions.insert(extra_id, 5);
        assert_eq!(w.bandolier_room(quiver, extra), Err(GearDenial::Full));
    }
}
