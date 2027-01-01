//! A BN overmap tile is four 12×12 submaps. Retain the original runs and
//! stack coordinates so restoring a CRT save never depends on the BN world.
mod absent;
pub(in crate::world) use absent::Absent;
mod activities;
mod actors;
pub(super) use activities::omitted;
pub(in crate::world::bn_save) use activities::{BodyTask, ItemTask, MultiTask};
pub(super) use actors::{ContainedAnimal, ContainedCat, UNPLACED};
mod bags;
mod boarding;
mod consoles;
mod crops;
mod daylight;
mod extras;
mod fixtures;
mod fluids;
mod hordes;
mod husbandry;
mod journal;
mod lesson;
mod limits;
pub(in crate::world) use activities::NativeCraft;
pub(in crate::world::bn_save) use limits::{check_values, Budget};
pub use limits::{ImportLimit, LimitExceeded};
pub(in crate::world) use limits::{MAX_AREAS, MAX_NEW_OBJECTS};
mod memory;
pub(super) use memory::Memory;
mod pet_play;
mod pet_stash;
pub(in crate::world::bn_save) use husbandry::NativeWork;
mod records;
mod rider;
pub(in crate::world::bn_save) use pet_stash::NativeStash;
mod study;
pub(in crate::world) use boarding::Boarding;
pub(in crate::world) use journal::Journal;
pub use lesson::NativeLesson;
pub use study::{NativeSpellPractice, NativeSpellStudy};
mod floors;
pub use floors::NativeStairPush;
mod generate;
pub(in crate::world::bn_save) use generate::Atlas;
pub use generate::LiftFloor;
pub(in crate::world) use generate::{Unsaved, UnsavedState};
mod residents;
mod source;
mod spawns;
mod travel;
pub(in crate::world) use spawns::choose as choose_spawn;
mod vehicles;
mod wiring;
use super::{items::MAX_STATE_BYTES, BnSave, Inventory, StartingItem, World, LIMIT};
use crate::map::conditions::{Conditions, LoadedField};
use crate::world::{loot_zones::LootZones, SaveFault};
use crate::{Catalog, Cell, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use source::Source;
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    path::Path,
};

const UNSAVED_ROCK: &str = "Unsaved submaps are blocked with rock.";
const SIDE: u16 = 120;
const SUB: u16 = 12;
type Abs = [i32; 3];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Nearby {
    origin: Abs,
    chunks: Vec<Chunk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conditions: Option<Conditions>,
    actors: actors::Actors,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boarding: Option<boarding::Boarding>,
    /// Initial grip on the starting floor, after separating racked vehicles.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    grab: Option<crate::vehicles::VehicleGrab>,
    /// The square of the furniture in the hands of the survivor.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    held: Option<Point>,
    pub(super) fleet: Vec<vehicles::Parked>,
    pub(super) ground: Vec<(Point, Vec<StartingItem>)>,
    /// Safe-reference map for the starting area's ground items. `None` marks
    /// ambiguous duplicate references. Not serialized.
    #[serde(skip)]
    pub(super) references: BTreeMap<u64, Option<activities::Lying>>,
    /// Ground carriers read from this area, before floors are sorted and
    /// assigned final zone indices.
    #[serde(skip)]
    carried: Vec<super::cages::LocalCarrier>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    extras: Option<extras::Extras>,
    /// Set fish traps: the square and the seconds since BN set them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) fish_traps: Vec<(Point, i64)>,
    /// Running millstones and smoking racks: the square and the seconds
    /// since BN started them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) runs: Vec<(Point, i64)>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    at: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sky: Option<[u16; SUB as usize]>,
    /// The squares with nothing above them, if `sky` differs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bare: Option<[u16; SUB as usize]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    consoles: Vec<consoles::Console>,
    #[serde(default, skip_serializing_if = "zero")]
    temperature: i16,
    // Preserve the original run lengths, omitting maps with no hot squares.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    radiation: Vec<u32>,
    terrain: Vec<(String, u16)>,
    furniture: Vec<(u16, u16, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    traps: Vec<(u16, u16, String)>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Run {
    Single(String),
    Repeated(String, u16),
}

fn zero(n: &i16) -> bool {
    *n == 0
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    temperature: i16,
    #[serde(default, deserialize_with = "read_radiation")]
    radiation: Vec<u32>,
    version: u8,
    coordinates: Abs,
    terrain: Vec<Run>,
    #[serde(default)]
    furniture: Vec<(u16, u16, String)>,
    #[serde(default)]
    traps: Vec<(u16, u16, String)>,
    #[serde(default)]
    items: Vec<Value>,
    #[serde(default)]
    computers: Value,
    #[serde(default)]
    vehicles: Vec<vehicles::RawVehicle>,
    #[serde(default)]
    spawns: Vec<spawns::Marker>,
    #[serde(default)]
    fields: Vec<Value>,
    #[serde(default)]
    active_furniture: Vec<Value>,
    #[serde(flatten)]
    extras: extras::Rows,
}

/// A BN submap serializes radiation as alternating intensity and count,
/// independently of the terrain runs. Validate before expanding any count.
fn radiation_length(runs: &[u32]) -> Result<u32> {
    ensure!(
        runs.len() <= 2 * usize::from(SUB * SUB) && runs.len() % 2 == 0,
        "invalid BN radiation pairs"
    );
    let mut remaining = u32::from(SUB * SUB);
    let mut nonzero = 0;
    for pair in runs.chunks_exact(2) {
        let (strength, count) = (pair[0], pair[1]);
        ensure!(
            strength <= i32::MAX as u32 && count > 0 && count <= remaining,
            "invalid BN radiation run"
        );
        remaining -= count;
        if strength > 0 {
            nonzero += count;
        }
    }
    ensure!(remaining == 0, "incomplete BN radiation");
    Ok(nonzero)
}

fn read_radiation<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<u32>, D::Error> {
    let runs = Vec::<u32>::deserialize(d)?;
    match radiation_length(&runs).map_err(serde::de::Error::custom)? {
        0 => Ok(Vec::new()),
        _ => Ok(runs),
    }
}

fn origin([x, y, z]: Abs) -> Result<Abs> {
    ensure!(
        (-10..=10).contains(&z)
            && x.unsigned_abs() <= 2_000_000_000
            && y.unsigned_abs() <= 2_000_000_000,
        "invalid BN world coordinates"
    );
    Ok([(x.div_euclid(24) - 2) * 24, (y.div_euclid(24) - 2) * 24, z])
}
fn offset(at: Point, x: u16, y: u16) -> Result<Point> {
    ensure!(x < SUB && y < SUB, SaveFault::OutsideSubmap);
    Ok(Point {
        x: at.x + x,
        y: at.y + y,
    })
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

impl Nearby {
    fn local(&self, [x, y, z]: Abs) -> Option<Point> {
        let [ox, oy, oz] = self.origin;
        let x = u16::try_from(x.checked_sub(ox)?).ok()?;
        let y = u16::try_from(y.checked_sub(oy)?).ok()?;
        (z == oz && x < SIDE && y < SIDE).then_some(Point { x, y })
    }

    fn validate_chunks(&self, terminals_enabled: bool) -> Result<HashSet<Point>> {
        ensure!(
            (1..=100).contains(&self.chunks.len()),
            "invalid BN submap count"
        );
        let mut seen = HashSet::new();
        for c in &self.chunks {
            c.validate_consoles(terminals_enabled)?;
            ensure!(
                c.sky.map_or(true, |rows| (0..10).contains(&self.origin[2])
                    && rows.into_iter().all(|r| r < 1 << SUB)),
                "invalid BN daylight mask"
            );
            ensure!(
                c.bare.map_or(true, |rows| c
                    .sky
                    .is_some_and(|sky| (rows.iter()).zip(sky).all(|(r, s)| r & !s == 0))),
                "invalid BN roof mask"
            );
            ensure!(
                c.at.x < SIDE
                    && c.at.y < SIDE
                    && c.at.x % SUB == 0
                    && c.at.y % SUB == 0
                    && seen.insert(c.at),
                "invalid or duplicate BN submap"
            );
            if !c.radiation.is_empty() {
                ensure!(
                    radiation_length(&c.radiation)? > 0,
                    "empty BN radiation layer"
                );
            }
            let mut remaining = SUB * SUB;
            for (id, n) in &c.terrain {
                ensure!(valid_id(id) && *n > 0, "invalid BN terrain run");
                remaining = remaining
                    .checked_sub(*n)
                    .context("oversized BN terrain run")?;
            }
            ensure!(remaining == 0, "incomplete BN terrain");
            let mut occupied = HashSet::new();
            ensure!(c.traps.len() <= usize::from(SUB * SUB), "too many BN traps");
            for (x, y, id) in &c.traps {
                ensure!(
                    valid_id(id) && id != "tr_null" && occupied.insert(offset(c.at, *x, *y)?),
                    "invalid or duplicate BN trap"
                );
            }
            occupied.clear();
            for (x, y, id) in &c.furniture {
                ensure!(
                    valid_id(id) && occupied.insert(offset(c.at, *x, *y)?),
                    "invalid or duplicate BN furniture"
                );
            }
        }
        Ok(seen)
    }

    fn validate(&self, player: Abs, starting: bool, terminals_enabled: bool) -> Result<()> {
        let [x, y, z] = self.origin;
        let home = origin(player)?;
        ensure!(
            if starting {
                self.origin == home
            } else {
                (-10..=10).contains(&z)
                    && x.abs_diff(home[0]) % u32::from(SIDE) == 0
                    && y.abs_diff(home[1]) % u32::from(SIDE) == 0
                    && x.abs_diff(home[0]).saturating_add(y.abs_diff(home[1]))
                        <= u32::from(SIDE) * (MAX_AREAS as u32 - 1)
            },
            "BN world origin mismatch"
        );
        let seen = self.validate_chunks(terminals_enabled)?;
        let saved = |p: Point| {
            seen.contains(&Point {
                x: p.x / SUB * SUB,
                y: p.y / SUB * SUB,
            })
        };
        ensure!(
            !starting || self.local(player).is_some_and(saved),
            "BN player submap was not saved"
        );
        if let Some(initial) = &self.conditions {
            initial.validate(saved)?;
        }
        self.actors.validate(saved)?;
        for m in &self.actors.states {
            ensure!(
                m.spawn_center.map_or(true, |center| saved(center)
                    && center.x.abs_diff(m.position.x) <= 3
                    && center.y.abs_diff(m.position.y) <= 3),
                "invalid BN monster spawn center"
            );
            ensure!(
                m.mission.map_or(true, |(uid, p)| uid > 0
                    && self.local(p) == Some(m.position)),
                "invalid BN monster mission position"
            );
        }
        self.validate_vehicle_cables()?;
        for vehicle in &self.fleet {
            vehicle.validate(&saved)?;
        }
        let mut stacks = HashSet::new();
        for (at, stack) in &self.ground {
            ensure!(
                saved(*at) && stacks.insert(*at) && !stack.is_empty(),
                "invalid or duplicate BN stack"
            );
        }
        if let Some(extras) = &self.extras {
            extras.validate(saved)?;
            ensure!(
                extras.crops.iter().all(|(at, _)| !stacks.contains(at)),
                "invalid or duplicate BN crop"
            );
        }
        for &(at, age) in &self.runs {
            ensure!(saved(at) && age >= 0, "invalid BN running device");
        }
        Ok(())
    }

    fn read_with_options(
        source: &mut Source,
        player: Abs,
        inventory: &mut Inventory<'_>,
        starting: bool,
        terminals_enabled: bool,
        opts: crate::parallel::Options,
    ) -> Result<Option<Self>> {
        let [ox, oy, z] = origin(player)?;
        let mut area = Self {
            origin: [ox, oy, z],
            chunks: vec![],
            conditions: None,
            ground: vec![],
            references: BTreeMap::new(),
            carried: vec![],
            actors: Default::default(),
            boarding: None,
            grab: None,
            held: None,
            fleet: vec![],
            extras: None,
            fish_traps: Vec::new(),
            runs: Vec::new(),
        };
        let mut conditions = Conditions::default();
        let mut extras = extras::Extras::default();
        let mut tiles = vec![];
        let mut fetched = Vec::with_capacity(25);
        for y in oy / 24..oy / 24 + 5 {
            for x in ox / 24..ox / 24 + 5 {
                let path = format!(
                    "maps/{}.{}.{z}/{x}.{y}.{z}.map",
                    x.div_euclid(32),
                    y.div_euclid(32)
                );
                let raw = source.fetch_map_raw(&path);
                fetched.push((x, y, path, raw));
            }
        }
        let max_map = limits::MAX_MAP_RECORD;
        let save_version = source.version;
        let data = inventory.data;
        let decoded = crate::parallel::par_map_indexed(&fetched, opts, |_, (_, _, path, raw)| {
            let Ok(Some(ref raw)) = *raw else {
                return Ok::<_, anyhow::Error>(None);
            };
            let decoded = raw
                .decode(max_map)
                .with_context(|| format!("reading BN world record {path}"))?;
            let slot = match decoded {
                source::RawDecoded::TooLarge => None,
                source::RawDecoded::Bytes { bytes, valid } => {
                    let parsed = if valid.is_ok() {
                        (|| -> Result<Vec<Raw>> {
                            let rows: Vec<Value> = serde_json::from_slice(&bytes)
                                .with_context(|| format!("invalid BN map {path}"))?;
                            ensure!((1..=4).contains(&rows.len()), "invalid BN submap group");
                            let mut out = Vec::with_capacity(rows.len());
                            for mut row in rows {
                                let own = row["version"]
                                    .as_i64()
                                    .context("missing BN submap version")?;
                                let own = super::version::check(own, "submap")?;
                                super::version::submap(&mut row, save_version, own, data)?;
                                out.push(
                                    Raw::deserialize(row)
                                        .with_context(|| format!("invalid BN map {path}"))?,
                                );
                            }
                            Ok(out)
                        })()
                    } else {
                        Ok(Vec::new())
                    };
                    Some((bytes.len(), valid, parsed))
                }
            };
            Ok(Some(slot))
        });
        for ((x, y, path, fetch_res), item) in fetched.into_iter().zip(decoded) {
            if fetch_res
                .with_context(|| format!("reading BN world record {path}"))?
                .is_none()
            {
                continue;
            }
            let Some(slot) = item? else {
                continue;
            };
            let Some((bytes_len, valid, parsed)) = slot else {
                return Err(source.limit_error(max_map))
                    .with_context(|| format!("reading BN world record {path}"));
            };
            source
                .charge_bytes(bytes_len, max_map)
                .with_context(|| format!("reading BN world record {path}"))?;
            valid.with_context(|| format!("reading BN world record {path}"))?;
            let raw = parsed?;
            for mut sm in raw {
                let [sx, sy, sz] = sm.coordinates;
                ensure!(
                    [sx.div_euclid(2), sy.div_euclid(2), sz] == [x, y, z],
                    "BN submap coordinates mismatch"
                );
                let at = area
                    .local([sx * 12, sy * 12, z])
                    .context("BN submap outside import")?;
                conditions.read_submap(
                    at,
                    &sm.fields,
                    &sm.active_furniture,
                    sm.version,
                    &mut tiles,
                    inventory,
                )?;
                extras.read_submap(at, sz, sm.extras, inventory)?;
                ensure!(sm.items.len() % 3 == 0, "truncated BN stack");
                extras.add_crops(crops::take_seeds(
                    at,
                    &mut sm.furniture,
                    &mut sm.items,
                    inventory,
                )?);
                let terrain = sm
                    .terrain
                    .into_iter()
                    .map(|run| match run {
                        Run::Single(id) => (id, 1),
                        Run::Repeated(id, n) => (id, n),
                    })
                    .collect();
                let consoles = consoles::read(&sm.computers, terminals_enabled)?;
                area.chunks.push(Chunk {
                    sky: None,
                    bare: None,
                    consoles,
                    at,
                    terrain,
                    temperature: sm.temperature,
                    radiation: sm.radiation,
                    furniture: sm.furniture,
                    traps: sm.traps,
                });
                // Also neighbors that are rejected later keep these.
                inventory.read.take(sm.spawns.len())?;
                area.queue_spawns(at, sm.spawns)?;
                for vehicle in sm.vehicles {
                    inventory.read.take(1 + vehicle.part_count())?;
                    area.fleet.push(vehicle.parse(at, inventory)?);
                }
                for row in sm.items.chunks_exact(3) {
                    let pos = offset(
                        at,
                        serde_json::from_value(row[0].clone())?,
                        serde_json::from_value(row[1].clone())?,
                    )?;
                    let stack_index = area.ground.len();
                    let mut raw_items: std::borrow::Cow<'_, [Value]> = std::borrow::Cow::Borrowed(
                        row[2]
                            .as_array()
                            .context("invalid BN ground items")?
                            .as_slice(),
                    );
                    if inventory.traps_enabled {
                        for idx in 0..raw_items.len() {
                            if let Some(age) = inventory.set_trap_age(&raw_items[idx]) {
                                // CRT keeps the wait, not a running item.
                                raw_items.to_mut()[idx]["active"] = false.into();
                                area.fish_traps.push((pos, age));
                            }
                        }
                    }
                    if inventory.runs_enabled
                        && raw_items.iter().any(|it| inventory.run_age(it).is_some())
                    {
                        // CRT keeps the start of a run, not BN's marker.
                        raw_items.to_mut().retain(|it| match inventory.run_age(it) {
                            Some(age) => {
                                area.runs.push((pos, age));
                                false
                            }
                            None => true,
                        });
                    }
                    if starting {
                        for (place, it) in raw_items.iter().enumerate() {
                            if let Some(id) = it.get("id").and_then(activities::safe_ref) {
                                area.references
                                    .entry(id)
                                    .and_modify(|slot| *slot = None)
                                    .or_insert(Some(activities::Lying {
                                        pile: stack_index,
                                        place,
                                    }));
                            }
                        }
                    }
                    let tokens = bags::tokens(&raw_items, inventory);
                    let stack = raw_items
                        .iter()
                        .zip(tokens)
                        .enumerate()
                        .map(|(item_index, (it, token))| {
                            let start = inventory.carried.len();
                            let mut item =
                                inventory.in_ground_slot(0, stack_index, item_index, |inv| {
                                    inv.item(it, None, 0)
                                })?;
                            for entry in inventory.carried.drain(start..) {
                                let super::CarrierPlace::Ground { stack, path, .. } = entry.place
                                else {
                                    anyhow::bail!("unexpected profile carrier in BN ground");
                                };
                                area.carried.push(super::cages::LocalCarrier {
                                    stack,
                                    path,
                                    animal: entry.animal,
                                });
                            }
                            if token.is_some() {
                                let state = item.native.get_or_insert_with(Default::default);
                                state.dropped = token;
                            }
                            Ok(item)
                        })
                        .collect::<Result<_>>()?;
                    area.ground.push((pos, stack));
                }
            }
        }
        conditions.fields.sort_unstable_by_key(LoadedField::key);
        area.conditions = Some(conditions);
        area.extras = extras.finish()?;
        if !starting && area.chunks.is_empty() {
            return Ok(None);
        }
        area.resolve_active_tiles(tiles, inventory)?;
        area.resolve_vehicle_cables(inventory)?;
        area.validate(player, starting, terminals_enabled)?;
        if area.chunks.len() < 100 {
            inventory.warnings.insert(UNSAVED_ROCK.into());
        }
        Ok(Some(area))
    }

    fn map<'a>(&self, data: &'a Catalog, native: bool) -> Result<Map<'a>> {
        let index = |p: Point| usize::from(p.y) * usize::from(SIDE) + usize::from(p.x);
        let mut cells = vec![
            Cell {
                terrain: data.terrain("t_rock").context("missing rock terrain")?,
                furniture: None
            };
            usize::from(SIDE).pow(2)
        ];
        let mut traps = Vec::new();
        let mut radiation = crate::map::radiation::Radiation::default();
        for chunk in &self.chunks {
            let mut local = 0u16;
            for run in chunk.radiation.chunks_exact(2) {
                let stop = local
                    .checked_add(u16::try_from(run[1])?)
                    .context("invalid radiation length")?;
                if run[0] > 0 {
                    for n in local..stop {
                        radiation.set(offset(chunk.at, n % SUB, n / SUB)?, run[0]);
                    }
                }
                local = stop;
            }
            let mut i = 0;
            for (id, count) in &chunk.terrain {
                let terrain = data
                    .terrain(id)
                    .with_context(|| format!("unknown BN terrain {id}"))?;
                for _ in 0..*count {
                    cells[index(offset(chunk.at, i % SUB, i / SUB)?)].terrain = terrain;
                    i += 1;
                }
            }
            for (x, y, id) in &chunk.traps {
                let position = offset(chunk.at, *x, *y)?;
                let trap = data
                    .trap(id)
                    .with_context(|| format!("unknown BN trap {id}"))?;
                traps.push(crate::TrapPlacement {
                    position,
                    id: &trap.id,
                });
            }
            for (x, y, id) in &chunk.furniture {
                cells[index(offset(chunk.at, *x, *y)?)].furniture = Some(
                    data.furniture(id)
                        .with_context(|| format!("unknown BN furniture {id}"))?,
                );
            }
        }
        let mut map = Map::from_cells(data, SIDE, SIDE, cells);
        if native {
            map.set_elevation(i8::try_from(self.origin[2])?);
            map.native = Some(std::sync::Arc::new(crate::map::NativeFloor {
                origin: self.origin,
                saved: self
                    .chunks
                    .iter()
                    .fold(0, |mask, c| mask | 1 << (c.at.y / SUB * 10 + c.at.x / SUB)),
                connections: travel::connections(&map, false),
                sky: self
                    .chunks
                    .iter()
                    .filter_map(|c| c.sky.map(|mask| ((c.at.x / SUB, c.at.y / SUB), mask)))
                    .collect(),
                bare: self
                    .chunks
                    .iter()
                    .filter_map(|c| c.bare.map(|mask| ((c.at.x / SUB, c.at.y / SUB), mask)))
                    .collect(),
                offsets: self
                    .chunks
                    .iter()
                    .filter(|c| c.temperature != 0)
                    .map(|c| ((c.at.x / SUB, c.at.y / SUB), c.temperature))
                    .collect(),
                sites: std::sync::Arc::new(
                    self.extras
                        .as_ref()
                        .map_or_else(Vec::new, |extras| extras.sites.clone()),
                ),
            }));
        }
        map.initial_traps = traps;
        map.radiation = radiation;
        if let Some(state) = &self.conditions {
            map.set_conditions(state)?;
        }
        Ok(map)
    }
}

impl BnSave {
    pub(super) fn native_monster_records(
        &self,
    ) -> impl Iterator<Item = &super::monsters::NativeMonster> {
        self.native_areas()
            .flat_map(|a| &a.actors.states)
            .chain(
                self.caged_animals
                    .iter()
                    .flatten()
                    .map(|entry| &entry.cat.state),
            )
            .chain(self.carried_animals.iter().map(|entry| &entry.animal.state))
    }

    fn validate_dropped_ammo(&self, data: &Catalog) -> Result<()> {
        if !self.includes_death_blasts() {
            for actor in self.native_monster_records() {
                ensure!(
                    !actor.has_dropped_ammo(data)?,
                    "invalid BN monster ammunition"
                );
            }
        }
        Ok(())
    }

    /// Load connected saved neighborhoods without writing to BN.
    pub fn load_world(path: &Path, data: &Catalog) -> Result<Self> {
        Self::load_world_with_options(
            path,
            data,
            crate::parallel::Options::new(crate::parallel::PoolKind::Batch),
        )
    }

    /// Like [`Self::load_world`], with explicit parallel worker options.
    #[doc(hidden)]
    pub fn load_world_with_options(
        path: &Path,
        data: &Catalog,
        opts: crate::parallel::Options,
    ) -> Result<Self> {
        let mut source = Source::open(path)?;
        let mut text = String::new();
        std::fs::File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_string(&mut text)?;
        let (mut save, body) = Self::parse_source(&text, data, true)?;
        drop(text);
        let body = body.context("missing BN save body")?;
        // A surviving practice record can restore the player's excess XP.
        // Keep the same warning from a clipped resident independent.
        let clipped = save.warnings.take(super::progress::CAPPED_SPELL_XP);
        source.version = save.version;
        ensure!(
            body.get("current_dimension_id").map_or(true, |id| id == ""),
            "unsupported BN dimension"
        );
        save.warnings
            .retain(|w| !w.starts_with("Only the survivor is transferred."));
        if save.in_wave(crate::world::gates::B_MAP_MEMORY) {
            save.warnings.insert("Only saved areas linked by walkable borders or matching stairs and ladders are imported. World history is omitted. Power crosses overmap tiles only through saved two-way connections.".into());
        } else {
            save.warnings.insert("Only saved areas linked by walkable borders or matching stairs and ladders are imported. World history and prior trap knowledge are omitted. Power crosses overmap tiles only through saved two-way connections.".into());
        }
        let player = save
            .position
            .context("BN world import requires player.abs_pos")?;
        let mut inventory = Inventory {
            turn: save.turn,
            native_world: true,
            carriers_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ANIMAL_CARRIER_IMPORT)),
            keep_resident_gear: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::NPC_STARTING_GEAR)),
            vehicle_contents_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::B_VEHICLE_CONTENTS)),
            flight_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::V_FLIGHT)),
            active_tools_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::B_ACTIVE_TOOLS)),
            emitters_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_RUNNING_EFFECTS)),
            suits_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_POWER_ARMOR)),
            rebreathers_run: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::SM_REBREATHER)),
            tailoring_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_CLOTHING_MODS)),
            import_state: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_IMPORT_STATE)),
            runs_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_FERMENTERS_MILL)),
            bags_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::BAG_GROUPS)),
            ownership: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ITEMS_OWNERSHIP)),
            traps_enabled: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::ANIMAL_FISHING)),
            cataclysm: body["calendar_start"].as_i64().unwrap_or(0),
            data,
            warnings: &mut save.warnings,
            items: Budget::new(ImportLimit::WorldItems),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: MAX_STATE_BYTES,
            parts: Inventory::part_room(),
            owner: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::UI_LOOT_SORTING))
                .then_some(save.name.as_str()),
            shooting: save
                .wave
                .is_some_and(|wave| wave.reaches(crate::world::gates::NPC_COMBAT_SHOOTING)),
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let hordes = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::world::gates::B_OVERMAP_HORDES));
        let terminals_enabled = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::world::gates::B_TERMINALS));
        let raw = &body["player"];
        let upstairs = raw["in_vehicle"] == true && raw.get("mounted_creature").is_none();
        let left = if upstairs {
            let id = raw["id"].as_i64().and_then(|id| i32::try_from(id).ok());
            travel::leave_upper_deck(
                &mut source,
                player,
                id,
                &mut inventory,
                terminals_enabled,
                opts,
            )?
        } else {
            None
        };
        let (player, mut people) = left.unwrap_or((player, Default::default()));
        let mut area = Nearby::read_with_options(
            &mut source,
            player,
            &mut inventory,
            true,
            terminals_enabled,
            opts,
        )?
        .context("missing BN starting floor")?;
        people.seat_again(&mut area);
        people.hold_wheel(&mut area, raw["controlling_vehicle"] == true);
        // What BN never saved is drawn later from the overmap, which the import keeps.
        let mut atlas = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::world::gates::B_UNSAVED_AREAS))
            .then(Atlas::default);
        // The pilot of an aircraft lands on ground that no stair joins.
        let aloft = save
            .wave
            .is_some_and(|w| w.reaches(crate::world::gates::V_FLIGHT))
            && player[2] > 0
            && body["player"]["in_vehicle"] == true
            && area.fleet.iter().any(|car| car.motion.flying);
        let mut floors = area.connected_floors(
            &mut source,
            &mut inventory,
            terminals_enabled,
            atlas.as_mut(),
            aloft,
            opts,
        )?;
        let mut areas: Vec<_> = std::iter::once(&mut area).chain(&mut floors).collect();
        if !vehicles::sort_by_floor(&mut areas) {
            inventory
                .warnings
                .insert("A vehicle on a floor that was not imported was omitted.".into());
        }
        for (zone, current) in std::iter::once(&mut area).chain(&mut floors).enumerate() {
            for entry in current.carried.drain(..) {
                save.carried_animals.push(super::cages::Carried {
                    place: super::CarrierPlace::Ground {
                        zone,
                        stack: entry.stack,
                        path: entry.path,
                    },
                    animal: entry.animal,
                });
            }
        }
        daylight::read(&mut source, data, &mut area, &mut floors)?;
        let keep_hallucinations = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::gates::COMBAT_HALLUCINATIONS));
        let mut fluids = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::world::gates::B_FLUID_STORAGE))
            .then(fluids::Grids::default);
        save.wiring = Some(
            area.read_actors(
                &mut floors,
                &mut source,
                &body,
                save.missions.as_mut().expect("new import"),
                &mut inventory,
                hordes,
                keep_hallucinations,
                fluids.as_mut(),
                atlas.as_mut(),
                save.wave
                    .is_some_and(|w| w.reaches(crate::world::gates::NPC_DISTANT_FOLLOWERS)),
                &mut people,
            )?,
        );
        save.waiting = people.waiting;
        save.atlas = atlas.filter(|a| !a.is_empty()).map(Box::new);
        if save.atlas.is_some() {
            inventory.warnings.remove(UNSAVED_ROCK);
            inventory.warnings.insert(
                "Ground that BN never saved is drawn from the overmap when you reach it.".into(),
            );
        }
        save.fluids = fluids.and_then(|f| {
            let areas = std::iter::once(&area).chain(&floors);
            f.finish(areas, inventory.warnings)
        });
        let links = save
            .wave
            .is_some_and(|wave| wave.reaches(crate::world::gates::B_VEHICLE_LINKS));
        let mut parking = vehicles::Parking::new(&area, &floors, player, &body["player"]);
        parking.look_up(std::iter::once(&area).chain(&floors), data)?;
        let position =
            area.resolve_boarding(&mut floors, &body["player"], player, links, &mut inventory)?;
        if links {
            let corner = vehicles::bubble_corner(&body);
            for current in std::iter::once(&mut area).chain(&mut floors) {
                current.join_vehicle_links(
                    corner,
                    save.wave
                        .is_some_and(|wave| wave.reaches(crate::world::gates::VEH_CRUISE_PEDALS)),
                    &mut inventory,
                )?;
            }
        }
        let mut monsters = Budget::new(ImportLimit::Monsters);
        for current in std::iter::once(&mut area).chain(&mut floors) {
            parking.place(current, position, &mut inventory)?;
            current.place_queued_spawns(position, &mut inventory, &mut monsters)?;
            current.place_hordes(position, &mut inventory, &mut monsters)?;
        }
        save.position = Some(position);
        save.nearby = Some(area);
        save.native_records = true;
        save.native_provision = true;
        save.floors = Some(floors);
        // Join assignments after the signed positions and terrain names
        // of all imported residents and floors are available.
        let mut journal = save.missions.take().expect("new import");
        let mut warnings = std::mem::take(&mut save.warnings);
        journal.resolve(&mut source, &body, data, &save, &mut warnings)?;
        save.missions = Some(journal);
        if save.in_wave(crate::world::gates::B_MAP_MEMORY) {
            let areas = save.native_areas().collect::<Vec<_>>();
            let memory = Memory::read(&mut source, &areas, &body, data, &mut warnings)?;
            save.memory = memory;
        }
        save.settle_crops(data)?;
        save.age_queued_spawns(data)?;
        save.warnings = warnings;
        let jobs = activities::Jobs::new(&body, data, &mut save.warnings);
        jobs.read(&mut save, activities::Stage::Records);
        save.read_rider_change(&body, data);
        save.loot_zones = LootZones::beside(path, data, &mut save.warnings)?;
        if save.in_wave(crate::world::gates::B_LUA_STATE) {
            save.read_lua_mods(source.read("lua_state.json")?.as_deref())?;
        }
        if let Some(lesson) = save.native_lesson() {
            if !data
                .community_catalog()?
                .supports_lesson(data, &lesson.subject)
            {
                save.native_lesson = None;
                save.warnings
                    .insert("Unknown BN lesson subject was omitted.".into());
            }
        }
        save.validate()?;
        save.validate_carried_animals(data)?;
        save.validate_expansion(data)?;
        save.validate_dropped_ammo(data)?;
        save.validate_crops(data)?;
        let mut preview = save.build_nearby_unchecked(data, 0)?;
        jobs.read(&mut save, activities::Stage::Map(&preview));
        // A live reading may coexist with an instructor in the backlog.
        // Reconstruct the initial character only once for both activities.
        if jobs.need_survivor() || save.native_lesson().is_some_and(|l| l.expert.is_some()) {
            preview.import_bn_unchecked_already_validated(&save, &[])?;
            save.check_spell_lesson(&preview);
            jobs.read(&mut save, activities::Stage::Survivor(&preview));
        }
        if let Some(warning) = clipped.filter(|_| !save.retained_practice_xp(&body["player"])) {
            save.warnings.insert(warning);
        }
        preview.enable_vehicles(data.vehicle_catalog()?, save.calendar())?;
        // Validate the same physical custom chassis and paired clips that
        // populate_nearby will install in the campaign.
        if save
            .native_areas()
            .any(|area| area.fleet.iter().any(vehicles::Parked::custom_chassis))
        {
            preview.enable_vehicle_assembly()?;
        }
        if save.has_vehicle_cables() {
            preview.enable_vehicle_cables()?;
        }
        if save.has_tank_liquids() {
            preview.enable_tank_liquids()?;
        }
        save.populate_nearby(&mut preview)?;
        // A survivor moved out of an invalid seat must not grab a different
        // vehicle at the same offset from their new position.
        if position == player {
            save.nearby.as_mut().expect("starting floor").grab =
                vehicles::saved_grab(&preview, &body["player"]);
            if save.in_wave(crate::world::gates::FURNITURE_GRAB) {
                save.nearby.as_mut().expect("starting floor").held =
                    vehicles::held_square(preview.player(), &body["player"], "OBJECT_FURNITURE");
            }
        }
        let nodes = save.wiring.as_ref().map(|w| w.nodes.clone());
        let (entry, cable) = preview.unlinked_grids(&nodes.unwrap_or_default());
        if entry {
            save.warnings
                .insert("A grid connector without its saved vehicle was left disconnected.".into());
        }
        if cable {
            save.warnings
                .insert("A power cable beyond this BN area was left disconnected.".into());
        }
        Ok(save)
    }
    pub fn has_world(&self) -> bool {
        self.nearby.is_some()
    }
    /// The CRT map is local, but all player-facing coordinates and labels
    /// retain their source BN floor and signed map-square positions.
    pub fn world_position(&self, p: Point) -> Option<[i32; 3]> {
        let [x, y, z] = self.nearby.as_ref()?.origin;
        if p.x >= SIDE || p.y >= SIDE {
            return None;
        }
        Some([
            x.checked_add(i32::from(p.x))?,
            y.checked_add(i32::from(p.y))?,
            z,
        ])
    }
    pub fn world_terrain(&self, p: Point) -> Option<&str> {
        let area = self.nearby.as_ref()?;
        if p.x >= SIDE || p.y >= SIDE {
            return None;
        }
        area.actors
            .labels
            .get(&((p.y / 24 * 5 + p.x / 24) as u8))
            .map(String::as_str)
    }
    pub fn includes_regions(&self) -> bool {
        self.nearby.as_ref().is_some_and(|start| {
            self.native_areas()
                .any(|a| a.origin[..2] != start.origin[..2])
        })
    }
    pub fn includes_traps(&self) -> bool {
        self.nearby
            .as_ref()
            .is_some_and(|area| area.chunks.iter().any(|c| !c.traps.is_empty()))
    }
    pub fn includes_conditions(&self) -> bool {
        self.nearby
            .as_ref()
            .is_some_and(|area| area.conditions.is_some())
    }

    pub fn world_info(&self) -> Option<Value> {
        let area = self.nearby.as_ref()?;
        let mut info = json!({
            "origin":area.origin, "size":[SIDE,SIDE], "submaps":area.chunks.len(),
            "traps":area.chunks.iter().map(|c| c.traps.len()).sum::<usize>(),
            "stacks":area.ground.len(), "monsters":area.actors.monsters.len(),
            "residents":area.actors.residents.len(), "vehicles":area.fleet.len(),
            "assignments":area.actors.residents.iter().filter(|r|r.job.is_some()).count(),
            "overmap":area.actors.labels
        });
        if let Some(aboard) = &area.boarding {
            info["boarding"] = json!(aboard);
        }
        if let Some(wiring) = &self.wiring {
            info["power_nodes"] = json!(wiring.nodes.len());
            info["power_links"] = json!(wiring.links);
        }
        if let Some(journal) = &self.missions {
            info["assignments"] = json!(journal.active_count());
        }
        if let Some(initial) = &area.conditions {
            info["fields"] = json!(initial.fields.len());
            info["batteries"] = json!(initial.batteries.len());
            info["stored_kj"] = json!(initial.stored_kj());
        }
        if let Some(counts) = self.tile_vars_info() {
            info["tile_vars"] = counts;
        }
        if let Some(counts) = self.memory.info() {
            info["memory"] = counts;
        }
        if let Some(count) = self.crops_info() {
            info["crops"] = json!(count);
        }
        if let Some(count) = self.unfinished_count() {
            info["unfinished"] = json!(count);
        }
        if self.radiation().is_some() {
            let mut counts = std::collections::BTreeMap::<i32, u64>::new();
            for floor in self.native_areas() {
                let total = floor
                    .chunks
                    .iter()
                    .flat_map(|c| c.radiation.chunks_exact(2))
                    .filter(|r| r[0] > 0)
                    .map(|r| u64::from(r[1]))
                    .sum::<u64>();
                *counts.entry(floor.origin[2]).or_default() += total;
            }
            info["irradiated_squares"] = json!(counts);
        }
        if self.includes_floors() {
            info["floors"] = json!(self.floor_heights());
            if self.includes_regions() {
                info["areas"] = json!(self
                    .native_areas()
                    .map(|a| json!({"origin":a.origin,"submaps":a.chunks.len()}))
                    .collect::<Vec<_>>());
            }
        }
        Some(info)
    }
    /// A new world validates item records before installing the survivor.
    pub fn includes_native_records(&self) -> bool {
        self.native_records
    }
    /// Older campaigns leave mission supplies on the ground.
    pub fn includes_native_provision(&self) -> bool {
        self.native_provision
    }
    /// Previews and standalone imports use a deterministic workshop seed.
    pub fn build_nearby<'a>(&self, data: &'a Catalog) -> Result<World<'a>> {
        self.build_nearby_with_seed(data, 0)
    }
    /// Reconstruct the immutable starting map before applying CRT deltas.
    pub fn build_nearby_with_seed<'a>(&self, data: &'a Catalog, seed: u64) -> Result<World<'a>> {
        self.validate()?;
        self.validate_carried_animals(data)?;
        self.validate_dropped_ammo(data)?;
        self.validate_expansion(data)?;
        self.validate_crops(data)?;
        self.build_nearby_unchecked(data, seed)
    }

    fn build_nearby_unchecked<'a>(&self, data: &'a Catalog, seed: u64) -> Result<World<'a>> {
        let area = self.nearby.as_ref().context("no BN world")?;
        let at = area
            .local(self.position.context("no BN position")?)
            .context("BN player outside map")?;
        area.world(
            area.map(data, self.includes_floors())?,
            at,
            self,
            seed,
            0,
            "valley",
        )
    }
    /// Populate the confirmed terrain once survivor and campaign rules exist.
    pub fn populate_nearby(&self, world: &mut World<'_>) -> Result<()> {
        self.populate_with(world, None, &mut Default::default())
    }

    fn populate_with(
        &self,
        world: &mut World<'_>,
        drawing: Option<&generate::Drawing<'_>>,
        unsupported: &mut std::collections::BTreeSet<String>,
    ) -> Result<()> {
        self.validate()?;
        self.validate_carried_animals(world.map.catalog())?;
        self.validate_dropped_ammo(world.map.catalog())?;
        self.validate_expansion(world.map.catalog())?;
        self.validate_crops(world.map.catalog())?;
        let mut next = world.clone();
        self.populate_floors(&mut next, drawing, unsupported)?;
        next.drop_native_overflow();
        if let Some(fluids) = &self.fluids {
            next.install_native_fluids(fluids)?;
        }
        next.install_native_fluid_names(|at| self.furniture_vars(at));
        next.install_native_cooking(self.turn, |at| self.furniture_vars(at));
        self.stage_memory(&mut next)?;
        self.plant_crops(&mut next)?;
        next.tend_fuses();
        if let Some(task) = &self.body_task {
            next.bind_body_work(task)?;
        }
        if let Some(task) = &self.multi_task {
            next.bind_multi_work(task)?;
        }
        next.items.imported_targets = Default::default();
        if let Some(clock) = self.native_evolution() {
            if let Some(mode) = clock.options.rust {
                next.set_skill_rust(mode)?;
            }
            next.start_native_evolution(clock);
        }
        *world = next;
        Ok(())
    }
}

impl Nearby {
    pub(super) fn occupied_origin(&self, uid: i32, origin: Abs) -> bool {
        self.actors
            .states
            .iter()
            .any(|m| m.mission == Some((uid, origin)))
    }
}

impl Inventory<'_> {
    /// The seconds since BN set the fish trap that `raw` records, if it is one
    /// that waits in the water.
    fn set_trap_age(&self, raw: &serde_json::Value) -> Option<i64> {
        let def = self.data.item_definition(raw["typeid"].as_str()?)?;
        if raw["active"] != true || !def.use_actions.contains("FISH_TRAP") {
            return None;
        }
        let born = raw["bday"].as_i64().unwrap_or(self.cataclysm);
        Some(i64::from(self.turn).saturating_sub(born))
    }

    /// The seconds since BN started the millstone or smoking rack whose
    /// marker item `raw` is.
    fn run_age(&self, raw: &serde_json::Value) -> Option<i64> {
        matches!(
            raw["typeid"].as_str()?,
            "fake_milling_item" | "fake_smoke_plume"
        )
        .then_some(())?;
        let born = raw["bday"].as_i64().unwrap_or(self.cataclysm);
        Some(i64::from(self.turn).saturating_sub(born).max(0))
    }
}
