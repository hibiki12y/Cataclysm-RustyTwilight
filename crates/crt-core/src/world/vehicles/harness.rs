//! Animal-drawn vehicle harnesses (`V12`).
//!
//! Matches BN `vehicle::use_harness`, `monexamine::remove_harness`, and
//! `vehicle::has_harnessed_animal`: a tame monster with `PET_MOUNTABLE` or
//! `PET_HARNESSABLE` can be hitched to an intact part carrying `HARNESS_any` or
//! `HARNESS_<bodytype>`. Its `spawn_index` is stored on the part's
//! [`PartSystems`] so it moves with the part across part removals and stays
//! omitted from snapshots while empty.

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};

use super::{
    fittings::{permit, refusal},
    systems::{Case, Ride, Step, System},
    BrokenPart, Vehicle, VehicleCatalog, VehiclePart, World,
};
use crate::{world::gates, Monster, MonsterAttitude};

/// Row in `vehicles::systems::SYSTEMS`.
pub(super) const ROW: System = System {
    name: "harness",
    wave: gates::VEH_HARNESS,
    reads: &[],
    check: Some(check_harness),
    step: carry_harnessed,
    pass: prune_harnessed,
    broken: release_broken_harness,
    detach: detach_harness,
    ..System::NONE
};

fn is_harness_part(data: &VehicleCatalog, part: &VehiclePart) -> bool {
    data.parts()
        .get(&part.part)
        .is_some_and(|def| def.flags.iter().any(|f| f.starts_with("HARNESS_")))
}

fn bodytype_fits(data: &VehicleCatalog, part: &VehiclePart, bodytype: &str) -> bool {
    let Some(def) = data.parts().get(&part.part) else {
        return false;
    };
    if def.flags.contains("HARNESS_any") {
        return true;
    }
    if bodytype.is_empty() {
        return false;
    }
    def.flags.contains(&format!("HARNESS_{bodytype}"))
}

fn animal_can_be_harnessed(world: &World<'_>, monster: &Monster<'_>) -> bool {
    if monster.hp == 0 || monster.attitude(world.player) != MonsterAttitude::Friend {
        return false;
    }
    world
        .map
        .catalog()
        .monster_definition(monster.kind.id())
        .is_some_and(|def| {
            def.flags.contains("PET_MOUNTABLE") || def.flags.contains("PET_HARNESSABLE")
        })
}

fn monster_bodytype<'a>(world: &'a World<'_>, monster: &Monster<'_>) -> &'a str {
    world
        .map
        .catalog()
        .monster_definition(monster.kind.id())
        .map_or("", |def| def.bodytype.as_str())
}

impl Vehicle {
    /// Returns whether an intact animal-fuel / harness part currently has a
    /// hitched animal (`vehicle::has_harnessed_animal` in BN).
    pub(super) fn has_harnessed_animal(&self, data: &VehicleCatalog) -> bool {
        self.parts.iter().any(|part| {
            part.hp > 0
                && part.systems.harness.is_some()
                && data.parts().get(&part.part).is_some_and(|def| {
                    def.fuels.iter().any(|f| f == "animal")
                        || def.flags.iter().any(|f| f.starts_with("HARNESS_"))
                })
        })
    }
}

fn check_harness(case: &Case<'_, '_>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for part in &case.vehicle.parts {
        let Some(spawn_index) = part.systems.harness else {
            continue;
        };
        ensure!(
            part.hp > 0 && is_harness_part(case.data, part),
            "only an intact harness part may hold an animal"
        );
        ensure!(
            seen.insert(spawn_index),
            "animal {spawn_index} is harnessed more than once"
        );
        let total = case
            .saved
            .vehicles
            .iter()
            .filter(|v| v.zone == case.vehicle.zone)
            .flat_map(|v| &v.parts)
            .filter(|p| p.systems.harness == Some(spawn_index))
            .count();
        ensure!(
            total <= 1,
            "animal {spawn_index} is harnessed more than once across vehicles"
        );
        if case.vehicle.zone == case.world.active_zone() {
            let animal = case
                .world
                .zombies
                .iter()
                .find(|m| m.spawn_index == spawn_index)
                .context("harnessed animal is missing")?;
            ensure!(
                animal_can_be_harnessed(case.world, animal)
                    && bodytype_fits(case.data, part, monster_bodytype(case.world, animal)),
                "harnessed animal is dead, hostile, or incompatible"
            );
        }
    }
    Ok(())
}

fn detach_harness(vehicle: &Vehicle, index: usize) -> Result<()> {
    ensure!(
        vehicle
            .parts
            .get(index)
            .and_then(|p| p.systems.harness)
            .is_none(),
        "unhitch the animal before removing the harness"
    );
    Ok(())
}

fn release_broken_harness(world: &mut World<'_>, broken: &BrokenPart) {
    let Some(fleet) = world.fleet.as_mut() else {
        return;
    };
    if let Some(vehicle) = fleet
        .state
        .vehicles
        .iter_mut()
        .find(|v| v.id == broken.vehicle)
    {
        if let Some(part) = vehicle.parts.get_mut(broken.part) {
            part.systems.harness = None;
        }
    }
}

fn prune_harnessed(world: &mut World<'_>, vehicle_id: u32, _elapsed: u64) {
    let active = world.active_zone().to_owned();
    let Some(fleet) = world.fleet.as_ref() else {
        return;
    };
    let Some(vehicle) = fleet
        .state
        .vehicles
        .iter()
        .find(|v| v.id == vehicle_id && v.zone == active)
    else {
        return;
    };
    let dead: Vec<usize> = vehicle
        .parts
        .iter()
        .enumerate()
        .filter_map(|(idx, part)| {
            let spawn = part.systems.harness?;
            if part.hp == 0 {
                return Some(idx);
            }
            // A dead or no longer friendly animal is free again.
            let held = world
                .zombies
                .iter()
                .any(|m| m.spawn_index == spawn && animal_can_be_harnessed(world, m));
            (!held).then_some(idx)
        })
        .collect();
    if dead.is_empty() {
        return;
    }
    let fleet = world.fleet.as_mut().expect("fleet");
    if let Some(vehicle) = fleet.state.vehicles.iter_mut().find(|v| v.id == vehicle_id) {
        for idx in dead {
            if let Some(part) = vehicle.parts.get_mut(idx) {
                part.systems.harness = None;
            }
        }
    }
}

pub(super) fn within_reach(world: &World<'_>, vehicle_id: u32, dest: crate::Point) -> bool {
    if world.boarded_vehicle().is_some_and(|v| v.id == vehicle_id) {
        return true;
    }
    world
        .player
        .x
        .abs_diff(dest.x)
        .max(world.player.y.abs_diff(dest.y))
        <= 1
}

impl World<'_> {
    /// Move every animal hitched to `vehicle` from `old_zone` into the active
    /// destination zone using `lifecycle.migrate`, keeping `world.zombies`
    /// sorted by `spawn_index` (matching `world/mounts/travel.rs`).
    pub(super) fn carry_harnessed_crossing(
        &mut self,
        old_zone: &str,
        vehicle: &mut Vehicle,
    ) -> Result<()> {
        if !self.in_wave(gates::VEH_HARNESS) {
            return Ok(());
        }
        let dest_zone = self.active_zone().to_owned();
        for idx in 0..vehicle.parts.len() {
            let (old_spawn, hp, offset) = {
                let part = &vehicle.parts[idx];
                let Some(old_spawn) = part.systems.harness else {
                    continue;
                };
                (old_spawn, part.hp, part.offset)
            };
            if hp == 0 {
                vehicle.parts[idx].systems.harness = None;
                continue;
            }
            let Some(dest) = vehicle.position(offset) else {
                continue;
            };
            let found = self.zones.parked.get_mut(old_zone).and_then(|parked| {
                let pos = parked
                    .monsters
                    .iter()
                    .position(|m| m.spawn_index == old_spawn && m.hp > 0)?;
                Some(std::sync::Arc::make_mut(parked).monsters.swap_remove(pos))
            });
            let Some(mut animal) = found else {
                vehicle.parts[idx].systems.harness = None;
                continue;
            };
            self.lifecycle
                .as_mut()
                .context("missing migration state")?
                .migrate(old_zone, &dest_zone, &mut animal);
            let slot = animal.spawn_index;
            let place = self.zombies.partition_point(|m| m.spawn_index < slot);
            ensure!(
                !self
                    .zombies
                    .get(place)
                    .is_some_and(|m| m.spawn_index == slot),
                "occupied animal slot {slot}"
            );
            animal.position = dest;
            self.zombies.insert(place, animal);
            vehicle.parts[idx].systems.harness = Some(slot);
        }
        Ok(())
    }
}

fn carry_harnessed(
    world: &mut World<'_>,
    vehicle: &mut Vehicle,
    _ride: &mut Ride<'_>,
    step: Step,
) -> Result<()> {
    if step == Step::Crossing {
        // Handled explicitly in `transfer_vehicle` via `carry_harnessed_crossing`
        // with the exact departed zone id.
        return Ok(());
    }
    let moves: Vec<(usize, crate::Point)> = vehicle
        .parts
        .iter()
        .filter_map(|part| {
            let spawn = part.systems.harness?;
            if part.hp == 0 {
                return None;
            }
            let dest = vehicle.position(part.offset)?;
            Some((spawn, dest))
        })
        .collect();
    for (spawn, dest) in moves {
        if let Some(animal) = world.zombies.iter_mut().find(|m| m.spawn_index == spawn) {
            if animal.hp > 0 {
                animal.position = dest;
            }
        }
    }
    Ok(())
}

impl World<'_> {
    /// Hitch a tame, compatible animal (`spawn_index`) to `part_index` on
    /// `vehicle_id`. Matches BN's `vehicle::use_harness`.
    pub fn harness_animal(
        &mut self,
        vehicle_id: u32,
        part_index: usize,
        spawn_index: usize,
    ) -> Result<()> {
        ensure!(
            self.in_wave(gates::VEH_HARNESS),
            "vehicle harnesses require the rules of veh-harness"
        );
        let active = self.active_zone().to_owned();
        let fleet = self.fleet.as_ref().context("vehicles are disabled")?;
        let already_used = fleet.state.vehicles.iter().any(|v| {
            v.parts
                .iter()
                .any(|p| p.systems.harness == Some(spawn_index))
        });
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
        permit!(
            part.hp > 0,
            "마구가 망가졌습니다.",
            "The harness is broken."
        );
        ensure!(is_harness_part(&fleet.data, part), "part is not a harness");
        permit!(
            part.systems.harness.is_none(),
            "이미 동물이 매여 있습니다.",
            "An animal is already harnessed there."
        );
        let dest = vehicle
            .position(part.offset)
            .context("harness position is out of bounds")?;
        permit!(
            vehicle.speed == 0,
            "먼저 차량을 세우세요.",
            "Stop the vehicle first."
        );
        permit!(
            within_reach(self, vehicle_id, dest),
            "마구에 손이 닿지 않습니다.",
            "The harness is out of reach."
        );
        // BN `g->is_empty` of the harness square.
        permit!(
            self.player != dest
                && self
                    .zombies
                    .iter()
                    .all(|m| m.position != dest || m.spawn_index == spawn_index)
                && self
                    .npcs()
                    .all(|n| !n.alive() || n.zone != active || n.position != dest),
            "하네스가 가로막혀있습니다.",
            "The harness is blocked."
        );
        let Some(animal) = self.zombies.iter().find(|m| {
            m.spawn_index == spawn_index
                && m.position.x.abs_diff(self.player.x) <= 1
                && m.position.y.abs_diff(self.player.y) <= 1
        }) else {
            return Err(refusal(
                "바로 옆에 동물이 없습니다.",
                "There is no creature beside you there.",
            ));
        };
        permit!(
            animal.attitude(self.player) == MonsterAttitude::Friend,
            "길들이지 않은 동물입니다.",
            "This creature is not friendly."
        );
        permit!(
            animal_can_be_harnessed(self, animal),
            "이 개체는 하네스를 채울 수 없습니다.",
            "This creature cannot be harnessed."
        );
        permit!(
            bodytype_fits(&fleet.data, part, monster_bodytype(self, animal)),
            "이 동물의 몸에 맞지 않는 마구입니다.",
            "The harness does not fit this creature."
        );
        permit!(
            !already_used,
            "이미 다른 곳에 매여 있습니다.",
            "The animal is already harnessed to a vehicle."
        );
        if let Some(animal) = self
            .zombies
            .iter_mut()
            .find(|m| m.spawn_index == spawn_index)
        {
            animal.position = dest;
        }
        self.vehicle_mut(vehicle_id).parts[part_index]
            .systems
            .harness = Some(spawn_index);
        Ok(())
    }

    /// Unhitch the animal currently attached to `part_index` on `vehicle_id`.
    /// Matches BN's `monexamine::remove_harness`.
    pub fn unharness_animal(
        &mut self,
        vehicle_id: u32,
        part_index: usize,
    ) -> Result<Option<usize>> {
        ensure!(
            self.in_wave(gates::VEH_HARNESS),
            "vehicle harnesses require the rules of veh-harness"
        );
        let dest = {
            let fleet = self.fleet.as_ref().context("vehicles are disabled")?;
            let vehicle = fleet
                .state
                .vehicles
                .iter()
                .find(|v| v.id == vehicle_id)
                .context("vehicle not found")?;
            let part = vehicle
                .parts
                .get(part_index)
                .context("invalid part index")?;
            vehicle
                .position(part.offset)
                .context("harness position is out of bounds")?
        };
        ensure!(
            within_reach(self, vehicle_id, dest),
            "harness is out of reach"
        );
        let fleet = self.fleet.as_mut().expect("fleet");
        let vehicle = fleet
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == vehicle_id)
            .expect("vehicle");
        Ok(vehicle.parts[part_index].systems.harness.take())
    }

    /// BN `effect_harnessed`: an animal in a harness stays where it is put.
    pub(in crate::world) fn harnessed_in_place(&self, spawn_index: usize) -> bool {
        self.in_wave(gates::VEH_HARNESS)
            && self.fleet.as_ref().is_some_and(|fleet| {
                fleet.state.vehicles.iter().any(|v| {
                    v.zone == self.active_zone()
                        && v.parts
                            .iter()
                            .any(|p| p.systems.harness == Some(spawn_index))
                })
            })
    }

    /// Returns the `spawn_index` of the animal hitched to `part_index`, if any.
    pub fn harnessed_animal(&self, vehicle_id: u32, part_index: usize) -> Option<usize> {
        let fleet = self.fleet.as_ref()?;
        fleet
            .state
            .vehicles
            .iter()
            .find(|v| v.id == vehicle_id)?
            .parts
            .get(part_index)?
            .systems
            .harness
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Survivor, Wave};
    use crate::{Calendar, Direction, MapSpec, Point};
    use serde_json::json;
    use std::path::Path;

    fn test_setup(wave: Wave) -> (World<'static>, u32, usize, usize) {
        let data = crate::catalog::checkout::data();
        let vehicles =
            VehicleCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["..........", "..........", "..........", "..........", ".........."],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 4, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        let calendar = Calendar::new(0, 12, 30).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(calendar, 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
        w.enable_vehicles(&vehicles, calendar).unwrap();
        w.elapsed_moves = 100;
        let vid = w
            .spawn_vehicle("bicycle", Point { x: 4, y: 2 }, Direction::East, 0)
            .unwrap();
        let fleet = w.fleet.as_mut().unwrap();
        let v = fleet
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == vid)
            .unwrap();
        let hp = fleet.data.parts()["yoke_harness"].durability;
        v.parts.push(VehiclePart {
            part: "yoke_harness".into(),
            part_id: Default::default(),
            offset: [1, 0],
            hp,
            fuel: None,
            charges: 0,
            liquid: None,
            systems: Default::default(),
            contents: Vec::new(),
        });
        let part_idx = v.parts.len() - 1;
        w.spawn_monster(Point { x: 5, y: 1 }, "mon_horse").unwrap();
        let animal = w.zombies.last_mut().unwrap();
        let spawn_index = animal.spawn_index;
        animal.timers.care = Some(
            serde_json::from_value(
                json!({"fed_until": 8_640_000, "tack": null, "tack_removed": false}),
            )
            .unwrap(),
        );
        (w, vid, part_idx, spawn_index)
    }

    /// Verify wave gating (`0.209.0`), reach check, hitch/unhitch,
    /// `has_harnessed_animal`, `detach_harness`, `release_broken_harness`,
    /// pruning on death, and snapshot round-trip + tampered snapshot rejection
    /// (missing, dead, hostile, duplicate on same vehicle & across two vehicles,
    /// and non-empty `harness` on `0.209.0`).
    #[test]
    fn harness_lifecycle_engine_source_and_validation() {
        let (mut old, vid, part_idx, spawn) = test_setup(Wave::of_release("0.209.0").unwrap());
        assert!(old.harness_animal(vid, part_idx, spawn).is_err());

        let (mut w, vid, part_idx, spawn) = test_setup(Wave::CURRENT);
        // Out of reach is refused.
        w.player = Point { x: 0, y: 0 };
        assert!(w.harness_animal(vid, part_idx, spawn).is_err());
        w.player = Point { x: 4, y: 1 };

        {
            let fleet = w.fleet.as_ref().unwrap();
            let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
            assert!(!v.has_harnessed_animal(&fleet.data));
        }
        w.harness_animal(vid, part_idx, spawn).unwrap();
        assert_eq!(w.harnessed_animal(vid, part_idx), Some(spawn));
        // Out-of-reach unhitch is refused.
        w.player = Point { x: 0, y: 0 };
        assert!(w.unharness_animal(vid, part_idx).is_err());
        w.player = Point { x: 4, y: 1 };

        // Occupied harness cannot be detached.
        {
            let fleet = w.fleet.as_ref().unwrap();
            let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
            assert!(v.has_harnessed_animal(&fleet.data));
            assert!(detach_harness(v, part_idx).is_err());
            let pos = v.position(v.parts[part_idx].offset).unwrap();
            let animal = w.zombies.iter().find(|m| m.spawn_index == spawn).unwrap();
            assert_eq!(animal.position, pos);
        }

        // Snapshot round-trip preserves hitched animal.
        let snap = w.snapshot().unwrap();
        let (mut restored, _, _, _) = test_setup(Wave::CURRENT);
        restored.elapsed_moves = 0;
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert_eq!(restored.harnessed_animal(vid, part_idx), Some(spawn));

        // 0.209.0 rejects non-empty harness state.
        let (mut legacy, _, _, _) = test_setup(Wave::of_release("0.209.0").unwrap());
        legacy.elapsed_moves = 0;
        assert!(legacy
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .is_err());

        // check_harness rejects duplicate hitches on the same vehicle AND across two vehicles.
        let mut dup = w.clone();
        let hp = dup.fleet.as_ref().unwrap().data.parts()["yoke_harness"].durability;
        let v_mut = dup
            .fleet
            .as_mut()
            .unwrap()
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == vid)
            .unwrap();
        v_mut.parts.push(VehiclePart {
            part: "yoke_harness".into(),
            part_id: Default::default(),
            offset: [2, 0],
            hp,
            fuel: None,
            charges: 0,
            liquid: None,
            systems: Default::default(),
            contents: Vec::new(),
        });
        let second_part = v_mut.parts.len() - 1;
        v_mut.parts[second_part].systems.harness = Some(spawn);
        let dup_snap = dup.snapshot().unwrap();
        let (mut target, _, _, _) = test_setup(Wave::CURRENT);
        target.elapsed_moves = 0;
        assert!(target
            .restore_snapshot(&dup_snap, |_| anyhow::bail!("no zones"))
            .is_err());

        // Cross-vehicle duplicate check.
        let mut xdup = w.clone();
        let v2_id = xdup
            .spawn_vehicle("bicycle", Point { x: 1, y: 0 }, Direction::East, 0)
            .unwrap();
        let hp = xdup.fleet.as_ref().unwrap().data.parts()["yoke_harness"].durability;
        let v2 = xdup
            .fleet
            .as_mut()
            .unwrap()
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == v2_id)
            .unwrap();
        v2.parts.push(VehiclePart {
            part: "yoke_harness".into(),
            part_id: Default::default(),
            offset: [1, 0],
            hp,
            fuel: None,
            charges: 0,
            liquid: None,
            systems: Default::default(),
            contents: Vec::new(),
        });
        let v2_part = v2.parts.len() - 1;
        v2.parts[v2_part].systems.harness = Some(spawn);
        let xdup_snap = xdup.snapshot().unwrap();
        let (mut target2, _, _, _) = test_setup(Wave::CURRENT);
        target2.elapsed_moves = 0;
        assert!(target2
            .restore_snapshot(&xdup_snap, |_| anyhow::bail!("no zones"))
            .is_err());

        // Breaking the harness releases the animal.
        let mut broken_w = w.clone();
        let zone = broken_w.active_zone().to_owned();
        release_broken_harness(
            &mut broken_w,
            &BrokenPart {
                vehicle: vid,
                zone,
                part: part_idx,
                position: Point { x: 5, y: 2 },
                damage: crate::DamageType::Bash,
                fuel: None,
                charges: 0,
                liquid: None,
            },
        );
        assert_eq!(broken_w.harnessed_animal(vid, part_idx), None);

        // Killing the animal causes prune_harnessed to release it.
        if let Some(m) = w.zombies.iter_mut().find(|m| m.spawn_index == spawn) {
            m.hp = 0;
        }
        prune_harnessed(&mut w, vid, 0);
        assert_eq!(w.harnessed_animal(vid, part_idx), None);

        // Unhitching an empty slot returns Ok(None).
        assert_eq!(w.unharness_animal(vid, part_idx).unwrap(), None);
    }

    /// What: a real `uncovered_wagon` (`reins_tackle` + `yoke_harness`, no
    /// `foot_pedals` or `CONTROLS`) boards, starts, drives, stays running
    /// across idle ticks, tow-steers, and reloads (both as driver and as
    /// `passenger_only`) once a tame horse is harnessed, while waves before
    /// `VEH_ANIMAL_ENGINE` refuse it.
    /// Why: `ignition.rs`, `noise/acoustics.rs`, `power.rs`, `towing.rs`, and
    /// `CONTROL_ANIMAL` checks omitted animal-only vehicles (`#269`).
    /// How: spawn `wagon` on a `16x12` dirt map with a tame `mon_horse` on
    /// `Wave::CURRENT` and on `0.232.0`.
    #[test]
    fn animal_only_wagon_starts_moves_and_steers_with_harnessed_animal() {
        use crate::world::vehicles::VehicleAction;

        let make = |wave: Wave| {
            let data = crate::catalog::checkout::data();
            let vehicles = VehicleCatalog::load(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
            )
            .unwrap();
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec![".".repeat(16); 12],
                "fill_ter": "t_dirt"
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 8, y: 4 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_lifecycle(42).unwrap();
            let calendar = Calendar::new(0, 12, 30).unwrap();
            w.enable_senses(calendar).unwrap();
            w.enable_mobility(0).unwrap();
            w.enable_environment(calendar, 42).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_web_fields().unwrap();
            w.enable_animal_mounts(175).unwrap();
            w.enable_animal_care().unwrap();
            w.enable_vehicles(&vehicles, calendar).unwrap();
            w.elapsed_moves = 100;
            let vid = w
                .spawn_vehicle("uncovered_wagon", Point { x: 6, y: 6 }, Direction::East, 0)
                .unwrap();
            let yoke_idx = {
                let fleet = w.fleet.as_ref().unwrap();
                let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
                v.parts
                    .iter()
                    .position(|p| p.part == "yoke_harness")
                    .unwrap()
            };
            let yoke_pos = {
                let fleet = w.fleet.as_ref().unwrap();
                let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
                v.position(v.parts[yoke_idx].offset).unwrap()
            };
            w.player = Point {
                x: yoke_pos.x,
                y: yoke_pos.y - 1,
            };
            w.spawn_monster(
                Point {
                    x: yoke_pos.x + 1,
                    y: yoke_pos.y,
                },
                "mon_horse",
            )
            .unwrap();
            let animal = w.zombies.last_mut().unwrap();
            let spawn = animal.spawn_index;
            animal.timers.care = Some(
                serde_json::from_value(
                    json!({"fed_until": 8_640_000, "tack": null, "tack_removed": false}),
                )
                .unwrap(),
            );
            (w, vid, yoke_idx, spawn)
        };

        let (mut old, old_vid, old_yoke, old_spawn) = make(Wave::of_release("0.232.0").unwrap());
        old.harness_animal(old_vid, old_yoke, old_spawn).unwrap();
        assert!(old.vehicle_action(old_vid, VehicleAction::Board).is_err());

        let (mut w, vid, yoke_idx, spawn) = make(Wave::CURRENT);
        assert!(w.vehicle_action(vid, VehicleAction::Board).is_err());
        w.harness_animal(vid, yoke_idx, spawn).unwrap();
        {
            let data = &w.fleet.as_ref().unwrap().data;
            let v = w.vehicle(vid).unwrap();
            assert!(w.animal_pull_watts(v, data) > 0);
            // A lone animal hitch steers only while hitched under VEH_ANIMAL_ENGINE.
            let mut single = v.clone();
            single.parts.retain(|p| p.part != "yoke_harness");
            single.parts.push(v.parts[yoke_idx].clone());
            assert!(single.tow_steers(data, true));
            assert!(!single.tow_steers(data, false));
        }
        w.vehicle_action(vid, VehicleAction::Board).unwrap();
        assert!(w.can_start_engine(vid));
        w.start_engine(vid).unwrap();
        assert!(w.vehicle(vid).unwrap().engine_on);
        w.vehicle_action(
            vid,
            VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(w.vehicle(vid).unwrap().speed, 1);
        let data = w.fleet.as_ref().unwrap().data.clone();
        w.idle_second(vid, 2, &data);
        assert!(w.vehicle(vid).unwrap().engine_on);
        assert_eq!(w.vehicle(vid).unwrap().speed, 1);
        let snap = w.snapshot().unwrap();
        let (mut restored, _, _, _) = make(Wave::CURRENT);
        restored.elapsed_moves = 0;
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert!(restored.vehicle(vid).unwrap().engine_on);
        assert_eq!(restored.vehicle(vid).unwrap().speed, 1);

        // Rider (`passenger_only`) keeps `has_wheel` and round-trips through snapshot restore.
        {
            let data = &w.fleet.as_ref().unwrap().data;
            let v = w.vehicle(vid).unwrap();
            assert!(w.has_wheel(v, data));
        }
        w.set_vehicle_speed(vid, 0);
        w.fleet.as_mut().unwrap().state.passenger_only = true;
        let rider_snap = w.snapshot().unwrap();
        let (mut rider_restored, _, _, _) = make(Wave::CURRENT);
        rider_restored.elapsed_moves = 0;
        rider_restored
            .restore_snapshot(&rider_snap, |_| anyhow::bail!("no zones"))
            .unwrap();
        assert!(rider_restored.vehicle(vid).unwrap().engine_on);
        assert!(rider_restored.passenger_only());
    }
}
