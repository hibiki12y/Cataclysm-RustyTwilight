//! A saved stair is usable only when its opposite exists in the same 24×24
//! overmap tile. A stair never moves the player to another horizontal area.
use super::{
    limits::{MAX_MONSTERS, MAX_RESIDENTS, MAX_VEHICLES},
    travel::name,
    BnSave, Budget, Catalog, ImportLimit, Map, Nearby, Point, World, MAX_AREAS, SIDE,
};
use crate::{
    overmap::{levels::closest, Vertical},
    vehicles::Vehicle,
    world::{gates, Monster},
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;
mod push;
pub use push::NativeStairPush;

pub(super) fn squares() -> impl Iterator<Item = Point> {
    (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
}

/// The health of a saved monster. A blob that absorbed meat heals above its
/// maximum in BN (`monattack::absorb_meat`). CRT keeps the maximum.
fn saved_health(actor: &Monster<'_>, id: &str, hp: u16) -> Result<u16> {
    ensure!(hp > 0, "invalid BN monster health: {id} has none left");
    Ok(hp.min(actor.max_hp()))
}

impl Nearby {
    pub(super) fn world<'a>(
        &self,
        map: Map<'a>,
        at: Point,
        save: &BnSave,
        seed: u64,
        zone_index: usize,
        zone_name: &str,
    ) -> Result<World<'a>> {
        let data = map.catalog();
        let above =
            zone_index > 0 && (save.in_wave(gates::VEH_DECKS) || save.in_wave(gates::V_FLIGHT));
        let mut world = if self.boarding.is_some() && self.origin[2] > 0 {
            // The seat of an aircraft.
            World::new_aboard(map, at)?
        } else if above {
            // A floor with nothing but air, or with the deck of a vehicle.
            World::above_ground(map, at)?
        } else {
            World::new(map, at)?
        };
        world.wave = save.wave;
        // Ground stacks, residents and cargo can carry the same FIT tags,
        // installed gun parts and wear as the survivor. Select the rules
        // before issuing any items, including those on parked maps.
        if save.native_records {
            world.items.native_inventory = true;
            world.items.exact_wrecks = save.includes_death_effects();
            world.enable_repair_outcomes(seed)?;
            world.enable_tailoring_adjustments()?;
            world.enable_garment_sizing()?;
            world.prepare_gun_mods()?;
            world.prepare_advanced_gun_mods()?;
            world.prepare_burst_fire()?;
            world.prepare_gun_reliability()?;
            world.prepare_gun_maintenance()?;
            world.prepare_gun_wear()?;
        }
        world.items.analysis_files = save.includes_native_followups().then(Default::default);
        // Since v0.199.0 every LIQUIDCONT square, such as a bathtub, a toilet
        // or a gas pump, keeps its loose liquid as in BN.
        let basins = save.includes_native_companion_actions();
        let starting = save
            .nearby
            .as_ref()
            .is_some_and(|s| s.origin == self.origin);
        let item_target = save
            .item_task
            .as_ref()
            .filter(|_| starting)
            .and_then(super::ItemTask::lying);
        let body_target = save
            .body_task
            .as_ref()
            .filter(|_| starting)
            .map(super::BodyTask::lying);
        for (pile, (pos, items)) in self.ground.iter().enumerate() {
            let targets = save.ground_carrier_targets(zone_index, pile);
            let need_item = item_target.filter(|at| at.pile == pile);
            let need_body = body_target.filter(|at| at.pile == pile);
            if need_item.is_some() || need_body.is_some() {
                for (place, gear) in items.iter().enumerate() {
                    let item_targets = targets
                        .iter()
                        .filter(|(path, _)| path.first() == Some(&place))
                        .map(|(path, &idx)| {
                            let mut sub = Vec::with_capacity(path.len());
                            sub.push(0);
                            sub.extend_from_slice(&path[1..]);
                            (sub, idx)
                        })
                        .collect();
                    let placed = world.place_bn_ground_indexed(
                        *pos,
                        std::slice::from_ref(gear),
                        basins,
                        zone_name,
                        item_targets,
                    )?;
                    if let Some(&id) = placed.first() {
                        if need_item.is_some_and(|at| at.place == place) {
                            world.items.imported_targets.item = Some(id);
                        }
                        if need_body.is_some_and(|at| at.place == place) {
                            world.items.imported_targets.body = Some(id);
                        }
                    }
                }
            } else {
                world.place_bn_ground_indexed(*pos, items, basins, zone_name, targets)?;
            }
        }
        for (i, (pos, id, hp)) in self.actors.monsters.iter().enumerate() {
            let ridden = self
                .actors
                .states
                .get(i)
                .and_then(|m| m.pet)
                .is_some_and(|pet| pet.rider);
            let state = self.actors.states.get(i);
            let clocks = save.in_wave(gates::B_MONSTER_CLOCKS);
            if save.in_wave(gates::COMBAT_HALLUCINATIONS) && state.is_some_and(|s| s.hallucination)
            {
                let index = world.spawn_hallucination(id, *pos)?;
                let actor = &mut world.zombies[index];
                actor.hp = saved_health(actor, id, *hp)?;
                continue;
            }
            let wave = save.wave();
            let apply = |actor: &mut Monster<'a>| {
                if let Some(state) = state {
                    state.apply(actor, data, clocks, wave)?;
                    if *hp > actor.max_hp() {
                        if let Some(maximum) = state.fragment_health(actor) {
                            actor.stats.hp = maximum;
                        }
                    }
                }
                Ok(())
            };
            let index = if save.in_wave(gates::COMBAT_MONSTER_GAIT) {
                world.spawn_saved_monster(*pos, id, ridden, apply)?
            } else {
                let index = world.spawn_native_monster(*pos, id, ridden)?;
                apply(&mut world.zombies[index])?;
                index
            };
            let actor = &mut world.zombies[index];
            actor.hp = saved_health(actor, id, *hp)?;
        }
        // Corrupt cargo must fail at import time, not make a creature
        // impossible to kill when the first actual drop is attempted.
        // The materials of an unfinished construction are placed only when
        // somebody takes it down.
        let sites = world.map.native.as_ref().map(|floor| floor.sites.clone());
        let sites = sites.as_deref().map_or(&[][..], Vec::as_slice);
        if self.actors.states.iter().any(|row| !row.items.is_empty()) || !sites.is_empty() {
            let mut probe = world.navigation_copy();
            for row in &self.actors.states {
                probe.place_bn_stack(row.position, &row.items)?;
            }
            for (position, site) in sites {
                probe.place_bn_stack(*position, &site.parts)?;
            }
        }
        Ok(world)
    }
    fn parked<'a>(
        &self,
        data: &'a Catalog,
        vehicles: &[Vehicle],
        save: &BnSave,
        zone_index: usize,
        zone_name: &str,
    ) -> Result<World<'a>> {
        let map = self.map(data, true)?;
        // Parked maps keep a last-player tile for the normal snapshot
        // validator. It never determines a later stair landing.
        let mut occupied: HashSet<_> = self
            .actors
            .residents
            .iter()
            .map(|r| r.position)
            .chain(self.actors.monsters.iter().map(|m| m.0))
            .collect();
        for car in vehicles {
            for part in &car.parts {
                occupied.insert(car.position(part.offset).context("invalid BN mount")?);
            }
        }
        let at = squares()
            .find(|p| !occupied.contains(p) && map.standing_cost(*p).is_some())
            .or_else(|| {
                // Below an aircraft there can be nothing but air.
                let sky = save.in_wave(gates::V_FLIGHT) && self.origin[2] > 0;
                let open = |p: &Point| map.at(*p).is_some_and(|c| c.move_cost().is_some());
                squares()
                    .find(|p| sky && !occupied.contains(p) && open(p))
                    .or_else(|| save.in_wave(gates::VEH_DECKS).then(|| air(&map)).flatten())
            })
            .context("no unoccupied tile on BN floor")?;
        // Only the global workshop survives zone registration. No repair
        // attempt runs while a parked map's initial items are materialized.
        self.world(map, at, save, 0, zone_index, zone_name)
    }
}
/// A square of open air, where only the deck of a vehicle holds somebody.
pub(super) fn air(map: &Map<'_>) -> Option<Point> {
    squares().find(|&p| {
        map.resident(p)
            .is_some_and(|cell| cell.terrain.has_flag("NO_FLOOR"))
    })
}
impl BnSave {
    pub fn includes_floors(&self) -> bool {
        self.floors.is_some()
    }
    pub(in crate::world::bn_save) fn native_areas(&self) -> impl Iterator<Item = &Nearby> {
        self.nearby.iter().chain(self.floors.iter().flatten())
    }
    pub(in crate::world) fn absent_residents(
        &self,
    ) -> impl Iterator<Item = &super::absent::Absent> + '_ {
        self.nearby.iter().flat_map(|a| a.actors.absent.iter())
    }
    pub fn floor_heights(&self) -> Vec<i32> {
        let mut result = self.native_areas().map(|f| f.origin[2]).collect::<Vec<_>>();
        result.sort_unstable();
        result.dedup();
        result
    }
    pub(in crate::world::bn_save) fn validate_floor_set(&self) -> Result<()> {
        if let Some(floors) = &self.floors {
            ensure!(
                self.nearby
                    .as_ref()
                    .is_some_and(|start| floors.iter().all(|a| a.origin != start.origin))
                    && floors.len() < MAX_AREAS
                    && floors.windows(2).all(|p| p[0].origin < p[1].origin),
                "invalid native floors"
            );
            let zs = self.floor_heights();
            // BN does not save the plain air between an aircraft and the ground.
            let top = self.nearby.as_ref().map_or(0, |start| start.origin[2]);
            let air = |low: i32, high: i32| {
                self.in_wave(gates::V_FLIGHT) && low >= 0 && low < high && high <= top
            };
            ensure!(
                zs.windows(2)
                    .all(|p| p[0].checked_add(1) == Some(p[1]) || air(p[0], p[1])),
                "missing or duplicate BN floor"
            );
        }
        let mut residents = HashSet::new();
        let (mut vehicles, mut monsters) = (0, 0);
        for (i, area) in self.native_areas().enumerate() {
            area.validate(
                self.position.context("missing BN world location")?,
                i == 0,
                self.wave
                    .is_some_and(|w| w.reaches(crate::world::gates::B_TERMINALS)),
            )?;
            ensure!(
                !self.includes_floors() || area.conditions.is_some(),
                "missing BN floor conditions"
            );
            ensure!(
                self.includes_floors() || area.chunks.iter().all(|c| c.temperature == 0),
                "unexpected BN submap temperature"
            );
            ensure!(
                self.radiation().is_some() || area.chunks.iter().all(|c| c.radiation.is_empty()),
                "unexpected BN map radiation"
            );
            let actors = &area.actors;
            ensure!(
                if self.includes_actors() {
                    actors.states.len() == actors.monsters.len()
                        && actors
                            .states
                            .iter()
                            .zip(&actors.monsters)
                            .all(|(row, (p, id, _))| {
                                (self.includes_native_horde()
                                    || (row.name.is_none() && row.spawn_center.is_none()))
                                    && row.valid(*p, id, self.includes_imported_effects())
                                    && (row.conditions.is_none()
                                        || self.in_wave(crate::world::gates::COMBAT_CONDITIONS))
                                    && row.evolution.is_some() == self.includes_native_evolution()
                                    && row.evolution.map_or(true, |clock| clock.valid(self.turn))
                                    && row.pet.map_or(true, |pet| {
                                        self.base_height.is_some()
                                            && pet.rider
                                                == (i == 0
                                                    && self
                                                        .position
                                                        .and_then(|player| area.local(player))
                                                        == Some(*p))
                                    })
                            })
                } else {
                    actors.states.is_empty()
                },
                "invalid BN monster state"
            );
            if let Some(record) = &area.boarding {
                ensure!(
                    i == 0 && self.includes_floors(),
                    "unexpected BN vehicle occupants"
                );
                record.validate(
                    area,
                    self.position.context("missing driver position")?,
                    self.wave(),
                )?;
            }
            if let Some(grab) = area.grab {
                ensure!(
                    i == 0
                        && self.in_wave(gates::VEH_SHOVE)
                        && area.boarding.is_none()
                        && (1..=area.fleet.len()).contains(&(grab.vehicle as usize)),
                    crate::world::SaveFault::VehicleGrab
                );
            }
            ensure!(
                area.held.is_none() || i == 0 && self.in_wave(gates::FURNITURE_GRAB),
                "unexpected BN furniture grab"
            );
            for car in area.fleet.iter().flat_map(|car| car.all_decks()) {
                car.validate_tanks(self.turn, self.in_wave(crate::world::gates::B_TAINTED_FOOD))?;
                ensure!(
                    self.includes_actors() || car.identity.is_none(),
                    "unexpected BN ownership"
                );
            }
            for resident in &area.actors.residents {
                ensure!(
                    resident.state.is_some() == self.includes_actors()
                        && (!self.includes_missions() || resident.job.is_none()),
                    "invalid BN resident revision"
                );
                if let Some(s) = &resident.state {
                    s.validate()?;
                }
                ensure!(
                    residents.insert(resident.id) && (i == 0 || !resident.follows),
                    "duplicate or invalid BN resident"
                );
            }
            ensure!(
                i == 0 || area.actors.absent.is_empty(),
                "unexpected absent BN residents on secondary floor"
            );
            for entry in &area.actors.absent {
                let resident = &entry.resident;
                ensure!(
                    resident.state.is_some() == self.includes_actors()
                        && (!self.includes_missions() || resident.job.is_none()),
                    "invalid absent BN resident revision"
                );
                if let Some(s) = &resident.state {
                    s.validate()?;
                }
                ensure!(
                    residents.insert(resident.id),
                    "duplicate absent BN resident"
                );
            }
            vehicles += area
                .fleet
                .iter()
                .map(|car| car.all_decks().count())
                .sum::<usize>();
            monsters += area.actors.monsters.len();
            for (count, max, limit) in [
                (vehicles, MAX_VEHICLES, ImportLimit::Vehicles),
                (monsters, MAX_MONSTERS, ImportLimit::Monsters),
                (residents.len(), MAX_RESIDENTS, ImportLimit::Residents),
            ] {
                if count > max {
                    return Err(Budget::of(limit, max).exceeded().into());
                }
            }
        }
        Ok(())
    }
    pub fn terrain_on_floor(&self, p: Point, z: i8) -> Option<&str> {
        if !self.includes_floors() {
            return self.world_terrain(p);
        }
        if p.x >= SIDE || p.y >= SIDE {
            return None;
        }
        let [x, y, _] = self.nearby.as_ref()?.origin;
        self.terrain_at(p, [x, y, i32::from(z)])
    }
    /// A local square and elevation alone cannot identify a neighboring BN area.
    pub fn terrain_on_map(&self, p: Point, map: &Map<'_>) -> Option<&str> {
        if !self.includes_floors() {
            return self.world_terrain(p);
        }
        map.at(p)?;
        self.terrain_at(p, map.native.as_ref()?.origin)
    }
    fn terrain_at(&self, p: Point, origin: [i32; 3]) -> Option<&str> {
        self.native_areas()
            .find(|a| a.origin == origin)?
            .actors
            .labels
            .get(&((p.y / 24 * 5 + p.x / 24) as u8))
            .map(String::as_str)
    }
    /// With `drawing`, the ground that BN never saved is drawn on the parked floors.
    pub(super) fn populate_floors(
        &self,
        w: &mut World<'_>,
        drawing: Option<&super::generate::Drawing<'_>>,
        unsupported: &mut std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let start = self.nearby.as_ref().context("no BN world")?;
        ensure!(
            w.elapsed_moves() == 0
                && w.zones.parked.is_empty()
                && w.active_zone() == "valley"
                && (!self.includes_floors()
                    || w.map
                        .native
                        .as_ref()
                        .is_some_and(|f| f.origin == start.origin)),
            "unexpected initial BN floor"
        );
        let rows = self
            .native_areas()
            .flat_map(|area| area.actors.residents.iter().cloned())
            .chain(self.absent_residents().map(|a| a.resident.clone()))
            .collect::<Vec<_>>();
        w.enable_bn_residents(&rows, self.missions.as_ref(), self)?;
        let mut fleet = vec![];
        let mut coolers = vec![];
        let mut links = vec![];
        for (idx, area) in self.native_areas().enumerate() {
            let id = name(area.origin, start.origin);
            let begin = fleet.len();
            for record in &area.fleet {
                let mut vehicle =
                    record.materialize(w, fleet.len() as u32 + 1, record.stored_j() > 0)?;
                vehicle.zone = id.clone();
                fleet.push(vehicle);
            }
            coolers.extend(area.materialize_cables(w, &mut fleet[begin..])?);
            links.extend(area.fleet.iter().map(|car| (begin, car.links.clone())));
            if idx == 0 {
                if let Some(drawing) = drawing {
                    unsupported.extend(drawing.fill(w, area)?);
                    w.settle_found_start()?;
                    w.refresh_drawn_environment();
                    w.refresh_drawn_settlement();
                    w.refresh_senses();
                }
            } else {
                let mut other = area.parked(w.map.catalog(), &fleet[begin..], self, idx, &id)?;
                if let Some(drawing) = drawing {
                    unsupported.extend(drawing.fill(&mut other, area)?);
                }
                // No arrival square is specified. Importing the zone neither
                // discovers a staircase nor creates a monster pursuit.
                w.change_zone(&id, Some(other), None)?;
                w.resume_fish_traps(&area.fish_traps);
                w.resume_runs(&area.runs);
                w.check_new_objects(w.items.last_id)?;
                w.place_bn_residents(&area.actors.residents, self.missions.as_ref())?;
                w.check_new_objects(w.items.last_id)?;
                w.populate_residents(Some(&[]), 0)?;
            }
        }
        if w.active_zone() != "valley" {
            w.change_zone("valley", None, None)?;
        }
        w.resume_fish_traps(&start.fish_traps);
        w.resume_runs(&start.runs);
        w.place_bn_residents(&start.actors.residents, self.missions.as_ref())?;
        w.register_absent_residents(&start.actors.absent, self.missions.as_ref())?;
        if drawing.is_some() {
            let zones: Vec<(String, [i32; 3], bool)> = self
                .native_areas()
                .enumerate()
                .map(|(idx, area)| (name(area.origin, start.origin), area.origin, idx == 0))
                .collect();
            w.place_distant_on_import(&zones)?;
        }
        // Vehicles keep the numbers of the save. Their upper decks follow.
        let cars = self.native_areas().flat_map(|area| &area.fleet);
        for (i, car) in cars.enumerate().filter(|(_, car)| car.has_decks()) {
            let next = fleet.len() as u32 + 1;
            let decks = car.raise(w, &mut fleet[i], next)?;
            links.extend(car.deck_links().map(|own| (0, own)));
            fleet.extend(decks);
        }
        let mut boarding = start.boarding.clone();
        let moved = w.link_bn_vehicles(&mut fleet, &links)?;
        if let Some(seats) = &mut boarding {
            seats.renumber(&moved);
        }
        let autopilots: Vec<_> = links
            .iter()
            .zip(&fleet)
            .filter_map(|((_, r), v)| Some((v.id, r.engine_on, r.autopilot?)))
            .collect();
        w.import_bn_fleet(fleet, boarding.as_ref())?;
        if let Some(grab) = start.grab {
            w.grab_vehicle(grab.vehicle, grab.part)?;
        }
        if let Some(at) = start.held {
            w.import_furniture_grab(at);
        }
        w.import_bn_autopilots(&autopilots)?;
        w.import_grid_entries();
        let cooled = !coolers.is_empty();
        w.switch_on_grid_coolers(coolers);
        if let Some(wiring) = &self.wiring {
            // Forest halves the wind of a turbine.
            let forest = self
                .native_areas()
                .flat_map(|area| {
                    let [x, y, z] = area.origin;
                    area.actors
                        .labels
                        .iter()
                        .filter(|(_, id)| matches!(id.as_str(), "forest" | "forest_water"))
                        .map(move |(&i, _)| {
                            [
                                x.div_euclid(24) + i32::from(i % 5),
                                y.div_euclid(24) + i32::from(i / 5),
                                z,
                            ]
                        })
                })
                .collect();
            w.enable_native_networks(wiring, forest)?;
        }
        if cooled {
            w.reconcile_vehicle_power();
        }
        if self.includes_floors() {
            w.validate_native_floors()?;
        }
        w.check_new_objects(w.items.last_id)?;
        Ok(())
    }
}
struct Landing {
    id: String,
    at: Point,
    aside: Option<(usize, Point)>,
    lifts_cover: bool,
}

impl<'a> World<'a> {
    /// Regenerate the immutable source of a preloaded zone. All live item
    /// instances, weather, residents and vehicles are checked separately.
    pub(in crate::world) fn native_source(&self, id: &str) -> Result<Self> {
        if id == self.initial_zone_id() {
            let mut start = self.clone();
            if !self.zones.initial_losses.is_empty() {
                start
                    .zombies
                    .extend(self.zones.initial_losses.iter().cloned());
                start.zombies.sort_by_key(|m| m.spawn_index);
            }
            start.zones = Default::default();
            return Ok(start);
        }
        let z = self.zones.parked.get(id).context("unknown native floor")?;
        let mut initial = Self::above_ground(z.map.clone(), z.player)?;
        initial.zombies = z.monsters.clone();
        initial.unplaced_monsters = z.unplaced;
        initial.charger = z.charger;
        Ok(initial)
    }
    fn legacy_house_above(&self, [x, y, z]: [i32; 3], p: Point) -> bool {
        let omt = [
            (x + i32::from(p.x)).div_euclid(24),
            (y + i32::from(p.y)).div_euclid(24),
            z,
        ];
        let Some(id) = self.scenario_terrain(omt) else {
            return false;
        };
        let base = ["_north", "_east", "_south", "_west"]
            .into_iter()
            .find_map(|s| id.strip_suffix(s))
            .unwrap_or(id);
        matches!(base, "house_31" | "house_32")
    }

    fn legacy_surface_landing(&self, id: &str, zone_map: &Map<'_>, p: Point) -> bool {
        let Some(c) = zone_map.at(p) else {
            return false;
        };
        c.move_cost().is_some()
            && !["DEEP_WATER", "NO_FLOOR", "LAVA", "GOES_UP", "GOES_DOWN"]
                .iter()
                .any(|f| crate::world::items::has_flag(c, f))
            && self.vehicle_in_zone(id, p).is_none()
            && (!self.is_riding() || self.can_ride_on(c))
    }

    fn closest_legacy_landing(
        &self,
        id: &str,
        origin_abs: [i32; 3],
        zone: &Map<'_>,
    ) -> Option<Point> {
        let origin = self.player;
        let [ox, oy, oz] = origin_abs;
        let target_omt = [
            (ox + i32::from(origin.x)).div_euclid(24),
            (oy + i32::from(origin.y)).div_euclid(24),
            oz,
        ];
        let open = |p: Point| {
            let p_omt = [
                (ox + i32::from(p.x)).div_euclid(24),
                (oy + i32::from(p.y)).div_euclid(24),
                oz,
            ];
            p_omt == target_omt
                && self.legacy_surface_landing(id, zone, p)
                && self.npc_in_zone(id, p).is_none()
                && self
                    .zones
                    .parked
                    .get(id)
                    .is_some_and(|z| !z.monsters.iter().any(|m| m.position == p))
        };
        if open(origin) {
            return Some(origin);
        }
        let start = crate::overmap::Overmap::sector_of(origin);
        let x0 = start.x * crate::overmap::SECTOR_SIZE;
        let y0 = start.y * crate::overmap::SECTOR_SIZE;
        let mut best = None;
        let mut distance = u16::MAX;
        for y in y0..y0
            .saturating_add(crate::overmap::SECTOR_SIZE)
            .min(zone.height())
        {
            for x in x0..x0
                .saturating_add(crate::overmap::SECTOR_SIZE)
                .min(zone.width())
            {
                let p = Point { x, y };
                if !open(p) {
                    continue;
                }
                let dx = x.abs_diff(origin.x);
                let dy = y.abs_diff(origin.y);
                let d = match self.distance {
                    crate::Distance::Circular => {
                        f64::from(dx * dx + dy * dy + 1).sqrt().round() as u16
                    }
                    crate::Distance::Square => dx.max(dy).max(1),
                };
                if d <= distance {
                    distance = d;
                    best = Some(p);
                }
            }
        }
        best
    }

    fn native_passage(&self, dir: Vertical) -> Option<(String, Point)> {
        let (id, at, lifts_cover) = self.native_passage_plan(dir)?;
        if lifts_cover && self.is_riding() {
            return None;
        }
        Some((id, at))
    }

    /// Whether the swimmer can attempt to swim straight up from a `WATER_CUBE`
    /// tile, matching BN `game::vertical_move` (`src/game.cpp:14858-14902`).
    pub(crate) fn can_swim_up_from(&self, dir: Vertical, cell: crate::Cell<'_>) -> bool {
        dir == Vertical::Up
            && self.map().native.is_some()
            && self.in_wave(gates::W_SWIM_UP_WATER_CUBE)
            && (crate::world::items::has_flag(cell, "WATER_CUBE") || self.is_submerged_bed(cell))
            && cell.move_cost().is_some()
    }

    /// Whether the player is currently on a `WATER_CUBE` square eligible to swim up
    /// (excluding `t_stairs_up_underwater`, which takes priority as a staircase).
    pub fn in_water_cube_ascend(&self) -> bool {
        self.map.at(self.player).is_some_and(|c| {
            self.can_swim_up_from(Vertical::Up, c) && c.terrain.id != "t_stairs_up_underwater"
        })
    }

    /// Whether a `BOARDABLE` vehicle occupies the tile directly above the swimmer.
    pub fn swim_up_boat_above(&self) -> bool {
        if !self.in_water_cube_ascend() {
            return false;
        }
        let Some(start) = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .map(|f| f.origin)
        else {
            return false;
        };
        let Some([x, y, _]) = self.map.native.as_ref().map(|f| f.origin) else {
            return false;
        };
        let Some(z) = self.level_coord().and_then(|c| c.neighbor(Vertical::Up)) else {
            return false;
        };
        let id = self.native_zone_name([x, y, i32::from(z.z)], start);
        self.vehicle_in_zone_has_flag(&id, self.player, "BOARDABLE")
    }

    fn native_passage_plan(&self, dir: Vertical) -> Option<(String, Point, bool)> {
        self.map.native.as_ref()?;
        if self.is_riding()
            && (!self.native_mount_stairs_enabled()
                || self.mount_stair_block(dir).is_some()
                || self.mount_webbed() > 0)
            || !self.can_start_vertical(dir)
            || self.webbed() > 0
            || self.grabbed()
            || self.mutation_powered("SHELL2")
        {
            return None;
        }
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let [x, y, _] = self.map.native.as_ref()?.origin;
        let z = self.level_coord()?.neighbor(dir)?.z;
        let dest_origin = [x, y, i32::from(z)];
        let id = self.native_zone_name(dest_origin, start);
        let zone = self.zones.parked.get(&id)?;
        let (at, lifts_cover) = if self
            .map
            .at(self.player)
            .is_some_and(|c| self.can_swim_up_from(dir, c))
        {
            if let Some(at) = self
                .map
                .at(self.player)
                .filter(|c| c.terrain.id == "t_stairs_up_underwater")
                .and_then(|_| closest(&zone.map, self.player, dir.opposite(), self.distance))
            {
                (at, false)
            } else {
                let above = zone.map.at(self.player)?;
                let watery = crate::world::items::has_flag(above, "WATER_CUBE")
                    || crate::world::items::has_flag(above, "DEEP_WATER");
                if !watery || above.move_cost().is_none() {
                    return None;
                }
                (self.player, false)
            }
        } else if let Some(at) = closest(&zone.map, self.player, dir.opposite(), self.distance) {
            (at, false)
        } else if dir == Vertical::Up
            && self.in_wave(gates::W_NATIVE_MANHOLE_LADDER)
            && self
                .map
                .at(self.player)
                .is_some_and(|c| c.terrain.id == "t_ladder_up")
            && zone
                .map
                .at(self.player)
                .is_some_and(|c| c.terrain.id == "t_manhole_cover")
        {
            (self.player, true)
        } else if dir == Vertical::Up
            && z == 0
            && self.in_wave(gates::W_NATIVE_LEGACY_BASEMENT)
            && self.legacy_house_above(dest_origin, self.player)
        {
            (
                self.closest_legacy_landing(&id, dest_origin, &zone.map)?,
                false,
            )
        } else {
            return None;
        };
        if self.vehicle_in_zone(&id, at).is_some()
            || self.is_riding() && !self.can_ride_on(zone.map.at(at)?)
        {
            return None;
        }
        Some((id, at, lifts_cover))
    }
    fn native_landing(&self, dir: Vertical) -> Option<Landing> {
        let (id, at, lifts_cover) = self.native_passage_plan(dir)?;
        let zone = self.zones.parked.get(&id)?;
        if self.npc_in_zone(&id, at).is_some() {
            return None;
        }
        let aside = if let Some(index) = zone.monsters.iter().position(|m| m.position == at) {
            // game::vertical_move lets a friendly occupant step aside.
            // Keep one actor per square if the entire landing is sealed.
            let animal = &zone.monsters[index];
            self.native_animal_following(animal)?;
            let dest = self.stair_neighbors(&id, at).next()?;
            Some((index, dest))
        } else {
            None
        };
        Some(Landing {
            id,
            at,
            aside,
            lifts_cover,
        })
    }
    fn stair_neighbors<'s>(&'s self, id: &'s str, at: Point) -> impl Iterator<Item = Point> + 's {
        let zone = &self.zones.parked[id];
        (at.y.saturating_sub(1)..=at.y.saturating_add(1))
            .flat_map(move |y| {
                (at.x.saturating_sub(1)..=at.x.saturating_add(1)).map(move |x| Point { x, y })
            })
            .filter(move |&q| {
                q != at
                    && zone.map.standing_cost(q).is_some()
                    && self.npc_in_zone(id, q).is_none()
                    && self.vehicle_in_zone(id, q).is_none()
                    && !zone.monsters.iter().any(|m| m.position == q)
            })
    }
    pub fn can_travel_native(&self, dir: Vertical) -> bool {
        self.native_landing(dir).is_some() || self.native_stair_bypass(dir).is_some()
    }
    pub fn travel_native(&mut self, dir: Vertical) -> Result<()> {
        let Some(Landing {
            id,
            at,
            aside,
            lifts_cover,
        }) = self.native_landing(dir)
        else {
            return self.pass_stair_blocker(dir, None);
        };
        let mut next = self.clone();
        if dir == Vertical::Up
            && next.in_water_cube_ascend()
            && next.mobility_enabled()
            && next.oxygen().is_none()
        {
            next.enter_water();
        }
        if let Some((index, dest)) = aside {
            let floor = next.zones.parked.get_mut(&id).expect("validated landing");
            std::sync::Arc::make_mut(floor).monsters[index].position = dest;
        }
        if self.is_riding() {
            // game::vertical_move spends no moves on an animal. The
            // landing can still trigger a trap or entangle the mount.
            next.transfer_mount(&id, None, at)?;
            if lifts_cover {
                next.push_off_manhole_cover(at)?;
            }
            next.advance_travel(0)?;
        } else {
            let cost = self.elapsed_cost(MOVES_PER_TURN);
            next.enter_zone_at(&id, None, at)?;
            if lifts_cover {
                next.push_off_manhole_cover(at)?;
            }
            next.advance_time(cost)?;
            next.follow_trail();
        }
        *self = next;
        Ok(())
    }

    /// BN `find_or_make_stairs`: when no paired stair exists in the same OMT,
    /// allow confirming one-way travel onto a walkable, unoccupied square at
    /// the same `(x, y)` on the destination level (`#477`).
    fn unpaired_stair_plan(&self, dir: Vertical) -> Option<(String, Point)> {
        if !self.in_wave(gates::W_UNPAIRED_STAIR_ONE_WAY)
            || self.map.native.is_none()
            || self.is_riding()
            || !self.can_start_vertical(dir)
            || self.webbed() > 0
            || self.grabbed()
            || self.mutation_powered("SHELL2")
            || self.in_water_cube_ascend()
            || self.native_passage_plan(dir).is_some()
        {
            return None;
        }
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let [x, y, _] = self.map.native.as_ref()?.origin;
        let z = self.level_coord()?.neighbor(dir)?.z;
        let dest_origin = [x, y, i32::from(z)];
        let id = self.native_zone_name(dest_origin, start);
        let zone = self.zones.parked.get(&id)?;
        let at = self.player;
        let cell = zone.map.at(at)?;
        if zone.map.standing_cost(at).is_none()
            || ["NO_FLOOR", "LAVA", "DEEP_WATER", "WATER_CUBE"]
                .iter()
                .any(|f| crate::world::items::has_flag(cell, f))
            || self.vehicle_in_zone(&id, at).is_some()
            || self.npc_in_zone(&id, at).is_some()
            || zone.monsters.iter().any(|m| m.position == at)
        {
            return None;
        }
        Some((id, at))
    }

    /// Absolute destination coordinates for an unpaired one-way stair or ladder
    /// crossing that needs confirmation (`#477`).
    pub fn native_one_way_stair(&self, dir: Vertical) -> Option<[i32; 3]> {
        let (id, at) = self.unpaired_stair_plan(dir)?;
        self.zones.parked.get(&id)?.map.absolute_position(at)
    }

    /// Whether an unvisited destination floor may be drawn before checking for
    /// an unpaired one-way stair or ladder landing (`#477`).
    pub fn can_prepare_one_way_stair(&self, dir: Vertical) -> bool {
        self.in_wave(gates::W_UNPAIRED_STAIR_ONE_WAY)
            && !self.is_riding()
            && self.can_draw_native_floor(dir)
    }

    /// Execute a confirmed unpaired one-way stair or ladder crossing (`#477`).
    /// Rechecks the exact destination coordinates and leaves the world unchanged
    /// if anything changed since the prompt.
    pub fn confirm_native_one_way_stair(
        &mut self,
        dir: Vertical,
        expected: [i32; 3],
    ) -> Result<()> {
        let (id, at) = self
            .unpaired_stair_plan(dir)
            .context("no accessible one-way landing")?;
        let current = self
            .zones
            .parked
            .get(&id)
            .and_then(|z| z.map.absolute_position(at));
        ensure!(current == Some(expected), "stair crossing changed");
        let mut next = self.clone();
        let cost = self.elapsed_cost(MOVES_PER_TURN);
        next.enter_zone_at(&id, None, at)?;
        next.advance_time(cost)?;
        next.follow_trail();
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, map::NativeFloor, overmap::ScenarioStart, Cell, MapLibrary,
        Survivor, Wave,
    };

    fn scenario_basement(seed: u64, wave: Wave) -> Result<(World<'static>, &'static MapLibrary)> {
        let (data, maps) = checkout();
        let characters = data.character_catalog()?;
        let start = ScenarioStart {
            seed,
            location: characters.start_location("sloc_basement_game").unwrap(),
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave,
        };
        let (mut world, _) = World::new_scenario(data, maps, start)?;
        world.clear_starting_monsters(world.player())?;
        Ok((world, maps))
    }

    fn find_up_stair(world: &World<'_>) -> Point {
        let here = world.player();
        squares()
            .filter(|&p| world.map.at(p).is_some_and(|c| Vertical::Up.available(c)))
            .min_by_key(|p| p.x.abs_diff(here.x) + p.y.abs_diff(here.y))
            .expect("basement up stair")
    }

    /// Reproduces #433: `sloc_basement_game` starts below `house_31`/`house_32`
    /// with no surface down-stair. Current wave allows safe one-way ascent to
    /// the house above (and reload), while pre-gate waves keep refusing ascent.
    #[test]
    fn legacy_game_room_basement_ascends_one_way_in_current_wave() -> Result<()> {
        for seed in [77_u64, 42, 104, 301, 35] {
            let (mut w, maps) = scenario_basement(seed, Wave::CURRENT)?;
            w.player = find_up_stair(&w);
            w.draw_native_floor(maps, Vertical::Up)?;
            assert!(
                w.can_travel_native(Vertical::Up),
                "seed {seed} should ascend from game room basement"
            );
            w.travel_native(Vertical::Up)?;
            assert_eq!(w.elevation(), 0, "seed {seed}");
            let landing = w.map.at(w.player()).expect("landing cell");
            assert!(landing.move_cost().is_some(), "seed {seed} walkable");
            assert!(
                !w.can_travel_native(Vertical::Down),
                "seed {seed} house_31/32 remains ascent-only"
            );
            let snap = w.snapshot()?;
            let (mut fresh, fresh_maps) = scenario_basement(seed, Wave::CURRENT)?;
            fresh.redraw_native_areas(&snap, fresh_maps)?;
            let base = fresh.clone();
            fresh.restore_snapshot(&snap, |id| {
                if id == "valley" {
                    Ok(base.clone())
                } else {
                    base.native_source(id)
                }
            })?;
            assert_eq!((fresh.elevation(), fresh.player()), (0, w.player()));
        }

        // Pre-gate wave keeps the previous refusal intact.
        let (mut old, maps) = scenario_basement(77, Wave::of_release("0.245.0").unwrap())?;
        old.player = find_up_stair(&old);
        old.draw_native_floor(maps, Vertical::Up)?;
        assert!(!old.can_travel_native(Vertical::Up));
        assert!(old.travel_native(Vertical::Up).is_err());
        Ok(())
    }

    fn ladder_under_cover(top: &str, bottom: &str, wave: Wave) -> Result<World<'static>> {
        let data = crate::catalog::checkout::data();
        let make_map = |z: i32, tile: &str| {
            let mut cells = vec![
                Cell {
                    terrain: data.terrain("t_floor").unwrap(),
                    furniture: None,
                };
                usize::from(SIDE) * usize::from(SIDE)
            ];
            let p = Point { x: 60, y: 60 };
            cells[usize::from(p.y) * usize::from(SIDE) + usize::from(p.x)].terrain =
                data.terrain(tile).unwrap();
            let mut map = Map::from_cells(data, SIDE, SIDE, cells);
            map.set_elevation(z as i8);
            let mut connections = [0_u128; 6];
            let bit = 1_u128 << (60 / 24 * 5 + 60 / 24);
            if z < 0 {
                connections[1] = bit;
            } else {
                connections[0] = bit;
            }
            map.native = Some(std::sync::Arc::new(NativeFloor {
                origin: [0, 0, z],
                saved: (1_u128 << 100) - 1,
                connections,
                offsets: Default::default(),
                sky: Default::default(),
                bare: Default::default(),
                sites: Default::default(),
            }));
            map
        };
        let at = Point { x: 60, y: 60 };
        let mut lower = World::new(make_map(-1, bottom), at)?;
        lower.enable_wave(wave)?;
        lower.enable_settlement(crate::Calendar::default())?;
        let upper = World::above_ground(make_map(0, top), at)?;
        lower.change_zone("bn/0", Some(upper), None)?;
        lower.change_zone("valley", None, None)?;
        Ok(lower)
    }

    /// Reproduces #423: ascending a `t_ladder_up` directly below a closed
    /// `t_manhole_cover` lifts the cover aside into `t_manhole` and drops
    /// `manhole_cover`, allowing return descent. Pre-gate waves keep refusing.
    #[test]
    fn native_ladder_pushes_open_manhole_cover_in_current_wave() -> Result<()> {
        let mut w = ladder_under_cover("t_manhole_cover", "t_ladder_up", Wave::CURRENT)?;
        assert!(w.can_travel_native(Vertical::Up));
        w.travel_native(Vertical::Up)?;
        assert_eq!(w.elevation(), 0);
        assert_eq!(w.map.at(w.player()).unwrap().terrain.id, "t_manhole");
        let cover_items: u32 = squares()
            .flat_map(|p| w.items_at(p))
            .filter(|&(k, _)| w.item_id(*k) == "manhole_cover")
            .map(|(_, c)| c)
            .sum();
        assert_eq!(cover_items, 1);
        let snap = w.snapshot()?;
        let base = ladder_under_cover("t_manhole_cover", "t_ladder_up", Wave::CURRENT)?;
        let mut reloaded = base.clone();
        reloaded.restore_snapshot(&snap, |id| {
            if id == "valley" {
                Ok(base.clone())
            } else {
                base.native_source(id)
            }
        })?;
        assert_eq!(
            reloaded.map.at(reloaded.player()).unwrap().terrain.id,
            "t_manhole"
        );
        assert!(w.can_travel_native(Vertical::Down));
        w.travel_native(Vertical::Down)?;
        assert_eq!(w.elevation(), -1);

        // Pre-gate wave keeps the previous refusal intact.
        let mut old = ladder_under_cover(
            "t_manhole_cover",
            "t_ladder_up",
            Wave::of_release("0.245.0").unwrap(),
        )?;
        assert!(!old.can_travel_native(Vertical::Up));
        assert!(old.travel_native(Vertical::Up).is_err());

        // `t_stairs_up` does not lift a manhole cover.
        let mut stairs = ladder_under_cover("t_manhole_cover", "t_stairs_up", Wave::CURRENT)?;
        assert!(!stairs.can_travel_native(Vertical::Up));
        assert!(stairs.travel_native(Vertical::Up).is_err());
        Ok(())
    }

    fn water_column(tiles: &[(i32, &str)], wave: Wave) -> Result<World<'static>> {
        let data = crate::catalog::checkout::data();
        let at = Point { x: 60, y: 60 };
        let make_map = |z: i32, tile: &str| {
            let mut cells = vec![
                Cell {
                    terrain: data.terrain("t_floor").unwrap(),
                    furniture: None,
                };
                usize::from(SIDE) * usize::from(SIDE)
            ];
            cells[usize::from(at.y) * usize::from(SIDE) + usize::from(at.x)].terrain =
                data.terrain(tile).unwrap();
            let mut map = Map::from_cells(data, SIDE, SIDE, cells);
            map.set_elevation(z as i8);
            map.native = Some(std::sync::Arc::new(NativeFloor {
                origin: [0, 0, z],
                saved: (1_u128 << 100) - 1,
                connections: [0_u128; 6],
                offsets: Default::default(),
                sky: Default::default(),
                bare: Default::default(),
                sites: Default::default(),
            }));
            map
        };
        let (start_z, start_tile) = tiles[0];
        let mut world = World::new(make_map(start_z, start_tile), at)?;
        world.enable_wave(wave)?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_mobility(10)?;
        for &(z, tile) in &tiles[1..] {
            let id = format!("bn/{z}");
            let upper = World::above_ground(make_map(z, tile), at)?;
            world.change_zone(&id, Some(upper), None)?;
        }
        world.change_zone("valley", None, None)?;
        Ok(world)
    }

    /// Reproduces #412: submerged swimmers in `t_lake_bed`/`t_water_cube` swim
    /// straight up into `t_water_cube` or `t_water_dp` at `(x, y, z+1)` with
    /// oxygen preserved until surfacing at `t_water_dp`. Solid ceilings,
    /// `BOARDABLE` boats directly above, and pre-gate `0.249.0` waves refuse.
    #[test]
    fn swim_up_through_water_cube_to_deep_water() -> Result<()> {
        let mut w = water_column(
            &[(-2, "t_lake_bed"), (-1, "t_water_cube"), (0, "t_water_dp")],
            Wave::CURRENT,
        )?;
        assert!(w.in_water_cube_ascend());
        assert!(w.can_travel_native(Vertical::Up));
        w.travel_native(Vertical::Up)?;
        assert_eq!((w.elevation(), w.player()), (-1, Point { x: 60, y: 60 }));
        assert!(w.oxygen().is_some(), "still underwater in t_water_cube");
        assert!(w.surface().is_err(), "cannot surface inside WATER_CUBE");

        assert!(w.can_travel_native(Vertical::Up));
        w.travel_native(Vertical::Up)?;
        assert_eq!((w.elevation(), w.player()), (0, Point { x: 60, y: 60 }));
        assert!(w.oxygen().is_some(), "arrives submerged in t_water_dp");
        w.surface()?;
        assert!(w.oxygen().is_none(), "surfaces into air at t_water_dp");

        // Non-water ceiling blocks vertical swimming.
        let mut solid = water_column(&[(-1, "t_lake_bed"), (0, "t_floor")], Wave::CURRENT)?;
        assert!(!solid.can_travel_native(Vertical::Up));
        assert!(!solid.swim_up_boat_above());
        assert!(solid.travel_native(Vertical::Up).is_err());

        // BOARDABLE boat directly above blocks ascent.
        let mut boat = water_column(&[(-1, "t_lake_bed"), (0, "t_water_dp")], Wave::CURRENT)?;
        let raw = serde_json::json!([
            {
                "type": "vehicle_part",
                "id": "boat_seat",
                "name": { "str": "seat" },
                "item": "seat",
                "symbol": "#",
                "location": "structure",
                "durability": 100,
                "flags": ["SEAT", "BOARDABLE", "FLOATS"]
            },
            {
                "type": "vehicle",
                "id": "test_boat",
                "name": { "str": "test boat" },
                "parts": [ { "x": 0, "y": 0, "parts": ["boat_seat"] } ]
            }
        ])
        .to_string();
        let data = crate::vehicles::VehicleCatalog::from_json(&raw)?;
        boat.enable_vehicles(&data, crate::Calendar::default())?;
        boat.change_zone("bn/0", None, Some(Point { x: 59, y: 60 }))?;
        boat.spawn_vehicle(
            "test_boat",
            Point { x: 60, y: 60 },
            crate::Direction::East,
            0,
        )?;
        boat.change_zone("valley", None, None)?;
        assert!(boat.swim_up_boat_above());
        assert!(!boat.can_travel_native(Vertical::Up));
        assert!(boat.travel_native(Vertical::Up).is_err());

        // Pre-gate 0.249.0 wave keeps refusing ascent from WATER_CUBE.
        let mut old = water_column(
            &[(-1, "t_lake_bed"), (0, "t_water_dp")],
            Wave::of_release("0.249.0").unwrap(),
        )?;
        assert!(!old.in_water_cube_ascend());
        assert!(!old.can_travel_native(Vertical::Up));
        assert!(old.travel_native(Vertical::Up).is_err());
        Ok(())
    }

    /// Reproduces the review finding on #412: `t_stairs_up_underwater` carries
    /// `WATER_CUBE`, yet must still ascend to a dry `t_stairs_down` above it
    /// without treating the climb as open-water swimming, and must refuse a
    /// plain non-water ceiling with no stairs.
    #[test]
    fn underwater_stairs_reach_dry_down_stairs() -> Result<()> {
        let mut w = water_column(
            &[(-1, "t_stairs_up_underwater"), (0, "t_stairs_down")],
            Wave::CURRENT,
        )?;
        assert!(!w.in_water_cube_ascend());
        assert!(w.can_travel_native(Vertical::Up));
        w.travel_native(Vertical::Up)?;
        assert_eq!((w.elevation(), w.player()), (0, Point { x: 60, y: 60 }));
        assert!(w.oxygen().is_none(), "dry landing must not start drowning");

        let mut blocked = water_column(
            &[(-1, "t_stairs_up_underwater"), (0, "t_floor")],
            Wave::CURRENT,
        )?;
        assert!(!blocked.in_water_cube_ascend());
        assert!(!blocked.can_travel_native(Vertical::Up));
        assert!(blocked.travel_native(Vertical::Up).is_err());
        Ok(())
    }

    /// What: unpaired native ladders/stairs with a walkable, unoccupied landing
    /// at the same `(x, y)` on the destination level expose a one-way
    /// confirmation plan in both directions and cross in 100 moves when
    /// confirmed, while keeping impassable landings and pre-gate `0.261.0`
    /// saves refused.
    /// Why: reproduces #477 vs BN `6643f8feb1:src/game.cpp:15567-15677`.
    #[test]
    fn unpaired_ladders_allow_confirmed_one_way_crossing() -> Result<()> {
        use crate::overmap::PracticeGround;
        use serde_json::json;

        let text =
            |r: Vec<Vec<char>>| -> Vec<String> { r.into_iter().map(String::from_iter).collect() };
        let (data, maps) = checkout();
        let make = |wave: Wave, src: &str, dest: &str| -> Result<World<'static>> {
            let mut floor0 = vec![vec!['.'; 24]; 24];
            floor0[12][12] = 'S';
            let mut floor1 = vec![vec!['.'; 24]; 24];
            floor1[12][12] = 'D';
            let ground = PracticeGround::read(
                &json!({
                    "start": { "x": 12, "y": 12 },
                    "tiles": [
                        {
                            "at": [0, 0, 0],
                            "terrain": "house",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(floor0),
                                "terrain": { "S": src }
                            }
                        },
                        {
                            "at": [0, 0, 1],
                            "terrain": "house_second",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(floor1),
                                "terrain": { "D": dest }
                            }
                        }
                    ]
                })
                .to_string(),
            )?;
            let (mut w, _) =
                World::new_practice(data, maps, ground, (42, Survivor::new(data), wave))?;
            w.enable_settlement(crate::Calendar::default())?;
            w.enable_lifecycle(42)?;
            w.draw_native_floor(maps, Vertical::Up)?;
            Ok(w)
        };

        // Pre-gate 0.261.0 refuses unpaired ascent.
        let old = make(
            Wave::of_release("0.261.0").unwrap(),
            "t_ladder_up",
            "t_metal_railing",
        )?;
        assert!(old.native_one_way_stair(Vertical::Up).is_none());
        assert!(!old.can_prepare_one_way_stair(Vertical::Up));

        // Walkable unpaired ascent (`t_ladder_up` -> `t_metal_railing`) requires confirm.
        let mut up = make(Wave::CURRENT, "t_ladder_up", "t_metal_railing")?;
        assert!(!up.can_travel_native(Vertical::Up));
        let to = up
            .native_one_way_stair(Vertical::Up)
            .expect("one-way up plan");
        up.confirm_native_one_way_stair(Vertical::Up, to)?;
        assert_eq!(up.elevation(), 1);
        assert_eq!(up.map().absolute_position(up.player), Some(to));
        assert_eq!(
            up.elapsed_moves(),
            u64::from(up.elapsed_cost(MOVES_PER_TURN))
        );

        // Walkable unpaired descent (`t_ladder_down` -> `t_floor`) requires confirm.
        let mut down_src = vec![vec!['.'; 24]; 24];
        down_src[12][12] = 'v';
        let ground_down = PracticeGround::read(
            &json!({
                "start": { "x": 12, "y": 12 },
                "tiles": [
                    {
                        "at": [0, 0, 0],
                        "terrain": "house_second",
                        "map": {
                            "fill_ter": "t_floor",
                            "rows": text(down_src),
                            "terrain": { "v": "t_ladder_down" }
                        }
                    },
                    {
                        "at": [0, 0, -1],
                        "terrain": "house",
                        "map": {
                            "fill_ter": "t_floor",
                            "rows": text(vec![vec!['.'; 24]; 24]),
                            "terrain": {}
                        }
                    }
                ]
            })
            .to_string(),
        )?;
        let (mut down, _) = World::new_practice(
            data,
            maps,
            ground_down,
            (42, Survivor::new(data), Wave::CURRENT),
        )?;
        down.enable_settlement(crate::Calendar::default())?;
        down.enable_lifecycle(42)?;
        down.draw_native_floor(maps, Vertical::Down)?;
        assert!(!down.can_travel_native(Vertical::Down));
        let down_to = down
            .native_one_way_stair(Vertical::Down)
            .expect("one-way down plan");
        down.confirm_native_one_way_stair(Vertical::Down, down_to)?;
        assert_eq!(down.elevation(), -1);
        assert_eq!(down.map().absolute_position(down.player), Some(down_to));

        // Impassable landing (`t_wall`) stays refused.
        let blocked = make(Wave::CURRENT, "t_ladder_up", "t_wall")?;
        assert!(blocked.native_one_way_stair(Vertical::Up).is_none());
        Ok(())
    }
}
