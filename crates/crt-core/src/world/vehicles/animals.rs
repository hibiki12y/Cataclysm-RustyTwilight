//! Vehicle animal carriers (`src/vehicle/vehicle_use.cpp`:
//! `use_monster_capture`, `src/iuse.cpp`: `capture_monster_veh`).
//!
//! A `CAPTURE_MONSTER_VEH` part captures and releases one living creature only
//! while installed on a vehicle. The occupant lives in `World::carriers` under
//! a standalone cargo item matching the part's base item, so its timers,
//! origin zone, size limit and snapshot validation reuse `world::carriers`.

use anyhow::{bail, ensure, Context, Result};

use super::fittings::permit;
use super::{
    systems::{Case, System},
    Vehicle, VehicleCatalog, World,
};
use crate::{
    world::{
        carriers::{CarrierDenial, CarrierOutcome, CarrierReport, CarrierTarget, ESCAPE_MOVES},
        gates, Monster,
    },
    CreatureSize, Point,
};

/// Vehicle-part flag (and item `use_action`) for installed animal carriers.
pub(in crate::world) const CAPTURE_VEH: &str = "CAPTURE_MONSTER_VEH";

pub(super) const ROW: System = System {
    name: "animal",
    wave: gates::ANIMAL_CARRIER_VEHICLE,
    check: Some(check),
    detach,
    ..System::NONE
};

fn check(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        let Some(item) = part.systems.animal else {
            continue;
        };
        let def = case
            .data
            .parts()
            .get(&part.part)
            .context("unknown animal carrier part")?;
        ensure!(
            def.flags.contains(CAPTURE_VEH),
            "only a CAPTURE_MONSTER_VEH part holds an animal"
        );
        ensure!(
            case.world.carried_creature(item).is_some(),
            "empty animal carrier part"
        );
    }
    Ok(())
}

fn detach(v: &Vehicle, part: usize) -> Result<()> {
    ensure!(
        v.parts.get(part).and_then(|p| p.systems.animal).is_none(),
        "empty the animal carrier before removal"
    );
    Ok(())
}

impl<'a> World<'a> {
    fn vehicle_carrier_enabled(&self) -> bool {
        self.in_wave(gates::ANIMAL_CARRIER_VEHICLE) && self.carriers_possible()
    }

    fn vehicle_carrier_capacity(
        &self,
        data: &VehicleCatalog,
        part_id: &str,
    ) -> Option<CreatureSize> {
        let def = data.parts().get(part_id)?;
        if !def.flags.contains(CAPTURE_VEH) {
            return None;
        }
        self.map
            .catalog()
            .item_definition(&def.item)?
            .creature_capacity
    }

    /// The creature held inside a vehicle part, if any.
    pub fn vehicle_animal(&self, id: u32, part: usize) -> Option<&Monster<'a>> {
        let item = self.vehicle(id)?.parts.get(part)?.systems.animal?;
        self.carried_creature(item)
    }

    /// Indices of unbroken `CAPTURE_MONSTER_VEH` parts installed on `id`.
    pub fn vehicle_carrier_parts(&self, id: u32) -> Vec<usize> {
        if !self.vehicle_carrier_enabled() {
            return Vec::new();
        }
        let (Some(v), Some(fleet)) = (self.vehicle(id), self.fleet.as_ref()) else {
            return Vec::new();
        };
        v.parts
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.hp > 0
                    && fleet
                        .data
                        .parts()
                        .get(&p.part)
                        .is_some_and(|d| d.flags.contains(CAPTURE_VEH))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Valid adjacent capture or release squares for an installed carrier part.
    pub fn vehicle_carrier_targets(
        &self,
        id: u32,
        part: usize,
    ) -> Result<Vec<CarrierTarget>, CarrierDenial> {
        if self.ridden_animal().is_some() {
            return Err(CarrierDenial::Mounted);
        }
        let (Some(v), Some(fleet)) = (self.vehicle(id), self.fleet.as_ref()) else {
            return Err(CarrierDenial::NoCreature);
        };
        let Some(slot) = v.parts.get(part).filter(|p| p.hp > 0) else {
            return Err(CarrierDenial::NoCreature);
        };
        let capacity = self.vehicle_carrier_capacity(&fleet.data, &slot.part);
        if capacity.is_none() {
            return Err(CarrierDenial::TooBig);
        }
        if let Some(item) = slot.systems.animal {
            let Some(inside) = self.carried_creature(item) else {
                return Err(CarrierDenial::NoCreature);
            };
            let creature = self.creature_name(inside);
            let targets: Vec<_> = self
                .adjacent_squares()
                .filter(|&at| self.may_release(inside, at))
                .map(|at| CarrierTarget {
                    at,
                    creature: creature.clone(),
                    one_in: None,
                })
                .collect();
            return if targets.is_empty() {
                Err(CarrierDenial::NoRoom)
            } else {
                Ok(targets)
            };
        }
        let max_size = capacity.expect("checked");
        let mut targets = Vec::new();
        let mut refusals = Vec::new();
        for at in self.adjacent_squares() {
            let Some(m) = self
                .zombies
                .iter()
                .find(|m| m.position == at && self.can_see_monster(m))
            else {
                continue;
            };
            if self.creature_size_of(m) > max_size {
                refusals.push(CarrierDenial::TooBig);
            } else if self.bound_creature(m) {
                refusals.push(CarrierDenial::Bound);
            } else {
                targets.push(CarrierTarget {
                    at,
                    creature: self.creature_name(m),
                    one_in: Self::one_in(m, self.friend_now(m)),
                });
            }
        }
        if !targets.is_empty() {
            return Ok(targets);
        }
        Err(refusals
            .into_iter()
            .find(|&why| why == CarrierDenial::Bound)
            .unwrap_or(CarrierDenial::NoCreature))
    }

    /// Capture an adjacent creature into an installed `CAPTURE_MONSTER_VEH`
    /// part, or release the occupant onto an adjacent free square. A refusal
    /// leaves the world unchanged.
    pub fn use_vehicle_carrier(
        &mut self,
        id: u32,
        part: usize,
        at: Point,
    ) -> Result<CarrierReport> {
        ensure!(
            self.vehicle_carrier_enabled(),
            "vehicle animal carriers are disabled"
        );
        ensure!(self.hp > 0, "only the living use vehicle carriers");
        permit!(
            !self.vehicle(id).is_some_and(|v| v.speed != 0)
                && !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "먼저 차량을 세우세요.",
            "Stop the vehicle first."
        );
        permit!(
            self.ridden_animal().is_none(),
            "탈것에 탄 채로는 할 수 없습니다.",
            "You cannot do that while mounted."
        );
        let (part_id, part_pos, base_item, occupied) = {
            let v = self.vehicle(id).context("unknown vehicle")?;
            let fleet = self.fleet.as_ref().context("vehicle rules disabled")?;
            let slot = v.parts.get(part).context("unknown vehicle part")?;
            ensure!(slot.hp > 0, "part is broken");
            let def = fleet
                .data
                .parts()
                .get(&slot.part)
                .context("unknown vehicle part")?;
            ensure!(
                def.flags.contains(CAPTURE_VEH),
                "part cannot carry an animal"
            );
            let pos = v.position(slot.offset).context("part outside map")?;
            (
                slot.part.clone(),
                pos,
                def.item.clone(),
                slot.systems.animal,
            )
        };
        permit!(
            self.can_access_items(part_pos),
            "운반장에 손이 닿지 않습니다.",
            "The carrier is out of reach."
        );
        let targets = self.vehicle_carrier_targets(id, part);
        if !targets.as_ref().is_ok_and(|t| t.iter().any(|t| t.at == at)) {
            bail!("the vehicle carrier cannot be used there: {part_id}");
        }
        let mut next = self.clone();
        let (outcome, item, creature) = if let Some(item) = occupied {
            let inside = next
                .carried_creature(item)
                .context("empty vehicle carrier")?;
            let creature = next.creature_name(inside);
            next.free(item, at)?;
            next.vehicle_mut(id).parts[part].systems.animal = None;
            next.discard_cargo_item(item);
            (CarrierOutcome::Released, item, creature)
        } else {
            let index = next
                .zombies
                .iter()
                .position(|m| m.position == at)
                .context("no creature there")?;
            let m = &next.zombies[index];
            let creature = next.creature_name(m);
            let caught = Self::one_in(m, next.friend_now(m)).map_or(true, |chance| {
                next.lifecycle_rolls(m.spawn_index, next.elapsed_moves, b"capture")
                    .below(u64::from(chance))
                    == 0
            });
            if caught {
                let kind = next
                    .map
                    .catalog()
                    .item_kind(&base_item)
                    .context("missing carrier item type")?;
                let item = next.insert_items(kind, 1, None)?;
                next.contain(index, item)?;
                next.shelve(item);
                next.vehicle_mut(id).parts[part].systems.animal = Some(item);
                (CarrierOutcome::Caught, item, creature)
            } else {
                (CarrierOutcome::Escaped, 0, creature)
            }
        };
        let moves = if outcome == CarrierOutcome::Escaped {
            next.work(next.elapsed_cost(ESCAPE_MOVES))?;
            ESCAPE_MOVES
        } else {
            next.reset_aim();
            next.clear_action_feedback();
            next.invalidate_visibility();
            next.observe();
            0
        };
        *self = next;
        Ok(CarrierReport {
            outcome,
            item,
            creature,
            moves,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data, vehicles::VehicleCatalog, Calendar, Direction, MapSpec, Survivor,
        Wave,
    };
    use serde_json::{json, Value};

    const ME: Point = Point { x: 4, y: 4 };
    const CAR: Point = Point { x: 5, y: 4 };
    const PET: Point = Point { x: 4, y: 5 };
    const FREE: Point = Point { x: 3, y: 4 };

    fn vehicle_data() -> VehicleCatalog {
        let rows = vec![
            json!({
                "type": "vehicle_part",
                "id": "frame",
                "item": "frame",
                "location": "structure",
                "symbol": "+",
                "durability": 100,
                "flags": ["MOUNTABLE", "INITIAL_PART"]
            }),
            json!({
                "type": "vehicle_part",
                "id": "bench",
                "item": "frame",
                "location": "center",
                "symbol": "#",
                "durability": 100,
                "flags": ["SEAT", "BOARDABLE", "CONTROLS"]
            }),
            json!({
                "type": "vehicle_part",
                "id": "livestock_stall",
                "item": "livestock_carrier",
                "location": "center",
                "symbol": "]",
                "durability": 100,
                "flags": ["BOARDABLE", "CARGO", "COVERED", "CAPTURE_MONSTER_VEH"]
            }),
            json!({
                "type": "vehicle",
                "id": "hauler",
                "name": "hauler",
                "parts": [
                    { "x": 0, "y": 0, "parts": ["frame", "bench"] },
                    { "x": 0, "y": 1, "parts": ["frame", "livestock_stall"] }
                ]
            }),
        ];
        VehicleCatalog::from_json(&Value::from(rows).to_string()).unwrap()
    }

    fn yard() -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 10],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        World::new(spec.build(data()).unwrap(), ME).unwrap()
    }

    fn setup(wave: Wave) -> (World<'static>, u32, usize) {
        let mut w = yard();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_vehicles(&vehicle_data(), Calendar::default())
            .unwrap();
        let id = w.spawn_vehicle("hauler", CAR, Direction::East, 0).unwrap();
        w.spawn_monster(PET, "mon_dog").unwrap();
        let stall = w.vehicle_carrier_parts(id).first().copied().unwrap_or(0);
        (w, id, stall)
    }

    /// Checks that capturing a creature adds its exact weight to the vehicle
    /// mass, that the creature stays registered across a zone change, and that
    /// releasing restores the original vehicle mass.
    #[test]
    fn capture_adds_mass_and_travels_across_zones() {
        let (mut w, veh, stall) = setup(Wave::CURRENT);
        w.zombies[0].timers.friendly_until = Some(6000);
        let dog_mass = w
            .monster_definition(w.zombies[0].kind)
            .unwrap()
            .life
            .weight_mg;
        let base_mass = w.shoved_mass(veh).unwrap();
        let report = w.use_vehicle_carrier(veh, stall, PET).unwrap();
        assert_eq!(report.outcome, CarrierOutcome::Caught);
        assert_eq!(w.shoved_mass(veh).unwrap(), base_mass + dog_mass);

        // Move the vehicle and survivor to a new zone and release the occupant there.
        w.enter_zone("elsewhere", Some(yard())).unwrap();
        w.vehicle_mut(veh).zone = "elsewhere".to_owned();
        w.refresh_vehicle_sight();
        assert!(w.vehicle_animal(veh, stall).is_some());
        let released = w.use_vehicle_carrier(veh, stall, FREE).unwrap();
        assert_eq!(released.outcome, CarrierOutcome::Released);
        assert_eq!(w.shoved_mass(veh).unwrap(), base_mass);
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[0].position, FREE);
    }

    /// Checks that a campaign on an earlier wave has no vehicle animal carrier
    /// parts and refuses capture calls.
    #[test]
    fn vehicle_carrier_waits_for_its_wave() {
        let (mut w, veh, stall) = setup(Wave::of_release("0.209.0").unwrap());
        assert!(w.vehicle_carrier_parts(veh).is_empty());
        assert!(w.use_vehicle_carrier(veh, stall, PET).is_err());
    }
}
