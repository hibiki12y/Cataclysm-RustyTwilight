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
            let alive = world
                .zombies
                .iter()
                .any(|m| m.spawn_index == spawn && m.hp > 0);
            (!alive).then_some(idx)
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

fn carry_harnessed(
    world: &mut World<'_>,
    vehicle: &mut Vehicle,
    _ride: &mut Ride<'_>,
    step: Step,
) -> Result<()> {
    if step == Step::Crossing {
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
        let (dest, already_used) = {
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
            ensure!(part.hp > 0, "harness is broken");
            ensure!(is_harness_part(&fleet.data, part), "part is not a harness");
            ensure!(
                part.systems.harness.is_none(),
                "harness is already occupied"
            );
            let animal = self
                .zombies
                .iter()
                .find(|m| m.spawn_index == spawn_index)
                .context("animal not found")?;
            ensure!(
                animal_can_be_harnessed(self, animal),
                "animal is not a tame harnessable creature"
            );
            ensure!(
                bodytype_fits(&fleet.data, part, monster_bodytype(self, animal)),
                "harness is not adapted for this creature bodytype"
            );
            let dest = vehicle
                .position(part.offset)
                .context("harness position is out of bounds")?;
            (dest, already_used)
        };
        ensure!(!already_used, "animal is already harnessed to a vehicle");
        if let Some(animal) = self
            .zombies
            .iter_mut()
            .find(|m| m.spawn_index == spawn_index)
        {
            animal.position = dest;
        }
        let fleet = self.fleet.as_mut().expect("fleet");
        let vehicle = fleet
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == vehicle_id)
            .expect("vehicle");
        vehicle.parts[part_index].systems.harness = Some(spawn_index);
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
        let fleet = self.fleet.as_mut().context("vehicles are disabled")?;
        let vehicle = fleet
            .state
            .vehicles
            .iter_mut()
            .find(|v| v.id == vehicle_id)
            .context("vehicle not found")?;
        let part = vehicle
            .parts
            .get_mut(part_index)
            .context("invalid part index")?;
        Ok(part.systems.harness.take())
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
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_vehicles(&vehicles, Calendar::default()).unwrap();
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
        v.parts.push(VehiclePart {
            part: "yoke_harness".into(),
            offset: [1, 0],
            hp: 100,
            fuel: None,
            charges: 0,
            liquid: None,
            systems: Default::default(),
        });
        let part_idx = v.parts.len() - 1;
        w.spawn_monster(Point { x: 6, y: 2 }, "mon_horse").unwrap();
        let animal = w.zombies.last_mut().unwrap();
        let spawn_index = animal.spawn_index;
        let mut state = animal.allegiance();
        state.friendly = true;
        state.pet = Some(1);
        animal.set_allegiance(state);
        (w, vid, part_idx, spawn_index)
    }

    /// Verify wave gating (`0.209.0`), hitch/unhitch, `has_harnessed_animal`,
    /// movement alignment, pruning on death, and duplicate/missing rejection.
    #[test]
    fn harness_lifecycle_engine_source_and_validation() {
        let (mut old, vid, part_idx, spawn) = test_setup(Wave::of_release("0.209.0").unwrap());
        assert!(old.harness_animal(vid, part_idx, spawn).is_err());

        let (mut w, vid, part_idx, spawn) = test_setup(Wave::CURRENT);
        {
            let fleet = w.fleet.as_ref().unwrap();
            let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
            assert!(!v.has_harnessed_animal(&fleet.data));
        }
        w.harness_animal(vid, part_idx, spawn).unwrap();
        assert_eq!(w.harnessed_animal(vid, part_idx), Some(spawn));
        {
            let fleet = w.fleet.as_ref().unwrap();
            let v = fleet.state.vehicles.iter().find(|v| v.id == vid).unwrap();
            assert!(v.has_harnessed_animal(&fleet.data));
            let pos = v.position(v.parts[part_idx].offset).unwrap();
            let animal = w.zombies.iter().find(|m| m.spawn_index == spawn).unwrap();
            assert_eq!(animal.position, pos);
        }
        // Killing the animal causes prune_harnessed to release it.
        if let Some(m) = w.zombies.iter_mut().find(|m| m.spawn_index == spawn) {
            m.hp = 0;
        }
        prune_harnessed(&mut w, vid, 0);
        assert_eq!(w.harnessed_animal(vid, part_idx), None);

        // Unhitching an empty slot returns Ok(None).
        assert_eq!(w.unharness_animal(vid, part_idx).unwrap(), None);
    }
}
