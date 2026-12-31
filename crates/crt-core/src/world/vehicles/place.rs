//! Roll a mapgen variant once per zone. A multi-section map shares its
//! placement rolls. Only the section containing an origin attempts a spawn.
mod condition;
mod notes;
mod office;
mod wreck;
use super::{data::Rules, World, FACINGS};
use crate::{
    mapgen::{spawn_rates::vehicle_chance, weights::Weighted},
    overmap::SiteSection,
    random::Random,
    Point,
};
use anyhow::{ensure, Context, Result};
#[allow(unused_imports)] // For vehicles from mission updates.
pub(in crate::world) use condition::{Condition, Draft};
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Variant {
    origin: [u16; 2],
    weight: u32,
    /// All sections of one map share this list.
    #[serde(serialize_with = "serialize_entries")]
    entries: Arc<[Placement]>,
}

impl Variant {
    /// Put other names in the place of the given ones.
    pub fn rename(&mut self, names: &BTreeMap<String, String>) {
        if self.entries.iter().any(|e| names.contains_key(&e.id)) {
            let mut entries = self.entries.to_vec();
            for entry in &mut entries {
                if let Some(name) = names.get(&entry.id) {
                    entry.id.clone_from(name);
                }
            }
            self.entries = entries.into();
        }
    }
}

fn serialize_entries<S: Serializer>(
    entries: &Arc<[Placement]>,
    out: S,
) -> std::result::Result<S::Ok, S::Error> {
    entries.as_ref().serialize(out)
}

#[derive(Clone, Debug, Serialize)]
struct Placement {
    id: String,
    x: [u16; 2],
    y: [u16; 2],
    repeat: [u16; 2],
    chance: u8,
    angles: Vec<i32>,
    fuel: Option<u8>,
    status: i64,
}

fn range(v: &Value) -> Result<[u16; 2]> {
    if let Some(n) = v.as_u64() {
        return Ok([n.try_into()?; 2]);
    }
    let [a, b]: [u16; 2] = serde_json::from_value(v.clone())?;
    Ok([a.min(b), a.max(b)])
}
fn pick([a, b]: [u16; 2], rng: &mut Random) -> u16 {
    a + rng.below(u64::from(b - a) + 1) as u16
}
pub(super) fn read(rules: &mut Rules, row: &Value) -> Result<()> {
    let weight = row["weight"].as_i64().unwrap_or(1000);
    if row["disabled"] == true || weight <= 0 || row["om_terrain"].is_null() {
        return Ok(());
    }
    let weight = weight.try_into()?;
    let entries: Arc<[_]> = read_vehicles(&row["object"]["place_vehicles"])?.into();
    let mut register = |v: &Value, x: usize, y: usize| -> Result<()> {
        if let Some(id) = v.as_str().filter(|s| *s != "null") {
            let origin = [u16::try_from(x * 24)?, u16::try_from(y * 24)?];
            rules
                .placements
                .entry(id.into())
                .or_default()
                .push(Variant {
                    origin,
                    weight,
                    entries: Arc::clone(&entries),
                });
        }
        Ok(())
    };
    match row["om_terrain"].as_array() {
        Some(targets) => {
            for (y, t) in targets.iter().enumerate() {
                if let Some(cols) = t.as_array() {
                    for (x, v) in cols.iter().enumerate() {
                        register(v, x, y)?;
                    }
                } else {
                    register(t, 0, 0)?;
                }
            }
        }
        None => register(&row["om_terrain"], 0, 0)?,
    }
    Ok(())
}

fn read_vehicles(vehicles: &Value) -> Result<Vec<Placement>> {
    let mut entries = vec![];
    for e in vehicles.as_array().into_iter().flatten() {
        let repeat = e.get("repeat").map(range).transpose()?.unwrap_or([1, 1]);
        ensure!(repeat[1] <= 256, "excessive vehicle repeat count");
        let angles = match e.get("rotation") {
            Some(v) if v.is_array() => serde_json::from_value(v.clone())?,
            Some(v) => vec![serde_json::from_value(v.clone())?],
            None => vec![0],
        };
        ensure!(!angles.is_empty(), "empty vehicle rotations");
        entries.push(Placement {
            id: e["vehicle"].as_str().context("missing vehicle")?.into(),
            x: range(&e["x"])?,
            y: range(&e["y"])?,
            repeat,
            angles,
            chance: e["chance"].as_u64().unwrap_or(100).min(100) as u8,
            fuel: e["fuel"].as_u64().map(|n| n.min(100) as u8),
            status: e["status"].as_i64().unwrap_or(-1),
        });
    }
    Ok(entries)
}

impl World<'_> {
    /// Both initial mapgen and later mission updates roll fuel and wear.
    pub(in crate::world) fn spawn_mapgen_vehicle(
        &mut self,
        model: &str,
        origin: Point,
        facing: crate::Direction,
        fuel: u8,
        wear: u16,
    ) -> Result<u32> {
        let id = self.spawn_vehicle(model, origin, facing, fuel)?;
        for deck in self.deck_ids(id) {
            for part in &mut self.vehicle_mut(deck).parts {
                part.hp = (u32::from(part.hp) * u32::from(wear) / 100).max(1) as u16;
            }
        }
        Ok(id)
    }

    /// BN puts the vehicles on the map before the monsters of their tile exist. Each monster
    /// then takes its own square if it can, else a free one within 3 (`map.cpp`,
    /// `spawn_monsters_submap`). Here the monsters come first, so they step aside, unless the
    /// vehicle is not placed at all. CRT monsters never stand in a vehicle.
    pub(super) fn settle_among_monsters(
        &mut self,
        v: condition::Draft,
        lot: &mut Vec<condition::Draft>,
        rolls: &mut Random,
    ) -> bool {
        if !self.in_wave(crate::world::gates::W_EXTRAS_CORE) {
            return self.settle_vehicle(v, lot, rolls);
        }
        let under: Vec<Point> = v
            .vehicle
            .parts
            .iter()
            .filter_map(|part| v.vehicle.position(part.offset))
            .collect();
        let radius = if self.in_wave(crate::world::gates::W_FLOATING_CARGO_SHIP)
            && self.fleet.as_ref().is_some_and(|f| {
                v.vehicle
                    .working(&f.data)
                    .any(|(_, d)| d.has_flag("FLOATS"))
            }) {
            let half_x = under
                .iter()
                .map(|p| p.x.abs_diff(v.vehicle.origin.x))
                .max()
                .unwrap_or(0);
            let half_y = under
                .iter()
                .map(|p| p.y.abs_diff(v.vehicle.origin.y))
                .max()
                .unwrap_or(0);
            half_x.min(half_y).saturating_add(3).clamp(3, 16)
        } else {
            3
        };
        let (max_x, max_y) = (
            self.map.width().saturating_sub(1),
            self.map.height().saturating_sub(1),
        );
        let mut taken: Vec<Point> = vec![];
        let mut moves: Vec<(usize, Point, Point)> = vec![];
        for (index, monster) in self.zombies.iter().enumerate() {
            let from = monster.position;
            if !under.contains(&from) {
                continue;
            }
            let free = |p: &Point| {
                !under.contains(p)
                    && !taken.contains(p)
                    && self.map.standing_cost(*p).is_some()
                    && self.map.at(*p).is_some_and(|cell| {
                        monster
                            .definition
                            .map_or(true, |def| def.allows_water_depth(cell))
                    })
                    && self.unoccupied(*p)
                    && !lot.iter().any(|old| old.vehicle.occupies(*p))
            };
            let to = (from.y.saturating_sub(radius)..=from.y.saturating_add(radius).min(max_y))
                .flat_map(|y| {
                    (from.x.saturating_sub(radius)..=from.x.saturating_add(radius).min(max_x))
                        .map(move |x| Point { x, y })
                })
                .filter(free)
                .min_by_key(|p| {
                    let (dx, dy) = (p.x.abs_diff(from.x), p.y.abs_diff(from.y));
                    (dx.max(dy), u32::from(dx * dx + dy * dy), p.y, p.x)
                });
            // Without a square nobody moves, and the vehicle does not fit.
            let Some(to) = to else {
                return self.settle_vehicle(v, lot, rolls);
            };
            taken.push(to);
            moves.push((index, from, to));
        }
        for &(index, _, to) in &moves {
            self.zombies[index].position = to;
        }
        let placed = self.settle_vehicle(v, lot, rolls);
        if !placed {
            for &(index, from, _) in &moves {
                self.zombies[index].position = from;
            }
        }
        placed
    }

    pub fn populate_vehicles(&mut self, map_id: &str, seed: u64) -> Result<Vec<u32>> {
        let section = SiteSection {
            map: map_id.to_owned(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        };
        self.populate_vehicle_sections(Some(&[section]), seed)
    }

    /// Place the selected variant on the actual rotated, translated map.
    /// A floor is marked populated only after all its sections are processed.
    pub fn populate_vehicle_sections(
        &mut self,
        layout: Option<&[SiteSection]>,
        seed: u64,
    ) -> Result<Vec<u32>> {
        let seed = if layout.is_some() {
            seed
        } else {
            self.map.section_seed.unwrap_or(seed)
        };
        let fallback = self.map.section.clone();
        let layout = layout.unwrap_or(fallback.as_slice());
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let zone = self.active_zone().to_owned();
        if fleet.state.populated.contains(&zone) {
            return Ok(vec![]);
        }
        let data = fleet.data.clone();
        // Mapgen's vehicles collide as in BN, and can break walls.
        let collide = self.in_wave(crate::world::gates::W_MAPGEN_VEHICLES);
        let before = collide.then(|| self.clone());
        let mut requests = vec![];
        let mut ids = vec![];
        let mut pending_locks = vec![];
        office::populate(self, layout, seed, &mut ids);
        if let Some(wrecks) = self
            .field_target()
            .and_then(|(job, _, _)| self.mission_definition(job))
            .and_then(|q| q.convoy_wrecks())
            .map(<[_]>::to_vec)
        {
            // The caller reserved the actual east-facing footprints during
            // mapgen. Status 1 and fuel 0 are the normal wreck rules below.
            let mut staged = self.clone();
            for wreck in wrecks {
                let id = staged.spawn_vehicle(
                    &wreck.vehicle,
                    wreck.origin(),
                    crate::Direction::East,
                    0,
                )?;
                for part in &mut staged.vehicle_mut(id).parts {
                    part.hp = (part.hp / 5).max(1);
                }
                pending_locks.push((id, 1));
                ids.push(id);
            }
            *self = staged;
        }
        let camp = self
            .field_target()
            .and_then(|(job, _, _)| self.mission_definition(job))
            .and_then(|q| q.start_vehicles())
            .map(read_vehicles)
            .transpose()?
            .map(|entries| Variant {
                origin: [0, 0],
                weight: 1,
                entries: entries.into(),
            });
        for tile in layout {
            let ordinary = data
                .0
                .placements
                .get(&tile.map)
                .map(|variants| {
                    Weighted::from_counts(variants.iter().map(|v| (v, v.weight)))
                        .map(|choices| *choices.pick(&mut Random(!seed)))
                        .map_err(anyhow::Error::msg)
                })
                .transpose()?;
            let mut wanted = vec![];
            for section in ordinary
                .into_iter()
                .chain(camp.as_ref().filter(|_| tile.map == "field"))
            {
                let mut rng = Random(seed ^ 0x7665_6869_636c_6573);
                for entry in section.entries.iter() {
                    for _ in 0..pick(entry.repeat, &mut rng) {
                        let chance = if collide {
                            vehicle_chance(self.map.catalog(), u32::from(entry.chance))
                        } else {
                            u32::from(entry.chance)
                        };
                        if rng.below(100) >= u64::from(chance) {
                            continue;
                        }
                        let x = pick(entry.x, &mut rng);
                        let y = pick(entry.y, &mut rng);
                        let angle = entry.angles[rng.below(entry.angles.len() as u64) as usize];
                        let fuel = entry.fuel.unwrap_or_else(|| rng.below(51) as u8);
                        let model = data.choose(&entry.id, &mut rng).expect("validated group");
                        let facing = ((angle.rem_euclid(360) + 22) / 45) as usize;
                        // `lake_floating_cargo.json` leaves `rotation: 0`, which puts the
                        // 49-tile hull perpendicular to the `_east` horizontal special (#442).
                        let turn = if self.in_wave(crate::world::gates::W_CARGO_SHIP_HEADING)
                            && tile.map.starts_with("floating_cargo_ship_")
                            && model == "cargo_ship"
                            && angle.rem_euclid(360) == 0
                        {
                            6
                        } else {
                            0
                        };
                        let dir = FACINGS[(facing + turn + 2 * usize::from(tile.turns)) % 8];
                        let wear = match entry.status {
                            0 => 100,
                            1 => 20,
                            _ => 40 + rng.below(61) as u16,
                        };
                        if [x / 24 * 24, y / 24 * 24] != section.origin {
                            continue;
                        }
                        let at = tile
                            .translate(Point {
                                x: x % 24,
                                y: y % 24,
                            })
                            .context("invalid vehicle map coordinates")?;
                        if collide {
                            wanted.push(notes::Request {
                                model: model.to_owned(),
                                at,
                                facing: dir,
                                fuel,
                                wear,
                                status: entry.status,
                            });
                        } else if let Ok(id) = self.spawn_mapgen_vehicle(model, at, dir, fuel, wear)
                        {
                            pending_locks.push((id, entry.status));
                            ids.push(id);
                        }
                    }
                }
            }
            requests.push((tile.clone(), wanted));
        }
        let mut tall = vec![];
        if collide {
            tall = self.place_noted_vehicles(&requests, seed, &mut ids)?;
        }
        self.lock_vehicles(&pending_locks, seed);
        if self.door_fittings_enabled() && !pending_locks.is_empty() {
            let door_data = self.fleet.as_ref().expect("enabled").data.clone();
            for &(id, status) in &pending_locks {
                let mut rolls = Random(seed ^ super::access::DOOR_STREAM ^ u64::from(id));
                let lock = match status {
                    0 => true,
                    -1 => rolls.below(100) < 67,
                    1 => rolls.below(100) < 34,
                    _ => false,
                };
                let lock = self.door_locks(id, lock, &door_data);
                let mut open_rolls =
                    Random(seed ^ super::access::DOOR_STREAM ^ ((u64::from(id)) << 32));
                self.vehicle_mut(id)
                    .init_door_fittings(&door_data, lock, &mut open_rolls);
            }
        }
        // Vehicles that collide are filled before the collisions, as in BN.
        let furnished = if collide {
            self.furnish_stocked_vehicles(&ids, seed)
        } else {
            self.furnish_vehicles(&ids, seed)
        }
        .and_then(|()| self.finish_decks(&tall, seed));
        if let Err(error) = furnished {
            if let Some(before) = before {
                *self = before;
                return Err(error);
            }
            let fleet = self.fleet.as_mut().expect("enabled");
            let count = fleet.state.vehicles.len() - ids.len();
            fleet.state.vehicles.truncate(count);
            self.refresh_vehicle_sight();
            return Err(error);
        }
        self.fleet
            .as_mut()
            .expect("enabled")
            .state
            .populated
            .insert(zone);
        self.refresh_vehicle_sight();
        Ok(ids)
    }

    pub(in crate::world) fn register_bare_vehicles(&mut self, id: &str) {
        if let Some(fleet) = &mut self.fleet {
            fleet.state.populated.insert(id.to_owned());
        }
    }

    pub(in crate::world) fn forget_vehicle_zone(&mut self, id: &str) {
        if let Some(fleet) = &mut self.fleet {
            fleet.state.populated.remove(id);
        }
    }

    /// Remember empty areas too. A missing record could duplicate a wreck
    /// after driving it out of its original zone and returning on foot.
    pub fn validate_vehicle_zones(&self) -> Result<()> {
        if let Some(fleet) = &self.fleet {
            let pocket_ok = self.in_wave(crate::world::gates::ITEMS_POCKET_DIMENSION);
            ensure!(
                self.visited_zones()
                    .filter(|z| !(pocket_ok && self.pocket_boundary(z).is_some()))
                    .all(|z| fleet.state.populated.contains(z)),
                "missing vehicle population record"
            );
        }
        Ok(())
    }
}
