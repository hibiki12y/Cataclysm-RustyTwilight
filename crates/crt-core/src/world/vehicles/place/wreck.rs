//! BN's rules for vehicles that mapgen puts into each other: they become one "Wreckage", and
//! `vehicle::smash` damages it and drops the doubled parts.

use super::{
    super::{data::VehicleCatalog, Vehicle},
    condition::Draft,
};
use crate::{random::Random, Point};
use anyhow::{Context, Result};

/// BN joins no vehicles with more standalone parts than this together.
pub(super) const MOST_FRAMES: usize = 250;

fn stands_alone(v: &Vehicle, i: usize, data: &VehicleCatalog) -> bool {
    let def = &data.parts()[&v.parts[i].part];
    def.location == "structure" || def.flags.contains("EXTENDABLE")
}

/// The frames of a vehicle, broken ones included, in part order.
pub(super) fn standalone<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = usize> + 'a {
    (0..v.parts.len()).filter(move |&i| stands_alone(v, i, data))
}

pub(super) fn fits(a: &Vehicle, b: &Vehicle, data: &VehicleCatalog) -> bool {
    standalone(a, data).count() + standalone(b, data).count() <= MOST_FRAMES
}

/// Move all parts of `old` into `v`, on the mounts that cover the same squares. The pose and the
/// prototype stay those of `v`.
pub(super) fn absorb(v: &mut Draft, old: Draft) -> Result<()> {
    // BN's copy of a part keeps its items.
    let first = v.vehicle.parts.len();
    v.vehicle.cargo.extend_from_slice(&old.vehicle.cargo);
    v.held.extend(old.held.iter().map(|&part| first + part));
    for (mut part, wear) in old.vehicle.parts.iter().cloned().zip(old.wear) {
        let at = old
            .vehicle
            .position(part.offset)
            .context("wreck outside map")?;
        part.offset = v.vehicle.mount_at(at).context("wreck too large")?;
        v.vehicle.parts.push(part);
        v.wear.push(wear);
    }
    v.vehicle.systems.wreck = true;
    Ok(())
}

/// BN's order of the parts on one mount, by location.
fn order(location: &str) -> u8 {
    match location {
        "structure" => 1,
        "armor" => 2,
        "on_roof" => 3,
        "roof" => 4,
        "on_cargo" => 6,
        "center" => 7,
        "engine_block" => 8,
        "fuel_source" => 9,
        "under" | "on_battery_mount" => 10,
        _ => 5,
    }
}

/// The parts that are left on the mount of `i`, in the order in which BN keeps them.
fn mount(v: &Vehicle, i: usize, gone: &[bool], data: &VehicleCatalog) -> Vec<usize> {
    let mut list: Vec<usize> = (0..v.parts.len())
        .filter(|&j| !gone[j] && v.parts[j].offset == v.parts[i].offset)
        .collect();
    list.sort_by_key(|&j| {
        (
            order(&data.parts()[&v.parts[j].part].location),
            std::cmp::Reverse(j),
        )
    });
    list
}

/// Take a part off, and one that depends on it, broken or not.
fn remove(v: &Vehicle, i: usize, gone: &mut [bool], data: &VehicleCatalog) {
    gone[i] = true;
    let flags = &data.parts()[&v.parts[i].part].flags;
    for (parent, child) in [
        ("WINDOW", "CURTAIN"),
        ("SEAT", "SEATBELT"),
        ("BATTERY_MOUNT", "NEEDS_BATTERY_MOUNT"),
    ] {
        if !flags.contains(parent) {
            continue;
        }
        let dependent = mount(v, i, gone, data)
            .into_iter()
            .find(|&j| data.parts()[&v.parts[j].part].flags.contains(child));
        if let Some(j) = dependent {
            remove(v, j, gone, data);
        }
    }
}

/// BN `vehicle::smash` with its defaults: a loss of 0.1 to 1.2 times the durability.
pub(super) fn smash(v: &mut Draft, data: &VehicleCatalog, rolls: &mut Random) {
    let count = v.vehicle.parts.len();
    let none = vec![false; count];
    for i in 0..count {
        let def = &data.parts()[&v.vehicle.parts[i].part];
        if v.vehicle.parts[i].hp == 0 || def.flags.contains("NOSMASH") {
            continue;
        }
        let here = mount(&v.vehicle, i, &none, data);
        let frames = here.iter().filter(|&&j| stands_alone(&v.vehicle, j, data));
        if frames.count() > 1 {
            for j in here {
                let durability = data.parts()[&v.vehicle.parts[j].part].durability;
                v.set_health(j, durability, 0);
            }
        } else if 1 + rolls.below(1000) < 1000 {
            let loss = (0.1 + rolls.uniform() * 1.1) * f64::from(def.durability);
            v.hurt(i, def.durability, loss as u32);
        }
    }
    drop_doubled_parts(v, data, rolls);
}

/// Break the parts of a crashed hull near the point of impact. Beyond the
/// radius nothing happens (BN `vehicle::smash` with a centre and radius).
pub(super) fn smash_at(
    v: &mut Draft,
    data: &VehicleCatalog,
    crash: &crate::annotations::Crash,
    rolls: &mut Random,
) {
    let count = v.vehicle.parts.len();
    let none = vec![false; count];
    let lo = f64::from(crash.damage[0]) / 100.0;
    let hi = f64::from(crash.damage[1]) / 100.0;
    let radius = f64::from(crash.radius.max(1));
    let [cx, cy] = [f64::from(crash.centre[0]), f64::from(crash.centre[1])];
    for i in 0..count {
        let def = &data.parts()[&v.vehicle.parts[i].part];
        if v.vehicle.parts[i].hp == 0 || def.flags.contains("NOSMASH") {
            continue;
        }
        let here = mount(&v.vehicle, i, &none, data);
        let frames = here.iter().filter(|&&j| stands_alone(&v.vehicle, j, data));
        if frames.count() > 1 {
            for j in here {
                let durability = data.parts()[&v.vehicle.parts[j].part].durability;
                v.set_health(j, durability, 0);
            }
        } else if 1 + rolls.below(1000) < 1000 {
            let off = v.vehicle.parts[i].offset;
            let (dx, dy) =
                super::super::turned([i32::from(off[0]), i32::from(off[1])], v.vehicle.facing);
            let dist = ((f64::from(dx) - cx).powi(2) + (f64::from(dy) - cy).powi(2)).sqrt();
            let factor = (1.0 - dist / radius).clamp(0.0, 1.0);
            let share = factor * (lo + rolls.uniform() * (hi - lo));
            let loss = (share * f64::from(def.durability)) as u32;
            v.hurt(i, def.durability, loss);
        }
    }
    drop_doubled_parts(v, data, rolls);
}

fn drop_doubled_parts(v: &mut Draft, data: &VehicleCatalog, rolls: &mut Random) {
    let count = v.vehicle.parts.len();
    // The later part of two that exclude each other stays.
    let mut gone = vec![false; count];
    for p in (0..count).rev() {
        if gone[p] {
            continue;
        }
        let mine = &v.vehicle.parts[p].part;
        let location = &data.parts()[mine].location;
        for q in mount(&v.vehicle, p, &gone, data).into_iter().rev() {
            if q == p || gone[q] {
                continue;
            }
            let other = &v.vehicle.parts[q].part;
            if other == mine || !location.is_empty() && data.parts()[other].location == *location {
                remove(&v.vehicle, q, &mut gone, data);
            }
        }
    }
    drop_cargo(v, &gone, rolls);
    let mut kept = gone.iter().map(|&g| !g);
    v.vehicle.parts.retain(|_| kept.next().unwrap_or(true));
    let mut kept = gone.iter().map(|&g| !g);
    v.wear.retain(|_| kept.next().unwrap_or(true));
}

/// BN `remove_part` throws the items of a removed part up to 3 squares away,
/// but not out of the 24x24 tile. The others stay, also in a broken part.
fn drop_cargo(v: &mut Draft, gone: &[bool], rolls: &mut Random) {
    let cargo = std::mem::take(&mut v.vehicle.cargo);
    let held = std::mem::take(&mut v.held);
    for (id, part) in cargo.into_iter().zip(held) {
        if !gone[part] {
            v.vehicle.cargo.push(id);
            v.held
                .push(part - gone[..part].iter().filter(|&&g| g).count());
        } else if let Some(at) = v.vehicle.position(v.vehicle.parts[part].offset) {
            let mut throw = |from: u16| {
                let tile = from / 24 * 24;
                (from + rolls.below(7) as u16)
                    .saturating_sub(3)
                    .clamp(tile, tile + 23)
            };
            let x = throw(at.x);
            let y = throw(at.y);
            v.spilled.push((Point { x, y }, id));
        }
    }
}

#[cfg(test)]
mod tests;
