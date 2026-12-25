//! Fuel tank leaking and explosions from BN `src/vehicle/vehicle.cpp`:
//! `leak_fuel`, `explode_fuel`, and `damage_direct` fuel-tank handling.
//! Blasts are queued through the common [`BlastQueue::push_fuel`] path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::damage::BrokenPart;
use super::World;
use crate::random::Random;
use crate::world::gates;
use crate::world::items::has_flag;
use crate::world::ranged::BlastQueue;
use crate::{DamageType, ExplosionStats, Point};

const LEAK_SALT: u64 = 0x6c65_616b_5f66_7565;
const EXPLODE_SALT: u64 = 0x6578_706c_5f66_7565;
/// BN `explosion_handler::power_to_dmg_mult` (`src/explosion.h:49`).
const POWER_TO_DMG_MULT: f64 = 2.0 / 15.0;

/// BN `explosion_handler::blast_radius_from_legacy(power, 0.7)`.
fn blast_radius(power: u16) -> u16 {
    let damage = f64::from(power) * POWER_TO_DMG_MULT;
    let radius = damage.powf(0.25) * (0.75_f64.ln() / 0.7_f64.ln());
    radius.ceil().max(1.0) as u16
}

/// BN `fuel_explosion` (`fuel.explosion_data` in `data/json/items/fuel.json`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FuelExplosion {
    pub chance_hot: u32,
    pub chance_cold: u32,
    pub factor: f64,
    pub fiery: bool,
    pub size_factor: f64,
}

impl FuelExplosion {
    /// BN `one_in(chance)` denominator for the given incoming damage type.
    pub fn chance(&self, damage: DamageType) -> u32 {
        if damage == DamageType::Heat {
            self.chance_hot
        } else {
            self.chance_cold
        }
    }

    /// BN `explode_fuel` blast power formula (`src/vehicle/vehicle.cpp:7057-7061`).
    pub fn power(&self, charges: u32) -> u16 {
        let exponent = (self.factor / -5000.0) * (f64::from(charges) * self.size_factor);
        let raw = 120.0 * (1.0 - exponent.exp());
        raw.clamp(0.0, f64::from(u16::MAX)) as u16
    }

    fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            chance_hot: obj.get("chance_hot")?.as_u64()? as u32,
            chance_cold: obj.get("chance_cold")?.as_u64()? as u32,
            factor: obj.get("factor")?.as_f64()?,
            fiery: obj.get("fiery").and_then(Value::as_bool).unwrap_or(false),
            size_factor: obj.get("size_factor")?.as_f64()?,
        })
    }
}

fn scan_json_file(
    path: &Path,
    direct: &mut BTreeMap<String, FuelExplosion>,
    parents: &mut BTreeMap<String, String>,
) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let stripped = json_strip_comments::StripComments::new(text.as_bytes());
    let Ok(Value::Array(items)) = serde_json::from_reader(stripped) else {
        return;
    };
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        if let Some(parent) = item.get("copy-from").and_then(Value::as_str) {
            parents.insert(id.to_owned(), parent.to_owned());
        }
        if let Some(data) = item
            .get("fuel")
            .and_then(|f| f.get("explosion_data"))
            .and_then(FuelExplosion::from_json)
        {
            direct.insert(id.to_owned(), data);
        }
    }
}

fn scan_json_dir(
    dir: &Path,
    direct: &mut BTreeMap<String, FuelExplosion>,
    parents: &mut BTreeMap<String, String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            scan_json_dir(&path, direct, parents);
        } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
            scan_json_file(&path, direct, parents);
        }
    }
}

/// Lazily loads `fuel.explosion_data` from `items/` and mod files, resolving `copy-from`.
pub(crate) fn load_fuel_explosions(
    source: Option<&Path>,
    mod_files: &[PathBuf],
) -> BTreeMap<String, FuelExplosion> {
    let mut direct = BTreeMap::new();
    let mut parents = BTreeMap::new();
    if let Some(root) = source {
        scan_json_dir(&root.join("items"), &mut direct, &mut parents);
    }
    for path in mod_files {
        if path.is_dir() {
            scan_json_dir(path, &mut direct, &mut parents);
        } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
            scan_json_file(path, &mut direct, &mut parents);
        }
    }
    let mut resolved = direct.clone();
    for id in parents.keys() {
        if resolved.contains_key(id) {
            continue;
        }
        let mut cur = id.as_str();
        for _ in 0..8 {
            let Some(parent) = parents.get(cur) else {
                break;
            };
            if let Some(&data) = direct.get(parent) {
                resolved.insert(id.clone(), data);
                break;
            }
            cur = parent.as_str();
        }
    }
    resolved
}

/// Summary of leaking and exploding a broken fuel tank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FuelLeakOutcome {
    pub leaked: u32,
    pub exploded_power: Option<u16>,
}

impl World<'_> {
    fn is_fluid_tank(&self, vehicle: u32, part: usize) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.vehicle(vehicle)
            .and_then(|v| v.parts.get(part))
            .and_then(|p| fleet.data.parts().get(&p.part))
            .is_some_and(|d| d.flags.contains("FLUIDTANK"))
    }

    /// Handles leaking and potential fuel explosion for one broken vehicle part.
    /// Strictly gated on `gates::VEH_FUEL_LEAK`.
    pub(super) fn settle_broken_fuel(&mut self, broken: &BrokenPart) -> FuelLeakOutcome {
        if !self.in_wave(gates::VEH_FUEL_LEAK) {
            return FuelLeakOutcome::default();
        }
        let leaked = self.leak_broken_tank(broken);
        let exploded_power = self.explode_broken_fuel(broken);
        FuelLeakOutcome {
            leaked,
            exploded_power,
        }
    }

    /// Rolls `explode_fuel` for a surviving fuel store hit by `kind` (matching
    /// BN `vehicle::damage_direct`, including `DT_HEAT` below threshold). If it
    /// detonates, the part is broken and emptied and the blast is queued via
    /// [`BlastQueue::push_fuel`].
    pub(super) fn try_explode_surviving_fuel(
        &mut self,
        vehicle: u32,
        part: usize,
        kind: DamageType,
    ) -> Option<u16> {
        if !self.in_wave(gates::VEH_FUEL_LEAK) || !self.is_fluid_tank(vehicle, part) {
            return None;
        }
        let (position, fuel_id, charges) = {
            let v = self.vehicle(vehicle)?;
            let p = v.parts.get(part)?;
            if p.hp == 0 || p.charges == 0 {
                return None;
            }
            (v.position(p.offset)?, p.fuel.clone()?, p.charges)
        };
        let data = *self.map.catalog().fuel_explosion(&fuel_id)?;
        let chance = data.chance(kind);
        if chance == 0 {
            return None;
        }
        let seed = self.elapsed_moves
            ^ (u64::from(vehicle) << 24)
            ^ (part as u64)
            ^ u64::from(kind as u8)
            ^ EXPLODE_SALT;
        let mut rolls = Random(seed);
        if rolls.below(u64::from(chance)) != 0 {
            return None;
        }
        let power = data.power(charges);
        if power == 0 {
            return None;
        }
        let v = self.vehicle_mut(vehicle);
        v.parts[part].hp = 0;
        v.parts[part].charges = 0;
        v.parts[part].liquid = None;
        self.refresh_vehicle_sight();
        let stats = ExplosionStats {
            damage: power,
            radius: blast_radius(power),
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Bash,
            fragment_armor_percent: 0,
        };
        let mut queue = BlastQueue::default();
        queue.push_fuel(position, stats, data.fiery);
        queue.resolve(self);
        Some(power)
    }

    /// BN `vehicle::leak_fuel`: spreads remaining liquid fuel from a `FLUIDTANK`
    /// across tiles accepted by `place_ground_stack` within distance 1 in chunks
    /// of `rng(0, max(remaining / 3, 1))`, conserving the total charge count.
    pub(in crate::world) fn leak_broken_tank(&mut self, broken: &BrokenPart) -> u32 {
        if !self.is_fluid_tank(broken.vehicle, broken.part) {
            return 0;
        }
        let Some(fuel_id) = broken.fuel.as_deref() else {
            return 0;
        };
        if broken.charges == 0 {
            return 0;
        }
        let Some(item_kind) = self.map.catalog().item_kind(fuel_id) else {
            return 0;
        };
        let Some(def) = self.map.catalog().item_definition(fuel_id) else {
            return 0;
        };
        if !def.liquid || !def.count_by_charges {
            return 0;
        }
        let width = i32::from(self.map.width());
        let height = i32::from(self.map.height());
        let mut tiles = Vec::new();
        for dy in -1..=1_i32 {
            let y = i32::from(broken.position.y) + dy;
            if !(0..height).contains(&y) {
                continue;
            }
            for dx in -1..=1_i32 {
                let x = i32::from(broken.position.x) + dx;
                if !(0..width).contains(&x) {
                    continue;
                }
                let p = Point {
                    x: x as u16,
                    y: y as u16,
                };
                if self.map.at(p).is_some_and(|cell| {
                    self.map.supported(cell)
                        && (cell.terrain.cost > 0 || has_flag(cell, "PLACE_ITEM"))
                }) {
                    tiles.push(p);
                }
            }
        }
        let seed = self.elapsed_moves
            ^ (u64::from(broken.vehicle) << 16)
            ^ (broken.part as u64)
            ^ LEAK_SALT;
        let mut rolls = Random(seed);
        let mut remaining = broken.charges;
        let mut leaked = 0_u32;
        while remaining > 0 && !tiles.is_empty() {
            let max_step = (remaining / 3).max(1);
            let qty = rolls.below(u64::from(max_step) + 1) as u32;
            if qty == 0 {
                continue;
            }
            let qty = qty.min(remaining).min(u32::from(u16::MAX));
            let idx = rolls.below(tiles.len() as u64) as usize;
            let tile = tiles[idx];
            if self.place_ground_stack(tile, item_kind, qty as u16).is_ok() {
                remaining -= qty;
                leaked += qty;
            } else {
                tiles.swap_remove(idx);
            }
        }
        leaked
    }

    /// BN `vehicle::explode_fuel`: rolls `one_in(chance_hot / chance_cold)` based
    /// on incoming damage type and queues a blast through [`BlastQueue::push_fuel`].
    pub(in crate::world) fn explode_broken_fuel(&mut self, broken: &BrokenPart) -> Option<u16> {
        let fuel_id = broken.fuel.as_deref()?;
        if broken.charges == 0 {
            return None;
        }
        let data = *self.map.catalog().fuel_explosion(fuel_id)?;
        let chance = data.chance(broken.damage);
        if chance == 0 {
            return None;
        }
        let seed = self.elapsed_moves
            ^ (u64::from(broken.vehicle) << 24)
            ^ (broken.part as u64)
            ^ EXPLODE_SALT;
        let mut rolls = Random(seed);
        if rolls.below(u64::from(chance)) != 0 {
            return None;
        }
        let power = data.power(broken.charges);
        if power == 0 {
            return None;
        }
        let stats = ExplosionStats {
            damage: power,
            radius: blast_radius(power),
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Bash,
            fragment_armor_percent: 0,
        };
        let mut queue = BlastQueue::default();
        queue.push_fuel(broken.position, stats, data.fiery);
        queue.resolve(self);
        Some(power)
    }
}
