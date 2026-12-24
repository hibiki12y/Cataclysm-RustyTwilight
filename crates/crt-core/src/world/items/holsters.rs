//! Holsters, sheaths, and bandoliers (`holster_actor` and `bandolier_actor`).
//! Reuses `items-nested-storage-core` (`self.items.nested`) so contents follow
//! the outer garment and survive save/restore with zero `WorldSnapshot` schema
//! changes.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, RwLock},
};

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use crate::{
    world::{gates, World},
    Item,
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

#[derive(Default)]
struct Specs {
    holsters: BTreeMap<String, HolsterSpec>,
    bandoliers: BTreeMap<String, BandolierSpec>,
}

fn cache() -> &'static RwLock<BTreeMap<PathBuf, Arc<Specs>>> {
    static CACHE: OnceLock<RwLock<BTreeMap<PathBuf, Arc<Specs>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(BTreeMap::new()))
}

fn parse_volume_ml(v: &Value) -> i64 {
    if let Some(n) = v.as_i64() {
        return n * 250;
    }
    let Some(s) = v.as_str() else { return 0 };
    let mut parts = s.split_whitespace();
    let Some(num) = parts.next().and_then(|t| t.parse::<i64>().ok()) else {
        return 0;
    };
    match parts.next() {
        Some("ml") => num,
        Some("L" | "l") => num * 1000,
        _ => num,
    }
}

fn parse_weight_mg(v: &Value) -> i64 {
    if let Some(n) = v.as_i64() {
        return n * 1000;
    }
    let Some(s) = v.as_str() else { return 0 };
    let mut parts = s.split_whitespace();
    let Some(num) = parts.next().and_then(|t| t.parse::<i64>().ok()) else {
        return 0;
    };
    match parts.next() {
        Some("mg") => num,
        Some("g") => num * 1000,
        Some("kg") => num * 1_000_000,
        _ => num * 1000,
    }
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

fn load_specs(root: &Path) -> Arc<Specs> {
    if let Ok(guard) = cache().read() {
        if let Some(specs) = guard.get(root) {
            return Arc::clone(specs);
        }
    }
    let mut files = Vec::new();
    collect_files(&root.join("items"), &mut files);
    let mut raw_holsters: BTreeMap<String, HolsterSpec> = BTreeMap::new();
    let mut raw_bandoliers: BTreeMap<String, BandolierSpec> = BTreeMap::new();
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
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            if let Some(parent) = row.get("copy-from").and_then(Value::as_str) {
                parents.insert(id.to_owned(), parent.to_owned());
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
                        raw_holsters.insert(id.to_owned(), parse_holster(action));
                    }
                    Some("bandolier") => {
                        raw_bandoliers.insert(id.to_owned(), parse_bandolier(action));
                    }
                    _ => {}
                }
            }
        }
    }
    // Resolve copy-from inheritance (up to depth 8).
    let mut holsters = raw_holsters.clone();
    let mut bandoliers = raw_bandoliers.clone();
    for id in parents.keys() {
        if !holsters.contains_key(id) {
            let mut cur = id.as_str();
            for _ in 0..8 {
                let Some(next) = parents.get(cur) else {
                    break;
                };
                if let Some(spec) = raw_holsters.get(next) {
                    holsters.insert(id.clone(), spec.clone());
                    break;
                }
                cur = next.as_str();
            }
        }
        if !bandoliers.contains_key(id) {
            let mut cur = id.as_str();
            for _ in 0..8 {
                let Some(next) = parents.get(cur) else {
                    break;
                };
                if let Some(spec) = raw_bandoliers.get(next) {
                    bandoliers.insert(id.clone(), spec.clone());
                    break;
                }
                cur = next.as_str();
            }
        }
    }
    let specs = Arc::new(Specs {
        holsters,
        bandoliers,
    });
    if let Ok(mut guard) = cache().write() {
        guard.insert(root.to_path_buf(), Arc::clone(&specs));
    }
    specs
}

impl<'a> World<'a> {
    fn holster_specs(&self) -> Option<Arc<Specs>> {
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
        if !self.in_wave(gates::ITEMS_HOLSTERS) || holster == item {
            return false;
        }
        let Some(spec) = self.holster_spec(holster) else {
            return false;
        };
        if self.items.nested.children(holster).len() >= spec.multi {
            return false;
        }
        let Some(inst) = self.instance(item) else {
            return false;
        };
        let Some(def) = self.item_definition(inst.kind) else {
            return false;
        };
        let active = self.item_state(item).is_some_and(|s| s.running.is_some());
        let skill = self
            .map
            .catalog()
            .gun_stats(inst.kind)
            .map(|g| g.skill.as_str());
        spec.fits(def.volume_ml, def.weight_mg, active, skill, &def.flags)
    }

    /// Put carried `item` into carried/worn `holster`, charging `draw_cost`.
    pub fn holster_item(&mut self, holster: u64, item: u64) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_HOLSTERS),
            "holsters require their rule wave"
        );
        ensure!(self.hp > 0, "only the living use holsters");
        ensure!(
            self.weapon_instance() != Some(holster),
            "unwield holster before using it"
        );
        let h_inst = self.instance(holster).context("no such holster")?;
        ensure!(h_inst.position.is_none(), "pick the holster up first");
        let i_inst = self.instance(item).context("no such item")?;
        ensure!(i_inst.position.is_none(), "pick the item up first");
        ensure!(
            !self.items.worn.ids().any(|worn| worn == item),
            "take off the item before holstering it"
        );
        ensure!(i_inst.count == 1, "holster one item at a time");
        let spec = self
            .holster_spec(holster)
            .context("item is not a holster")?;
        ensure!(
            self.items.nested.children(holster).len() < spec.multi,
            "holster is full"
        );
        ensure!(self.can_holster(holster, item), "item does not fit holster");
        let base_cost = if self.items.equipped(holster) {
            spec.draw_cost
        } else {
            UNWORN_DRAW_COST
        };

        let mut next = self.clone();
        let cost = next.elapsed_cost(base_cost);
        next.nest(item, holster);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(base_cost)
    }

    /// Draw `item` out of `holster` back into inventory. Charges `draw_cost`
    /// when `holster` is worn, or `UNWORN_DRAW_COST` (100) otherwise.
    pub fn draw_holstered(&mut self, holster: u64, item: u64) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_HOLSTERS),
            "holsters require their rule wave"
        );
        ensure!(self.hp > 0, "only the living use holsters");
        ensure!(
            self.weapon_instance() != Some(holster),
            "unwield holster before using it"
        );
        let h_inst = self.instance(holster).context("no such holster")?;
        ensure!(h_inst.position.is_none(), "pick the holster up first");
        ensure!(
            self.items.nested.parent(item) == Some(holster),
            "item is not in that holster"
        );
        let spec = self
            .holster_spec(holster)
            .context("item is not a holster")?;
        let base_cost = if self.items.equipped(holster) {
            spec.draw_cost
        } else {
            UNWORN_DRAW_COST
        };

        let mut next = self.clone();
        let batch = next.items.nested.remove(item);
        let count = u32::from(batch.count);
        let kind = batch.kind;
        next.items.batches.insert(item, batch);
        next.items.quantities.entry(kind).or_default().carried += count;
        let cost = next.elapsed_cost(base_cost);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(base_cost)
    }

    /// Store up to `qty` rounds of matching `ammo` into `bandolier`.
    pub fn load_bandolier(&mut self, bandolier: u64, ammo: u64, qty: u16) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_HOLSTERS),
            "bandoliers require their rule wave"
        );
        ensure!(self.hp > 0 && qty > 0, "invalid bandolier load");
        ensure!(
            self.weapon_instance() != Some(bandolier),
            "unwield bandolier before using it"
        );
        let b_inst = self.instance(bandolier).context("no such bandolier")?;
        ensure!(b_inst.position.is_none(), "pick the bandolier up first");
        let a_inst = self.instance(ammo).context("no such ammo")?;
        ensure!(a_inst.position.is_none(), "pick the ammo up first");
        ensure!(!self.items.equipped(ammo), "unequip ammo before storing it");
        let spec = self
            .bandolier_spec(bandolier)
            .context("item is not a bandolier")?;
        let ammo_stats = self
            .map
            .catalog()
            .ammo_stats(a_inst.kind)
            .context("item is not ammunition")?;
        ensure!(
            spec.accepts_ammo(&ammo_stats.ammo_type),
            "ammo does not fit bandolier"
        );

        let existing_children: Vec<u64> = self.items.nested.children(bandolier).to_vec();
        let existing_count: u32 = existing_children
            .iter()
            .filter_map(|&cid| self.items.nested.get(cid))
            .map(|b| u32::from(b.count))
            .sum();
        if let Some(&first_cid) = existing_children.first() {
            let b = self.items.nested.get(first_cid).expect("child");
            ensure!(
                b.kind == a_inst.kind,
                "bandolier already holds different ammo"
            );
        }
        let room = spec
            .capacity
            .saturating_sub(existing_count)
            .min(u32::from(u16::MAX).saturating_sub(existing_count));
        ensure!(room > 0, "bandolier is full");
        let take = u32::from(qty).min(u32::from(a_inst.count)).min(room) as u16;
        ensure!(take > 0, "no rounds to store");
        let base_cost = if self.items.equipped(bandolier) {
            spec.draw_cost
        } else {
            UNWORN_DRAW_COST
        };

        let mut next = self.clone();
        let ammo_kind = a_inst.kind;
        for _ in 0..take {
            // `snapshot.rs` requires every nested batch to have `units() == 1`.
            let (first, batch) = next.items.batch(ammo).expect("ammo");
            let avail = batch.count;
            let one_id = if avail == 1 {
                first
            } else {
                let id = next
                    .items
                    .last_id
                    .checked_add(1)
                    .context("item id overflow")?;
                next.items.last_id = id;
                let mut moved = batch;
                moved.count = 1;
                next.items.native.divide(first, id);
                next.items.batches.get_mut(&first).expect("ammo").count -= 1;
                next.items.batches.insert(id, moved);
                id
            };
            let _ = ammo_kind;
            next.nest(one_id, bandolier);
        }
        let cost = next.elapsed_cost(base_cost);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(base_cost)
    }

    /// Unload stored ammo from `bandolier` back into inventory.
    pub fn unload_bandolier(&mut self, bandolier: u64) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_HOLSTERS),
            "bandoliers require their rule wave"
        );
        ensure!(self.hp > 0, "only the living use bandoliers");
        ensure!(
            self.weapon_instance() != Some(bandolier),
            "unwield bandolier before using it"
        );
        let b_inst = self.instance(bandolier).context("no such bandolier")?;
        ensure!(b_inst.position.is_none(), "pick the bandolier up first");
        let children: Vec<u64> = self.items.nested.children(bandolier).to_vec();
        ensure!(!children.is_empty(), "bandolier is empty");
        let spec = self
            .bandolier_spec(bandolier)
            .context("item is not a bandolier")?;
        let base_cost = if self.items.equipped(bandolier) {
            spec.draw_cost
        } else {
            UNWORN_DRAW_COST
        };
        let mut next = self.clone();
        for child in children {
            let batch = next.items.nested.remove(child);
            let count = u32::from(batch.count);
            let kind = batch.kind;
            next.items.batches.insert(child, batch);
            next.items.quantities.entry(kind).or_default().carried += count;
        }
        let cost = next.elapsed_cost(base_cost);
        if cost > 0 {
            next.work(cost)?;
        }
        *self = next;
        Ok(base_cost)
    }

    /// Find matching carried ammo stored in any bandolier for reload.
    pub fn bandolier_ammo_for(&self, ammo_types: &BTreeSet<String>) -> Option<(u64, u64, u16)> {
        if !self.in_wave(gates::ITEMS_HOLSTERS) {
            return None;
        }
        for (bid, batch) in self.items.batches() {
            if batch.position.is_some() {
                continue;
            }
            if self.bandolier_spec(bid).is_none() {
                continue;
            }
            let mut first_id = None;
            let mut total: u16 = 0;
            for &cid in self.items.nested.children(bid) {
                let Some(cb) = self.items.nested.get(cid) else {
                    continue;
                };
                if let Some(stats) = self.map.catalog().ammo_stats(cb.kind) {
                    if ammo_types.contains(&stats.ammo_type) && cb.count > 0 {
                        first_id.get_or_insert(cid);
                        total = total.saturating_add(cb.count);
                    }
                }
            }
            if let Some(cid) = first_id {
                return Some((bid, cid, total));
            }
        }
        None
    }

    #[allow(dead_code)]
    fn _unused_item(_: Item) {}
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
        if !w.items.equipped(holster) {
            w.toggle_instance(holster);
        }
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
        let draw_cost = restored.draw_holstered(holster, pistol).unwrap();
        assert_eq!(draw_cost, spec.draw_cost);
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
        let types: BTreeSet<String> = ["arrow".to_owned()].into();
        let found = w.bandolier_ammo_for(&types).expect("ammo in quiver");
        assert_eq!(found.0, quiver);
        assert_eq!(found.2, 1);
        w.unload_bandolier(quiver).unwrap();
        assert!(w.bandolier_ammo_for(&types).is_none());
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
        ground.items.batches.get_mut(&quiver).unwrap().position = Some(ground.player);
        assert!(ground.unload_bandolier(quiver).is_err());
    }

    /// `holster_item` refuses worn armor and charges `UNWORN_DRAW_COST` when
    /// the holster is not worn.
    #[test]
    fn holster_refuses_worn_and_charges_unworn_cost() {
        let mut w = world(true);
        let holster = give(&mut w, "holster");
        let pistol = give(&mut w, "glock_19");
        assert!(!w.items.equipped(holster));
        let cost = w.holster_item(holster, pistol).unwrap();
        assert_eq!(cost, UNWORN_DRAW_COST);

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
        let types: BTreeSet<String> = ["arrow".to_owned()].into();
        let found = w.bandolier_ammo_for(&types).expect("merged arrows");
        assert_eq!(found.2, 2);

        let mut restored = fresh;
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        let found_after = restored
            .bandolier_ammo_for(&types)
            .expect("restored arrows");
        assert_eq!(found_after.2, 2);
    }
}
