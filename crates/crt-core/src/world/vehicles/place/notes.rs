//! The vehicles of map symbols and nested maps, and the collisions of all vehicles of a map, as
//! BN's `add_vehicle` settles them.

use super::{
    super::{data::VehicleCatalog, decks::Finish, Vehicle, FACINGS, MAX_PARTS, MAX_VEHICLES},
    condition::{fill_reactors, Condition, Draft},
    wreck,
};
use crate::{
    annotations::{Note, VehicleNote, VehicleSource},
    mapgen::spawn_rates::vehicle_chance,
    overmap::SiteSection,
    random::Random,
    world::World,
    Direction, Point,
};
use std::collections::BTreeMap;

use anyhow::{Context, Result};

const NOTE_STREAM: u64 = 0x7665_685f_6e6f_7465;
const REQUEST_STREAM: u64 = 0x7665_685f_7265_7175;
const FAULT_STREAM: u64 = 0x656e_6766_6175_6c74;
const REACTOR_STREAM: u64 = 0x7665_685f_7265_6163;
const DECK_STREAM: u64 = 0x7665_685f_6465_636b;
const CRASH_STREAM: u64 = 0x7665_685f_6372_6173;
const CART: &str = "shopping_cart";

/// A `place_vehicles` entry of a section after the rolls of the section loop.
pub(super) struct Request {
    pub model: String,
    pub at: Point,
    pub facing: Direction,
    pub fuel: u8,
    pub wear: u16,
    pub status: i64,
}

/// How an attempt to put a vehicle down ended.
enum Fit {
    Placed,
    /// BN refuses it, and loses the vehicles that it had already absorbed.
    Refused,
    /// Only CRT refuses it. Nothing changes.
    Unfit,
}

fn solid(world: &World<'_>, p: Point) -> bool {
    world.map.at(p).map_or(true, |c| c.move_cost().is_none())
}

fn deep(world: &World<'_>, p: Point) -> bool {
    world
        .map
        .at(p)
        .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
}

fn floats(v: &Vehicle, data: &VehicleCatalog) -> bool {
    v.working(data).any(|(_, d)| d.flags.contains("FLOATS"))
}

fn inside(section: &SiteSection, p: Point) -> bool {
    p.x.checked_sub(section.origin.x).is_some_and(|x| x < 24)
        && p.y.checked_sub(section.origin.y).is_some_and(|y| y < 24)
}

impl World<'_> {
    /// All vehicles that mapgen wants on this map, in BN's order: for each tile the symbols,
    /// `place_vehicles`, then the nested maps. `sections` has one entry for each section of the
    /// layout. `made` has the ids of this visit, the last ones of the fleet.
    pub(super) fn place_noted_vehicles(
        &mut self,
        sections: &[(SiteSection, Vec<Request>)],
        seed: u64,
        made: &mut Vec<u32>,
    ) -> Result<Vec<(u32, Finish)>> {
        let convoy = self
            .field_target()
            .and_then(|(job, _, _)| self.mission_definition(job))
            .is_some_and(|q| q.convoy_wrecks().is_some());
        let notes: Vec<(Point, VehicleNote)> = self
            .annotated_map()
            .into_iter()
            .flat_map(|map| map.annotations())
            .filter_map(|entry| match &entry.note {
                Note::Vehicle(note) => Some((entry.position, note)),
                _ => None,
            })
            .filter(|(_, note)| match note.source {
                VehicleSource::Section => false,
                VehicleSource::Nested => !convoy,
                VehicleSource::Symbol => note.round == 0,
            })
            .map(|(at, note)| (at, note.clone()))
            .collect();
        let fleet = self.fleet.as_mut().expect("enabled");
        let data = fleet.data.clone();
        let items = self.map.catalog();
        let first = fleet.state.vehicles.len() - made.len();
        let mut lot: Vec<Draft> = fleet
            .state
            .vehicles
            .split_off(first)
            .into_iter()
            .map(|v| Draft::of(v, &data, items))
            .collect();
        for draft in &mut lot {
            self.stock_draft(draft, seed, None)?;
        }
        let mut note_index: u64 = 0;
        for (number, (section, requests)) in sections.iter().enumerate() {
            let here = |nested: bool| {
                notes
                    .iter()
                    .filter(move |(at, n)| inside(section, *at) && n.nested == nested)
            };
            for (at, note) in here(false) {
                self.settle_note(*at, note, seed, number as u64, note_index, &mut lot)?;
                note_index += 1;
            }
            for (index, request) in requests.iter().enumerate() {
                let Ok(v) = self.instantiate_vehicle(
                    &request.model,
                    request.at,
                    request.facing,
                    request.fuel,
                ) else {
                    continue;
                };
                let mut v = Draft::of(v, &data, self.map.catalog());
                v.status = Some(request.status);
                v.finish = Finish::Worn {
                    fuel: request.fuel,
                    wear: request.wear,
                };
                for i in 0..v.vehicle.parts.len() {
                    let part = &v.vehicle.parts[i];
                    let durability = data.parts()[&part.part].durability;
                    let health = (u32::from(part.hp) * u32::from(request.wear) / 100).max(1);
                    v.set_health(i, durability, health);
                }
                if request.status != 0 && self.in_wave(crate::world::gates::ITEMS_ENGINE_FAULTS) {
                    let stream = seed ^ FAULT_STREAM ^ ((number as u64) << 32) ^ index as u64;
                    v.add_engine_faults(false, &data, items, &mut Random(stream));
                }
                if self.generators_enabled() {
                    let stream = seed ^ REACTOR_STREAM ^ ((number as u64) << 32) ^ index as u64;
                    let fuel = i32::from(request.fuel);
                    fill_reactors(&mut v.vehicle, fuel, &data, items, &mut Random(stream));
                }
                let mut rolls =
                    Random(seed ^ REQUEST_STREAM ^ ((number as u64) << 32) ^ index as u64);
                self.stock_draft(&mut v, seed, Some(rolls.0))?;
                self.settle_among_monsters(v, &mut lot, &mut rolls);
            }
            for (at, note) in here(true) {
                self.settle_note(*at, note, seed, number as u64, note_index, &mut lot)?;
                note_index += 1;
            }
        }
        for (at, note) in &notes {
            if !sections.iter().any(|(section, _)| inside(section, *at)) {
                self.settle_note(*at, note, seed, sections.len() as u64, note_index, &mut lot)?;
                note_index += 1;
            }
        }
        if self.in_wave(crate::world::gates::W_EXTRAS_WRECKS) {
            self.crash_wrecks(&mut lot, &notes, &data);
        }
        made.clear();
        let mut tall = Vec::new();
        let mut cond_locks = Vec::new();
        let mut req_locks = Vec::new();
        let refrigeration = self.vehicle_refrigeration_enabled();
        let fleet = self.fleet.as_mut().expect("enabled");
        for draft in lot {
            let held = draft.held.clone();
            let locked = draft.locked;
            let status = draft.status;
            let finish = draft.finish;
            let mut v = draft.finish();
            if refrigeration {
                v.cargo_parts = held;
            }
            v.id = fleet.state.vehicles.len() as u32 + 1;
            made.push(v.id);
            if locked == Some(true) {
                cond_locks.push(v.id);
            } else if let Some(status) = status {
                req_locks.push((v.id, status));
            }
            v.sync_part_ids(&fleet.data);
            // A vehicle that ran into another one has lost its upper decks.
            if !v.systems.wreck
                && fleet
                    .data
                    .prototypes()
                    .get(&v.prototype)
                    .is_some_and(|model| !model.decks.is_empty())
            {
                tall.push((v.id, finish));
            }
            fleet.state.vehicles.push(v);
        }
        self.stock_turrets(made, seed)?;
        for &id in &cond_locks {
            self.apply_condition_lock(id, true);
        }
        self.lock_vehicles(&req_locks, seed);
        if self.door_fittings_enabled() {
            let mut applied = BTreeMap::new();
            for &id in &cond_locks {
                applied.insert(id, true);
            }
            let door_data = self.fleet.as_ref().expect("enabled").data.clone();
            for &(id, status) in &req_locks {
                let mut rolls = Random(seed ^ super::super::access::DOOR_STREAM ^ u64::from(id));
                let lock = match status {
                    0 => true,
                    -1 => rolls.below(100) < 67,
                    1 => rolls.below(100) < 34,
                    _ => false,
                };
                let lock = self.door_locks(id, lock, &door_data);
                applied.entry(id).or_insert(lock);
            }
            for &id in made.iter() {
                let lock = applied.get(&id).copied().unwrap_or(false);
                let mut rolls =
                    Random(seed ^ super::super::access::DOOR_STREAM ^ ((u64::from(id)) << 32));
                self.vehicle_mut(id)
                    .init_door_fittings(&door_data, lock, &mut rolls);
            }
        }
        self.refresh_vehicle_sight();
        self.refresh_senses();
        Ok(tall)
    }

    /// Raise and fill the upper decks of new vehicles.
    pub(super) fn finish_decks(&mut self, tall: &[(u32, Finish)], seed: u64) -> Result<()> {
        for &(id, finish) in tall {
            // A hook of a mod can have put another vehicle there.
            if self.vehicle(id).is_some_and(Vehicle::has_decks) {
                continue;
            }
            self.raise_decks(id, finish)?;
            for deck in self.deck_ids(id).into_iter().skip(1) {
                self.fill_deck(deck, seed)?;
                self.stock_turrets(&[deck], seed)?;
            }
        }
        Ok(())
    }

    /// Make the vehicle of one note, if its chance says so.
    /// Salt the per-note seed by `(seed, zone, section, note_index, at)` so
    /// multi-section specials like `Rest_Area` do not clone identical damage
    /// and battery across sections (`LPB-05`).
    fn settle_note(
        &mut self,
        at: Point,
        note: &VehicleNote,
        seed: u64,
        section_number: u64,
        note_index: u64,
        lot: &mut Vec<Draft>,
    ) -> Result<()> {
        let mut salt = crate::fingerprint::Fingerprint::new();
        salt.record(&(
            seed,
            self.active_zone(),
            section_number,
            note_index,
            at.x,
            at.y,
            note.seed,
        ))?;
        let note_seed = salt.finish();
        // Keep section-0 chance/model rolls on `note.seed ^ NOTE_STREAM` so
        // single-section mapgen fixtures retain their exact prototype selection,
        // while salting multi-section slots (`section_number > 0`) and all
        // damage/battery/fault/reactor rolls by `(seed, zone, section, index, at)`.
        let mut choice_rolls = if section_number == 0 {
            Random(note.seed ^ NOTE_STREAM)
        } else {
            Random(note_seed ^ NOTE_STREAM)
        };
        // BN's roll against `chance / 100` in whole percent. At 0 it never passes.
        let chance = vehicle_chance(self.map.catalog(), note.chance);
        if choice_rolls.below(100) >= u64::from(chance) {
            return Ok(());
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let model = data
            .choose(&note.vehicle, &mut choice_rolls)
            .context("empty vehicle group")?;
        let mut rolls = Random(note_seed ^ NOTE_STREAM);
        let condition = Condition::roll(note.fuel, note.status, &mut rolls);
        let facing = FACINGS[((note.rotation.rem_euclid(360) + 22) / 45) as usize % 8];
        // An unknown model places nothing.
        let Ok(v) = self.instantiate_vehicle(model, at, facing, 0) else {
            return Ok(());
        };
        let items = self.map.catalog();
        let mut v = Draft::of(v, &data, items);
        condition.apply(&mut v, &data, items, &mut rolls);
        v.locked = Some(condition.locked);
        v.finish = Finish::Rolled {
            condition,
            seed: note_seed ^ DECK_STREAM,
        };
        if self.in_wave(crate::world::gates::ITEMS_ENGINE_FAULTS) {
            if let Some(destroyed) = condition.engine_wear() {
                let mut rolls = Random(note_seed ^ FAULT_STREAM);
                v.add_engine_faults(destroyed, &data, items, &mut rolls);
            }
        }
        if self.generators_enabled() {
            // Its own stream, so that the rest of the vehicle stays as it was.
            let mut rolls = Random(note_seed ^ REACTOR_STREAM);
            fill_reactors(&mut v.vehicle, condition.fuel, &data, items, &mut rolls);
        }
        if self.fleet.as_ref().expect("enabled").state.tank_liquids {
            let now = self.tank_turn();
            for part in &mut v.vehicle.parts {
                part.liquid = part
                    .fuel
                    .as_deref()
                    .filter(|_| part.charges != 0)
                    .and_then(|id| super::super::TankLiquid::fresh(items, id, now));
            }
        }
        // BN fills the cargo before the collision.
        self.stock_draft(&mut v, seed, Some(rolls.0))?;
        self.settle_among_monsters(v, lot, &mut rolls);
        Ok(())
    }

    /// The loot of a vehicle that is not down yet.
    fn stock_draft(&mut self, v: &mut Draft, seed: u64, twin: Option<u64>) -> Result<()> {
        let loot = self.load_vehicle(&v.vehicle, seed, twin)?;
        (v.vehicle.cargo, v.held) = loot.into_iter().unzip();
        Ok(())
    }

    /// Empty the seats that crew zombies took and smash crashed hulls after
    /// vehicle loot has been placed (so intact compartments keep their items).
    fn crash_wrecks(
        &mut self,
        lot: &mut [Draft],
        notes: &[(Point, VehicleNote)],
        data: &VehicleCatalog,
    ) {
        for (at, note) in notes {
            let Some(crash) = note.crash.as_ref() else {
                continue;
            };
            let Some(draft) = lot
                .iter_mut()
                .find(|d| d.vehicle.origin == *at && d.vehicle.prototype == note.vehicle)
            else {
                continue;
            };
            let mut dropped = Vec::new();
            let mut kept_cargo = Vec::new();
            let mut kept_held = Vec::new();
            for (id, part) in draft.vehicle.cargo.drain(..).zip(draft.held.drain(..)) {
                let offset = draft.vehicle.parts[part].offset;
                if crash.emptied.contains(&offset) {
                    dropped.push(id);
                } else {
                    kept_cargo.push(id);
                    kept_held.push(part);
                }
            }
            draft.vehicle.cargo = kept_cargo;
            draft.held = kept_held;
            if !dropped.is_empty() {
                self.discard_cargo(&dropped);
            }
            let mut rolls = Random(note.seed ^ CRASH_STREAM);
            wreck::smash_at(draft, data, crash, &mut rolls);
            for part in &mut draft.vehicle.parts {
                if part.hp == 0 {
                    part.charges = 0;
                    part.liquid = None;
                }
            }
            let spilled = std::mem::take(&mut draft.spilled);
            if !spilled.is_empty() {
                self.spill_cargo(spilled);
            }
        }
    }

    /// Put what fell off a vehicle on the ground, or near it where it cannot lie.
    fn spill_cargo(&mut self, spilled: Vec<(Point, u64)>) {
        let zone = self.active_zone().to_owned();
        for (at, id) in spilled {
            let keeps = self.map.at(at).is_some_and(|c| c.move_cost().is_some());
            self.drop_stored_items(&zone, at, std::iter::once(id));
            self.settle_rubble(at, &[id], keeps);
            // A pack of which only one use could be removed.
            if !keeps && self.instance(id).is_some_and(|i| i.position == Some(at)) {
                self.destroy_loot(id);
            }
        }
    }

    /// Put a vehicle down as BN's `add_vehicle` does, among the vehicles of this visit, which are
    /// in `lot` and not in the fleet. False if it was refused.
    pub(in crate::world) fn settle_vehicle(
        &mut self,
        mut v: Draft,
        lot: &mut Vec<Draft>,
        rolls: &mut Random,
    ) -> bool {
        let others = self.fleet.as_ref().map_or(0, |f| f.state.vehicles.len());
        if others + lot.len() >= MAX_VEHICLES || v.vehicle.parts.is_empty() {
            self.discard_cargo(&v.vehicle.cargo);
            return false;
        }
        self.empty_wrong_tanks(&mut v.vehicle);
        let mut joined = vec![];
        let mut made = v.clone();
        match self.collide(&mut made, lot, &mut joined, rolls) {
            Fit::Placed => {
                if made.vehicle.parts.is_empty() {
                    let spilled: Vec<u64> = made.spilled.iter().map(|&(_, id)| id).collect();
                    self.discard_cargo(&made.vehicle.cargo);
                    self.discard_cargo(&spilled);
                    drop_from(lot, joined);
                    return false;
                }
                let carts: Vec<usize> = (0..lot.len())
                    .filter(|&i| {
                        let old = &lot[i].vehicle;
                        old.prototype == CART
                            && made.vehicle.parts.iter().any(|p| {
                                made.vehicle
                                    .position(p.offset)
                                    .is_some_and(|at| old.occupies(at))
                            })
                    })
                    .collect();
                // BN leaves such a cart under the vehicle, with its loot. CRT
                // has one vehicle on a square, so the loot falls out.
                for &i in carts.iter().filter(|i| !joined.contains(i)) {
                    let old = &lot[i];
                    for (&id, &part) in old.vehicle.cargo.iter().zip(&old.held) {
                        if let Some(at) = old.vehicle.position(old.vehicle.parts[part].offset) {
                            made.spilled.push((at, id));
                        }
                    }
                }
                joined.extend(carts);
                drop_from(lot, joined);
                let spilled = std::mem::take(&mut made.spilled);
                lot.push(made);
                self.spill_cargo(spilled);
                true
            }
            Fit::Refused => {
                // With the loot of all that it had absorbed, including parts
                // already dropped by `wreck::smash`.
                let spilled: Vec<u64> = made.spilled.iter().map(|&(_, id)| id).collect();
                self.discard_cargo(&made.vehicle.cargo);
                self.discard_cargo(&spilled);
                drop_from(lot, joined);
                false
            }
            Fit::Unfit => {
                self.discard_cargo(&v.vehicle.cargo);
                false
            }
        }
    }

    /// A model of a mod can name a fuel that its tank does not take. The liquid rules refuse
    /// such a tank in a save, so it stays empty. A reactor is no tank and keeps its fuel.
    fn empty_wrong_tanks(&self, v: &mut Vehicle) {
        let Some(fleet) = self.fleet.as_ref().filter(|f| f.state.tank_liquids) else {
            return;
        };
        for part in &mut v.parts {
            let def = &fleet.data.parts()[&part.part];
            let wrong = |f| !def.accepts_liquid(f) && self.reactor_room(def, f).is_none();
            if part.fuel.as_deref().is_some_and(wrong) {
                part.charges = 0;
                part.liquid = None;
            }
        }
    }

    fn collide(
        &mut self,
        v: &mut Draft,
        lot: &[Draft],
        joined: &mut Vec<usize>,
        rolls: &mut Random,
    ) -> Fit {
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        // Refuse what only CRT refuses before anything breaks. Restore allows one vehicle on a
        // square, and BN looks only at the squares of frames.
        let afloat = floats(&v.vehicle, &data);
        let framed: Vec<Point> = wreck::standalone(&v.vehicle, &data)
            .filter_map(|i| v.vehicle.position(v.vehicle.parts[i].offset))
            .collect();
        for part in &v.vehicle.parts {
            let Some(p) = v.vehicle.position(part.offset) else {
                return Fit::Unfit;
            };
            if self.map.at(p).is_none() || !self.unoccupied(p) {
                return Fit::Unfit;
            }
            let framed_here = framed.contains(&p);
            if solid(self, p) {
                if !framed_here {
                    return Fit::Unfit;
                }
            } else if !(self.has_room(&v.vehicle, p) || deep(self, p) && !afloat) {
                return Fit::Unfit;
            }
            let shared = lot.iter().any(|old| {
                old.vehicle.prototype != CART
                    && old.vehicle.occupies(p)
                    && !framed.iter().any(|&q| old.vehicle.occupies(q))
            });
            if !framed_here && shared {
                return Fit::Unfit;
            }
        }
        let mut walls;
        let mut joins = 0;
        'again: loop {
            // The mark for walls starts anew after each join.
            walls = false;
            let frames: Vec<usize> = wreck::standalone(&v.vehicle, &data).collect();
            for i in frames {
                let Some(p) = v.vehicle.position(v.vehicle.parts[i].offset) else {
                    return Fit::Unfit;
                };
                if deep(self, p) && !floats(&v.vehicle, &data) {
                    return Fit::Refused;
                }
                if v.vehicle.prototype == CART
                    && (lot.iter().any(|d| d.vehicle.occupies(p)) || solid(self, p))
                {
                    return Fit::Refused;
                }
                let other = (0..lot.len()).find(|&j| {
                    !joined.contains(&j)
                        && lot[j].vehicle.prototype != CART
                        && lot[j].vehicle.occupies(p)
                });
                if let Some(j) = other {
                    if !wreck::fits(&v.vehicle, &lot[j].vehicle, &data) {
                        return Fit::Refused;
                    }
                    if wreck::absorb(v, lot[j].clone()).is_err() {
                        return Fit::Unfit;
                    }
                    joined.push(j);
                    joins += 1;
                    continue 'again;
                }
                if solid(self, p) {
                    self.clear_for_vehicle(p, rolls);
                    if solid(self, p) {
                        return Fit::Refused;
                    }
                    walls = true;
                }
            }
            break;
        }
        for _ in 0..usize::from(walls) + joins {
            wreck::smash(v, &data, rolls);
        }
        let room = v.vehicle.parts.iter().all(|part| {
            v.vehicle
                .position(part.offset)
                .is_some_and(|p| self.has_room(&v.vehicle, p))
        });
        if v.vehicle.parts.is_empty() {
            return Fit::Refused;
        }
        if v.vehicle.parts.len() > MAX_PARTS || !room {
            return Fit::Unfit;
        }
        Fit::Placed
    }
}

fn drop_from(lot: &mut Vec<Draft>, gone: Vec<usize>) {
    let mut index = 0;
    lot.retain(|_| {
        index += 1;
        !gone.contains(&(index - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::path::Path;

    /// What: a 1-part vehicle whose sole frame is destroyed during mapgen wall
    /// collision is dropped instead of being pushed as an unloadable 0-part
    /// wreck. Why: `audit-world` P0-6 / `audit-saves` P0-14. How: collide a
    /// 1-HP `frame_wood_light` vehicle with a wooden wall across deterministic
    /// seeds and verify `lot` never receives a 0-part vehicle and saves stay valid.
    #[test]
    fn settle_vehicle_drops_zero_part_wreck_after_wall_smash() {
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let mut dropped = false;
        for seed in 0..32u64 {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [
                    "..........",
                    "..........",
                    "..........",
                    "..........",
                    "..........",
                    ".....#....",
                    "..........",
                    "..........",
                    "..........",
                    "..........",
                ],
                "fill_ter": "t_pavement",
                "terrain": {"#": "t_wall_wood"},
            }))
            .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            let vdata = w.fleet.as_ref().unwrap().data.clone();
            let mut v = Vehicle::new(1, "cart", "valley", Point { x: 5, y: 5 }, Direction::East);
            v.parts.push(super::super::super::VehiclePart::new(
                "frame_wood_light_cross",
                [0, 0],
                1,
            ));
            let rock = w.place_single_by_id(Point { x: 2, y: 1 }, "rock").unwrap();
            w.store_cargo(rock).unwrap();
            v.cargo.push(rock);
            let mut draft = Draft::of(v, &vdata, w.map.catalog());
            draft.held.push(0);
            let mut lot = Vec::new();
            let mut rolls = Random(seed ^ CRASH_STREAM);
            let placed = w.settle_vehicle(draft, &mut lot, &mut rolls);
            assert!(lot.iter().all(|d| !d.vehicle.parts.is_empty()));
            if !placed {
                dropped = true;
                assert!(w.items.cargo.is_empty(), "orphaned cargo after refusal");
            }
            if placed {
                w.fleet.as_mut().unwrap().state.vehicles =
                    lot.into_iter().map(Draft::finish).collect();
            }
            let snap = w.snapshot().unwrap();
            let mut reloaded =
                World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
            reloaded.enable_wave(Wave::CURRENT).unwrap();
            reloaded.set_survivor(Survivor::new(&data)).unwrap();
            reloaded
                .enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            reloaded
                .restore_snapshot(&snap, |_| unreachable!())
                .unwrap();
        }
        assert!(
            dropped,
            "expected at least one wall smash to destroy the 1-hp frame"
        );
    }
}
