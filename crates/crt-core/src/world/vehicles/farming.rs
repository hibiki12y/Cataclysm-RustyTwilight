//! Vehicle farming and street-sweeping attachments, after BN
//! `src/vehicle/vehicle_use.cpp` (`transform_terrain`, `operate_reaper`,
//! `operate_planter`, `operate_scoop`).
//!
//! - Enabled `TRANSFORM_TERRAIN` (plow), `REAPER`, `PLANTER`, and `SCOOP` parts
//!   act only when the vehicle moves onto a new square (`Step::Square`).
//! - Planters draw seeds from that part's own cargo compartment and record
//!   crops via `world/settlement/crops.rs`, so they grow by the exact same
//!   rules as hand-sown crops.
//! - Reapers harvest ripe crops into that part's cargo compartment (when it
//!   also carries `CARGO` and the item fits within `size / 20` and remaining
//!   capacity), overflowing onto the ground.
//! - Scoops sweep a Chebyshev radius of 1 (ignoring `SEALED` tiles), picking
//!   up items strictly smaller than `size / 10` within remaining capacity,
//!   with a 1-in-9 chance of non-destructive bash wear.
//! - Part enabled state lives in `PartSystems::farming` so it moves with the
//!   part if another part is removed and is omitted from snapshots when off.

use super::{
    damage::Blow,
    systems::{Case, Ride, Step, System},
    BrokenPart, PartDefinition, Vehicle, VehicleCatalog, World,
};
use crate::{fingerprint::Fingerprint, random::Random, world::gates, DamageType, FieldKind, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;

/// Flags that identify a farming or scooping attachment controlled by this system.
/// Matches `PLOW` rather than `TRANSFORM_TERRAIN` so unruled engineering parts
/// such as `ROCKWHEEL` stay excluded in `lamps::arrive` and `toggle_vehicle_farming`.
const FARMING_FLAGS: [&str; 4] = ["PLOW", "PLANTER", "REAPER", "SCOOP"];

pub(super) const ROW: System = System {
    name: "farming",
    wave: gates::VEH_FARM,
    reads: &["transform_terrain", "bonus", "epower", "size"],
    check: Some(check),
    step,
    load,
    broken,
    ..System::NONE
};

#[derive(Clone, Debug, Default, Deserialize)]
struct TransformTerrain {
    #[serde(default)]
    diggable: bool,
    #[serde(default)]
    pre_flags: Vec<String>,
    #[serde(default)]
    post_terrain: Option<String>,
    #[serde(default)]
    post_furniture: Option<String>,
    #[serde(default)]
    post_field: Option<String>,
    #[serde(default)]
    post_field_intensity: u8,
}

/// Whether `def` is a plow, planter, reaper, or scoop.
pub(super) fn is_farming_part(def: &PartDefinition) -> bool {
    FARMING_FLAGS.iter().any(|&flag| def.flags.contains(flag))
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    for part in &v.parts {
        if !part.systems.farming {
            continue;
        }
        ensure!(
            v.folded_item.is_none(),
            "a folded vehicle cannot have an enabled farming part"
        );
        ensure!(part.hp > 0, "a broken farming part cannot remain enabled");
        let def = case
            .data
            .parts()
            .get(&part.part)
            .with_context(|| format!("unknown farming part {}", part.part))?;
        ensure!(
            is_farming_part(def),
            "part {} is not a farming or scoop attachment",
            part.part
        );
    }
    Ok(())
}

fn load(v: &Vehicle, data: &VehicleCatalog) -> u64 {
    v.parts
        .iter()
        .filter(|p| p.hp > 0 && p.systems.farming)
        .map(|p| data.part_def(p))
        .filter(|d| d.flags.contains("ENABLED_DRAINS_EPOWER") && d.epower < 0)
        .map(|d| u64::from(d.epower.unsigned_abs()))
        .sum()
}

fn broken(world: &mut World<'_>, part: &BrokenPart) {
    if let Some(p) = world.vehicle_mut(part.vehicle).parts.get_mut(part.part) {
        p.systems.farming = false;
    }
}

fn farm_rng(elapsed_moves: u64, vehicle_id: u32, part: usize, pos: Point, speed: i8) -> Random {
    let mut hash = Fingerprint::new();
    let _ = hash.record(&(
        "vehicle farming",
        elapsed_moves,
        vehicle_id,
        part,
        pos,
        speed,
    ));
    Random(hash.finish())
}

fn part_used_ml(world: &World<'_>, v: &Vehicle, part_index: usize) -> u64 {
    v.cargo
        .iter()
        .zip(&v.cargo_parts)
        .filter(|(_, &p)| p == part_index)
        .filter_map(|(&id, _)| world.cargo_size(id))
        .sum()
}

fn field_kind_by_id(id: &str) -> Option<FieldKind> {
    FieldKind::ALL.iter().copied().find(|k| k.id() == id)
}

fn step(world: &mut World<'_>, v: &mut Vehicle, ride: &mut Ride<'_>, step: Step) -> Result<()> {
    if step != Step::Square {
        return Ok(());
    }
    let part_count = v.parts.len();
    for idx in 0..part_count {
        if !v.parts[idx].systems.farming || v.parts[idx].hp == 0 {
            continue;
        }
        let Some(pos) = v.position(v.parts[idx].offset) else {
            continue;
        };
        let Some(def) = ride.data.parts().get(&v.parts[idx].part) else {
            continue;
        };
        let mut rng = farm_rng(world.elapsed_moves, v.id, idx, pos, v.speed);

        if def.flags.contains("REAPER") {
            operate_reaper(world, v, idx, pos, def, &mut rng)?;
        }
        if def.flags.contains("PLOW") && def.flags.contains("TRANSFORM_TERRAIN") {
            transform_terrain(world, v, ride, idx, pos, def, &mut rng)?;
        }
        if def.flags.contains("PLANTER") {
            operate_planter(world, v, ride, idx, pos, def, &mut rng)?;
        }
        if def.flags.contains("SCOOP") {
            operate_scoop(world, v, idx, pos, def, &mut rng)?;
        }
    }
    Ok(())
}

fn transform_terrain(
    world: &mut World<'_>,
    v: &mut Vehicle,
    ride: &mut Ride<'_>,
    idx: usize,
    pos: Point,
    def: &PartDefinition,
    rng: &mut Random,
) -> Result<()> {
    let Some(ttd) = def.extra.get::<TransformTerrain>("transform_terrain")? else {
        return Ok(());
    };
    let Some(mut cell) = world.map.at(pos) else {
        return Ok(());
    };
    let prereq = (ttd.diggable && cell.terrain.flags.contains("DIGGABLE"))
        || ttd
            .post_terrain
            .as_deref()
            .is_some_and(|t| cell.terrain.id == t)
        || ttd.pre_flags.iter().any(|flag| {
            cell.terrain.flags.contains(flag.as_str())
                || cell
                    .furniture
                    .is_some_and(|f| f.flags.contains(flag.as_str()))
        });
    if prereq {
        let mut changed = false;
        let data = world.map.catalog();
        if let Some(ter_id) = ttd.post_terrain.as_deref() {
            if ter_id != "t_null" {
                if let Some(ter) = data.terrain(ter_id) {
                    cell.terrain = ter;
                    changed = true;
                }
            }
        }
        if let Some(furn_id) = ttd.post_furniture.as_deref() {
            if furn_id == "f_null" {
                cell.furniture = None;
                changed = true;
            } else if let Some(furn) = data.furniture(furn_id) {
                cell.furniture = Some(furn);
                changed = true;
            }
        }
        if changed {
            world.edit_site(pos, cell);
        }
        if let Some(field_id) = ttd.post_field.as_deref() {
            if let Some(kind) = field_kind_by_id(field_id) {
                let _ = world.add_field(pos, kind, ttd.post_field_intensity.max(1));
            }
        }
    } else {
        let speed = u64::from(v.speed.unsigned_abs()).max(3);
        let dmg = (3 + rng.below(speed - 3 + 1)) as u16;
        world.strike_part(v, ride.data, idx, Blow::new(DamageType::Bash, dmg, 0));
    }
    Ok(())
}

fn operate_reaper(
    world: &mut World<'_>,
    v: &mut Vehicle,
    idx: usize,
    pos: Point,
    def: &PartDefinition,
    rng: &mut Random,
) -> Result<()> {
    let Some(mut cell) = world.map.at(pos) else {
        return Ok(());
    };
    if !cell.furniture.is_some_and(|f| f.id == "f_plant_harvest") {
        return Ok(());
    }
    let Some(crop) = world.crop_at(pos).cloned() else {
        return Ok(());
    };
    if crop.seed == "fungal_seeds" || crop.seed == "marloss_seed" {
        return Ok(());
    }
    let data = world.map.catalog();
    let seed = match crop.before {
        Some(_) => data.planted_seed(&crop.seed).map(|(_, s)| s.clone()),
        None => data
            .item_definition(&crop.seed)
            .and_then(|d| d.seed.clone()),
    };
    let Some(seed) = seed else {
        return Ok(());
    };
    if seed.fruit == "null" {
        return Ok(());
    }

    let left = match crop.before {
        Some(_) => cell
            .furniture
            .and_then(|f| f.site.plant.as_ref()?.next.as_deref())
            .and_then(|id| data.furniture(id)),
        None => None,
    };

    let bonus = def.extra.get::<u32>("bonus")?.unwrap_or(1).max(1);
    let plant_produced = (1 + rng.below(u64::from(bonus))) as u32;
    let seed_produced = (1 + rng.below(3)) as u32;

    world.take_crop_at(pos);
    cell.furniture = left;
    world.edit_site(pos, cell);

    let mut produced = Vec::new();
    let mut spawn = |world: &mut World<'_>, name: &str, count: u32| -> Result<()> {
        let Some(item_def) = world.map.catalog().item_definition(name) else {
            return Ok(());
        };
        let amount = if item_def.count_by_charges {
            (count * u32::from(item_def.default_charges) / u32::from(seed.fruit_div.max(1))).max(1)
        } else {
            count
        };
        world.make_product(name, amount, pos, None, &mut produced)
    };
    if seed.spawn_seeds {
        spawn(world, &crop.seed, seed_produced)?;
    }
    spawn(world, &seed.fruit, plant_produced)?;

    let from = crop.before.map_or(crop.taint, |b| b.taint);
    world.inherit_harvest(&seed, from, &produced)?;

    if def.flags.contains("CARGO") {
        let max_pickup_vol = def.size_ml / 20;
        let mut used_ml = part_used_ml(world, v, idx);
        for id in produced {
            let Some((_, vol)) = world.ground_item_dimensions(id) else {
                continue;
            };
            if vol <= max_pickup_vol && used_ml.saturating_add(vol) <= def.size_ml {
                world.shelve(id);
                v.cargo.push(id);
                v.cargo_parts.push(idx);
                used_ml = used_ml.saturating_add(vol);
            }
        }
    }
    Ok(())
}

fn operate_planter(
    world: &mut World<'_>,
    v: &mut Vehicle,
    ride: &mut Ride<'_>,
    idx: usize,
    pos: Point,
    def: &PartDefinition,
    rng: &mut Random,
) -> Result<()> {
    let Some(mut cell) = world.map.at(pos) else {
        return Ok(());
    };
    // Find first seed item in this part's cargo.
    let seed_entry = v
        .cargo
        .iter()
        .zip(&v.cargo_parts)
        .find_map(|(&id, &part_idx)| {
            if part_idx != idx {
                return None;
            }
            let item = world.cargo_item(id)?;
            let item_def = world.map.catalog().definition_for_item(item.kind)?;
            item_def.seed.as_ref()?;
            Some((id, item.kind, item_def.id.clone()))
        });
    let Some((seed_item_id, seed_kind, seed_def_id)) = seed_entry else {
        return Ok(());
    };

    if cell.terrain.id != "t_dirtmound" && def.flags.contains("ADVANCED_PLANTER") {
        return Ok(());
    }

    let data = world.map.catalog();
    if cell.terrain.id == "t_dirtmound" {
        if let (Some(dirt), Some(furn)) = (data.terrain("t_dirt"), data.furniture("f_plant_seed")) {
            let taint = world.seed_taint(seed_item_id, seed_kind);
            cell.terrain = dirt;
            cell.furniture = Some(furn);
            world.sow_crop_at(pos, seed_def_id, taint);
            world.edit_site(pos, cell);
        }
    } else if !cell.terrain.flags.contains("PLOWABLE") {
        let dmg = (1 + rng.below(10)) as u16;
        world.strike_part(v, ride.data, idx, Blow::new(DamageType::Bash, dmg, 0));
    } else {
        // BN drops the seed on plowable un-mounded ground rather than deleting it.
        world.make_product(&seed_def_id, 1, pos, None, &mut Vec::new())?;
    }

    if !world.consume_cargo_portion(seed_item_id) {
        if let Some(pos_in_vec) = v.cargo.iter().position(|&id| id == seed_item_id) {
            v.cargo.remove(pos_in_vec);
            v.cargo_parts.remove(pos_in_vec);
        }
    }
    Ok(())
}

fn operate_scoop(
    world: &mut World<'_>,
    v: &mut Vehicle,
    idx: usize,
    pos: Point,
    def: &PartDefinition,
    rng: &mut Random,
) -> Result<()> {
    if !def.flags.contains("CARGO") {
        return Ok(());
    }
    let max_pickup_vol = def.size_ml / 10;
    let mut used_ml = part_used_ml(world, v, idx);
    'outer: for dy in -1i32..=1 {
        for dx in -1i32..=1 {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(pos.x) + dx),
                u16::try_from(i32::from(pos.y) + dy),
            ) else {
                continue;
            };
            let p = Point { x, y };
            let Some(cell) = world.map.at(p) else {
                continue;
            };
            if cell.terrain.flags.contains("SEALED")
                || cell.furniture.is_some_and(|f| f.flags.contains("SEALED"))
            {
                continue;
            }
            let candidates: Vec<(u64, u64)> = world
                .instances()
                .filter(|item| item.position == Some(p))
                .filter(|item| {
                    world.conjured_seconds(item.id).is_none()
                        && !world.fuse_burning(item.id)
                        && !world.holds_standing_drink(item.id)
                })
                .filter_map(|item| {
                    let (_, vol) = world.ground_item_dimensions(item.id)?;
                    (vol < max_pickup_vol).then_some((item.id, vol))
                })
                .collect();
            let Some(&(item_id, vol)) = candidates.first() else {
                continue;
            };
            if used_ml.saturating_add(vol) > def.size_ml {
                break 'outer;
            }
            if rng.below(9) == 0 {
                world.scoop_damage_item(item_id);
            }
            world.shelve(item_id);
            v.cargo.push(item_id);
            v.cargo_parts.push(idx);
            used_ml = used_ml.saturating_add(vol);
        }
    }
    Ok(())
}

impl World<'_> {
    /// Whether vehicle farming/scoop attachments are active under the current rules.
    pub fn vehicle_farming_enabled(&self) -> bool {
        self.in_wave(gates::VEH_FARM)
    }

    /// Whether the given part of a vehicle is currently enabled for farming/scooping.
    pub fn part_farming_enabled(&self, vehicle: u32, part: usize) -> bool {
        self.vehicle_farming_enabled()
            && self
                .vehicle(vehicle)
                .and_then(|v| v.parts.get(part))
                .is_some_and(|p| p.systems.farming)
    }

    /// Toggle a plow, planter, reaper, or scoop part on or off. Returns the new state.
    pub fn toggle_vehicle_farming(&mut self, vehicle: u32, part: usize) -> Result<bool> {
        ensure!(
            self.vehicle_farming_enabled(),
            "vehicle farming is not enabled in this wave"
        );
        self.ensure_switches(vehicle)?;
        let data = self
            .fleet
            .as_ref()
            .context("vehicles disabled")?
            .data
            .clone();
        let v = self.vehicle(vehicle).context("missing vehicle")?;
        ensure!(v.folded_item.is_none(), "vehicle is folded");
        let p = v.parts.get(part).context("missing vehicle part")?;
        ensure!(p.hp > 0, "cannot toggle a broken part");
        let def = data
            .parts()
            .get(&p.part)
            .with_context(|| format!("unknown vehicle part {}", p.part))?;
        ensure!(
            is_farming_part(def),
            "part {} is not a farming or scoop attachment",
            p.part
        );
        let next = !p.systems.farming;
        // BN switches all attachments of a kind together.
        let kind = FARMING_FLAGS
            .into_iter()
            .find(|&flag| def.flags.contains(flag))
            .context("not a farming attachment")?;
        for part in &mut self.vehicle_mut(vehicle).parts {
            let same = data
                .parts()
                .get(&part.part)
                .is_some_and(|d| d.flags.contains(kind));
            if same && part.hp > 0 {
                part.systems.farming = next;
            }
        }
        Ok(next)
    }
}
