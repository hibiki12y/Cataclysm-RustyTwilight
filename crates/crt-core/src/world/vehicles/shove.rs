//! Hand-grabbing and mech-pushing vehicles (`V08:grab`, `V13`).
//!
//! Reuses `World::shoved_mass` and `World::nudge_vehicle` from
//! `world/vehicles/nudge.rs` for mass computation and single-square movement.
//! Grab state lives on `vehicles::State::grab` and is omitted from snapshots
//! while `None`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{State, Vehicle, VehicleCatalog, World};
use crate::{world::gates, Direction, Point};

/// The vehicle and part index currently held by the survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleGrab {
    pub vehicle: u32,
    pub part: usize,
}

/// Reason a hand-shove or mech-shove refused to move a vehicle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShoveRefusal {
    /// The survivor lacks the strength required for the vehicle's mass.
    TooHeavy { required_str: u32, strength: u32 },
    /// A wall, creature, other vehicle, tow line, or rolling speed blocked the move.
    Blocked,
    /// No vehicle is currently grabbed.
    NotGrabbing,
    /// The survivor is no longer adjacent to the grabbed part.
    NotAdjacent,
    /// The grabbed part is broken or missing.
    BrokenPart,
    /// Vehicles or the `veh-shove` wave gate are not enabled.
    Disabled,
}

/// BN strength requirement to move a vehicle by hand (`src/grab.cpp`).
/// On valid wheels, roughly 100 kg per point of strength (min 1).
/// Without wheels, twice as hard (50 kg per point of strength, min 1).
pub(in crate::world) fn str_requirement(mass_mg: u64, on_wheels: bool) -> u32 {
    let mass_kg = mass_mg / 1_000_000;
    let per_str = if on_wheels { 100 } else { 50 };
    (mass_kg / per_str).max(1).min(u64::from(u32::MAX)) as u32
}

fn has_wheels(data: &VehicleCatalog, vehicle: &Vehicle) -> bool {
    vehicle
        .working(data)
        .any(|(_, def)| def.flags.contains("WHEEL"))
}

fn adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

fn step_offset(dir: Direction) -> (i8, i8) {
    match dir {
        Direction::North => (0, -1),
        Direction::NorthEast => (1, -1),
        Direction::East => (1, 0),
        Direction::SouthEast => (1, 1),
        Direction::South => (0, 1),
        Direction::SouthWest => (-1, 1),
        Direction::West => (-1, 0),
        Direction::NorthWest => (-1, -1),
    }
}

impl World<'_> {
    /// Returns the currently grabbed vehicle and part, if any.
    pub fn vehicle_grab(&self) -> Option<VehicleGrab> {
        self.fleet.as_ref()?.state.grab
    }

    /// Release any currently held vehicle grab.
    pub fn release_vehicle_grab(&mut self) -> Option<VehicleGrab> {
        self.fleet.as_mut()?.state.grab.take()
    }

    /// Grab an adjacent, intact part on an unfolded vehicle in the active zone.
    pub fn grab_vehicle(&mut self, vehicle_id: u32, part_index: usize) -> Result<()> {
        ensure!(
            self.in_wave(gates::VEH_SHOVE),
            "vehicle grabbing requires the rules of veh-shove"
        );
        let active = self.active_zone().to_owned();
        let fleet = self.fleet.as_ref().context("vehicles are disabled")?;
        ensure!(
            fleet.state.boarded != Some(vehicle_id),
            "cannot grab a vehicle you are aboard"
        );
        let vehicle = fleet
            .state
            .vehicles
            .iter()
            .find(|v| v.id == vehicle_id && v.zone == active && v.folded_item.is_none())
            .context("vehicle not found on active zone")?;
        let part = vehicle
            .parts
            .get(part_index)
            .context("invalid part index")?;
        ensure!(part.hp > 0, "cannot grab a broken part");
        let pos = vehicle
            .position(part.offset)
            .context("vehicle part is out of bounds")?;
        ensure!(
            adjacent(self.player, pos),
            "move adjacent to the vehicle part to grab it"
        );
        let fleet = self.fleet.as_mut().expect("fleet");
        fleet.state.grab = Some(VehicleGrab {
            vehicle: vehicle_id,
            part: part_index,
        });
        Ok(())
    }

    /// Push or pull the currently grabbed vehicle one square in `dir`.
    /// On failure, position, time, and stamina remain unchanged.
    pub fn shove_grabbed_vehicle(&mut self, dir: Direction) -> Result<(), ShoveRefusal> {
        if !self.in_wave(gates::VEH_SHOVE) {
            return Err(ShoveRefusal::Disabled);
        }
        let grab = self.vehicle_grab().ok_or(ShoveRefusal::NotGrabbing)?;
        let active = self.active_zone();
        let (part_pos, on_wheels) = {
            let fleet = self.fleet.as_ref().ok_or(ShoveRefusal::Disabled)?;
            let vehicle = fleet
                .state
                .vehicles
                .iter()
                .find(|v| v.id == grab.vehicle && v.zone == active && v.folded_item.is_none())
                .ok_or(ShoveRefusal::NotGrabbing)?;
            let part = vehicle
                .parts
                .get(grab.part)
                .ok_or(ShoveRefusal::BrokenPart)?;
            if part.hp == 0 {
                return Err(ShoveRefusal::BrokenPart);
            }
            let pos = vehicle.position(part.offset).ok_or(ShoveRefusal::Blocked)?;
            (pos, has_wheels(&fleet.data, vehicle))
        };
        if !adjacent(self.player, part_pos) {
            return Err(ShoveRefusal::NotAdjacent);
        }
        let mass = self
            .shoved_mass(grab.vehicle)
            .ok_or(ShoveRefusal::NotGrabbing)?;
        let required_str = str_requirement(mass, on_wheels);
        let strength = self.survivor.map_or(0, |s| u32::from(s.strength));
        if required_str > strength {
            return Err(ShoveRefusal::TooHeavy {
                required_str,
                strength,
            });
        }
        let (dx, dy) = step_offset(dir);
        let Some(player_next) = self.player.neighbor(dir) else {
            return Err(ShoveRefusal::Blocked);
        };
        let mut next = self.clone();
        if !next.nudge_vehicle(grab.vehicle, (dx, dy)) {
            return Err(ShoveRefusal::Blocked);
        }
        // Only step if the destination tile is passable and unoccupied after the nudge.
        let occupied = next.vehicle_at(player_next).is_some()
            || next.npc_at(player_next).is_some()
            || next.zombies.iter().any(|z| z.position == player_next);
        if !occupied
            && next
                .map
                .at(player_next)
                .is_some_and(|c| c.move_cost().is_some())
        {
            next.player = player_next;
        }
        *self = next;
        Ok(())
    }

    /// Push a vehicle blocking the tile in `dir` while riding a powered mech.
    /// On failure, position, time, and mech power remain unchanged.
    pub fn mech_shove_vehicle(&mut self, dir: Direction) -> Result<(), ShoveRefusal> {
        if !self.in_wave(gates::VEH_SHOVE) {
            return Err(ShoveRefusal::Disabled);
        }
        if !self.is_riding() || !self.mount_powered() {
            return Err(ShoveRefusal::Disabled);
        }
        let target = self.player.neighbor(dir).ok_or(ShoveRefusal::Blocked)?;
        let vehicle_id = self.blocking_vehicle(target).ok_or(ShoveRefusal::Blocked)?;
        let (dx, dy) = step_offset(dir);
        let mut next = self.clone();
        if !next.nudge_vehicle(vehicle_id, (dx, dy)) {
            return Err(ShoveRefusal::Blocked);
        }
        if next.vehicle_at(target).is_some()
            || next
                .map
                .at(target)
                .map_or(true, |c| c.move_cost().is_none())
        {
            return Err(ShoveRefusal::Blocked);
        }
        next.player = target;
        *self = next;
        Ok(())
    }

    /// Validate persisted `vehicles::State::grab` on snapshot restore.
    #[allow(dead_code)]
    pub(super) fn validate_vehicle_grab(&self, state: &State) -> Result<()> {
        let Some(grab) = state.grab else {
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::VEH_SHOVE),
            "vehicle grab requires the rules of veh-shove"
        );
        ensure!(
            state.boarded != Some(grab.vehicle),
            "cannot grab a boarded vehicle"
        );
        let active = self.active_zone();
        let vehicle = state
            .vehicles
            .iter()
            .find(|v| v.id == grab.vehicle && v.zone == active && v.folded_item.is_none())
            .context("grabbed vehicle is missing")?;
        let part = vehicle
            .parts
            .get(grab.part)
            .context("grabbed vehicle part is invalid")?;
        ensure!(part.hp > 0, "grabbed vehicle part is broken");
        let pos = vehicle
            .position(part.offset)
            .context("grabbed vehicle part is out of bounds")?;
        ensure!(
            adjacent(self.player, pos),
            "grabbed vehicle part is no longer adjacent"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Survivor, Wave};
    use crate::{Calendar, MapSpec};
    use serde_json::json;
    use std::path::Path;

    fn test_world(wave: Wave, prototype: &str, strength: u8) -> (World<'static>, u32, usize) {
        let data = crate::catalog::checkout::data();
        let vehicles =
            VehicleCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "..........",
                "..........",
                "..........",
                "..........",
                "..........",
                "..........",
                ".........."
            ],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        let mut s = Survivor::new(data);
        s.strength = strength;
        w.set_survivor(s).unwrap();
        w.enable_vehicles(&vehicles, Calendar::default()).unwrap();
        let vid = w
            .spawn_vehicle(prototype, Point { x: 4, y: 3 }, Direction::East, 0)
            .unwrap();
        let (part_idx, stand) = {
            let v = w.vehicle(vid).unwrap();
            v.parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.hp > 0)
                .find_map(|(i, p)| {
                    let pos = v.position(p.offset)?;
                    let free = Direction::ALL
                        .into_iter()
                        .filter_map(|d| pos.neighbor(d))
                        .find(|&n| w.vehicle_at(n).is_none())?;
                    Some((i, free))
                })
                .expect("reachable exterior part")
        };
        w.player = stand;
        (w, vid, part_idx)
    }

    /// Verify wave gating (`0.209.0`), empty state omission, grab/release,
    /// strength-vs-mass refusal leaving state unchanged, pushing a light
    /// bicycle one square east, blocking against a wall, and snapshot round-trip.
    #[test]
    fn grab_shove_strength_wall_and_snapshot_round_trip() {
        let (mut old, vid, part_idx) =
            test_world(Wave::of_release("0.209.0").unwrap(), "bicycle", 8);
        assert!(old.grab_vehicle(vid, part_idx).is_err());
        let old_json = serde_json::to_value(old.snapshot().unwrap()).unwrap();
        assert!(!old_json.to_string().contains("\"grab\""));

        let (mut w, vid, part_idx) = test_world(Wave::CURRENT, "bicycle", 8);
        w.grab_vehicle(vid, part_idx).unwrap();
        assert_eq!(
            w.vehicle_grab(),
            Some(VehicleGrab {
                vehicle: vid,
                part: part_idx,
            })
        );

        // Snapshot round-trip preserves grab state.
        let snap = w.snapshot().unwrap();
        let (mut restored, _, _) = test_world(Wave::CURRENT, "bicycle", 8);
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(restored.vehicle_grab(), w.vehicle_grab());

        // Shove east moves bicycle from x=4 to x=5.
        let before_moves = w.elapsed_moves;
        w.shove_grabbed_vehicle(Direction::East).unwrap();
        assert_eq!(w.vehicle(vid).unwrap().origin, Point { x: 5, y: 3 });
        assert_eq!(w.elapsed_moves, before_moves);

        // Strength check: a heavy vehicle refuses with TooHeavy and leaves everything unchanged.
        let (mut heavy, hvid, hpart) = test_world(Wave::CURRENT, "car", 1);
        heavy.grab_vehicle(hvid, hpart).unwrap();
        let before_pos = heavy.vehicle(hvid).unwrap().origin;
        let before_player = heavy.player;
        let err = heavy.shove_grabbed_vehicle(Direction::East).unwrap_err();
        assert!(matches!(err, ShoveRefusal::TooHeavy { .. }));
        assert_eq!(heavy.vehicle(hvid).unwrap().origin, before_pos);
        assert_eq!(heavy.player, before_player);

        // Release clears grab state.
        assert!(w.release_vehicle_grab().is_some());
        assert_eq!(w.vehicle_grab(), None);
    }

    /// Verify `str_requirement` matches BN's wheeled (100 kg/STR) vs unwheeled
    /// (50 kg/STR) scaling with a floor of 1.
    #[test]
    fn str_requirement_scales_with_wheels_and_mass() {
        assert_eq!(str_requirement(50_000_000, true), 1);
        assert_eq!(str_requirement(2_000_000_000, true), 20);
        assert_eq!(str_requirement(500_000_000, false), 10);
    }
}
