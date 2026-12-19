//! A saved stair is usable only when its opposite exists in the same 24×24
//! overmap tile. Bind every connected floor to the original signed column.
use super::{Abs, BnSave, Catalog, Inventory, Map, Nearby, Point, Source, World, SIDE};
use crate::{
    overmap::{levels::closest, Vertical},
    vehicles::Vehicle,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, HashSet};

fn squares() -> impl Iterator<Item = Point> {
    (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
}
fn links(map: &Map, dir: Vertical) -> u32 {
    squares()
        .filter(|&p| map.at(p).is_some_and(|c| dir.available(c)))
        .fold(0, |mask, p| mask | 1 << (p.y / 24 * 5 + p.x / 24))
}
fn name(z: i32, start: i32) -> String {
    if z == start {
        "valley".into()
    } else {
        format!("bn/{z}")
    }
}
impl Nearby {
    pub(super) fn connected_floors(
        &self,
        source: &mut Source,
        player: Abs,
        inv: &mut Inventory<'_>,
    ) -> Result<Vec<Nearby>> {
        let start = self.map(inv.data, true)?;
        let mut floors = vec![];
        for (dir, dz) in [(Vertical::Down, -1), (Vertical::Up, 1)] {
            let mut z = player[2];
            let mut exits = links(&start, dir);
            while exits != 0 && (-10..=10).contains(&(z + dz)) {
                z += dz;
                let Some(area) = Nearby::read(source, [player[0], player[1], z], inv, false)?
                else {
                    inv.warnings
                        .insert("Stairs without a saved destination are blocked.".into());
                    break;
                };
                let map = area.map(inv.data, true)?;
                if exits & links(&map, dir.opposite()) == 0 {
                    inv.warnings.insert(
                        "Stairs without a matching return in the same overmap tile are blocked."
                            .into(),
                    );
                    break;
                }
                exits = links(&map, dir);
                floors.push(area);
            }
        }
        floors.sort_by_key(|f| f.origin[2]);
        Ok(floors)
    }
    pub(super) fn world<'a>(&self, map: Map<'a>, at: Point) -> Result<World<'a>> {
        let mut world = World::new(map, at)?;
        for (pos, items) in &self.ground {
            world.place_bn_stack(*pos, items)?;
        }
        for (i, (pos, id, hp)) in self.actors.monsters.iter().enumerate() {
            let ridden = self
                .actors
                .states
                .get(i)
                .and_then(|m| m.pet)
                .is_some_and(|pet| pet.rider);
            world.spawn_native_monster(*pos, id, ridden)?;
            let actor = world.zombies.last_mut().context("missing BN monster")?;
            ensure!(*hp <= actor.hp, "invalid BN monster health");
            actor.hp = *hp;
            if let Some(state) = self.actors.states.get(i) {
                state.apply(actor, world.map.catalog())?;
            }
        }
        // Corrupt cargo must fail at import time, not make a creature
        // impossible to kill when the first actual drop is attempted.
        if self.actors.states.iter().any(|row| !row.items.is_empty()) {
            let mut probe = world.navigation_copy();
            for row in &self.actors.states {
                probe.place_bn_stack(row.position, &row.items)?;
            }
        }
        Ok(world)
    }
    fn parked<'a>(&self, data: &'a Catalog, vehicles: &[Vehicle]) -> Result<World<'a>> {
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
            .context("no unoccupied tile on BN floor")?;
        self.world(map, at)
    }
}
impl BnSave {
    pub fn includes_floors(&self) -> bool {
        self.floors.is_some()
    }
    pub(in crate::world::bn_save) fn native_areas(&self) -> impl Iterator<Item = &Nearby> {
        self.nearby.iter().chain(self.floors.iter().flatten())
    }
    pub fn floor_heights(&self) -> Vec<i32> {
        let mut result = self.native_areas().map(|f| f.origin[2]).collect::<Vec<_>>();
        result.sort_unstable();
        result
    }
    pub(in crate::world::bn_save) fn validate_floor_set(&self) -> Result<()> {
        if let Some(floors) = &self.floors {
            ensure!(
                self.nearby.is_some()
                    && floors.len() <= 20
                    && floors.windows(2).all(|p| p[0].origin[2] < p[1].origin[2]),
                "invalid native floors"
            );
            let zs = self.floor_heights();
            ensure!(
                zs.windows(2).all(|p| p[0].checked_add(1) == Some(p[1])),
                "missing or duplicate BN floor"
            );
        }
        let mut residents = HashSet::new();
        let (mut vehicles, mut monsters) = (0, 0);
        for (i, area) in self.native_areas().enumerate() {
            area.validate(self.position.context("missing BN world location")?, i == 0)?;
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
                                row.valid(*p, id, self.includes_imported_effects())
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
            for car in &area.fleet {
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
            vehicles += area.fleet.len();
            monsters += area.actors.monsters.len();
            ensure!(
                vehicles <= 256 && monsters <= 4096 && residents.len() <= 256,
                "too many native actors"
            );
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
        self.native_areas()
            .find(|a| a.origin[2] == i32::from(z))?
            .actors
            .labels
            .get(&((p.y / 24 * 5 + p.x / 24) as u8))
            .map(String::as_str)
    }
    pub(super) fn populate_floors(&self, w: &mut World<'_>) -> Result<()> {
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
            .collect::<Vec<_>>();
        w.enable_bn_residents(&rows, self.missions.as_ref(), self)?;
        let mut fleet = vec![];
        for (idx, area) in self.native_areas().enumerate() {
            let id = name(area.origin[2], start.origin[2]);
            let begin = fleet.len();
            for record in &area.fleet {
                let mut vehicle = record.materialize(w, fleet.len() as u32 + 1)?;
                vehicle.zone = id.clone();
                fleet.push(vehicle);
            }
            if idx > 0 {
                let other = area.parked(w.map.catalog(), &fleet[begin..])?;
                // No arrival square is specified. Importing the zone neither
                // discovers a staircase nor creates a monster pursuit.
                w.enter_zone(&id, Some(other))?;
                w.place_bn_residents(&area.actors.residents, self.missions.as_ref())?;
                w.populate_residents(Some(&[]), 0)?;
            }
        }
        if w.active_zone() != "valley" {
            w.enter_zone("valley", None)?;
        }
        w.place_bn_residents(&start.actors.residents, self.missions.as_ref())?;
        w.import_bn_fleet(fleet)?;
        if let Some(wiring) = &self.wiring {
            w.enable_native_networks(wiring)?;
        }
        if self.includes_floors() {
            w.validate_native_floors()?;
        }
        Ok(())
    }
}
impl<'a> World<'a> {
    /// Regenerate the immutable source of a preloaded zone. All live item
    /// instances, weather, residents and vehicles are checked separately.
    pub(in crate::world) fn native_source(&self, id: &str) -> Result<Self> {
        if id == "valley" {
            let mut start = self.clone();
            start.zones = Default::default();
            return Ok(start);
        }
        let z = self.zones.parked.get(id).context("unknown native floor")?;
        let mut initial = Self::new(z.map.clone(), z.player)?;
        initial.zombies = z.monsters.clone();
        initial.unplaced_monsters = z.unplaced;
        initial.charger = z.charger;
        Ok(initial)
    }
    pub(crate) fn validate_native_floors(&self) -> Result<()> {
        let [x, y, start] = self
            .zone_map("valley")
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        let mut maps = BTreeMap::new();
        for id in self.visited_zones() {
            let map = self.zone_map(id).context("missing BN floor")?;
            let z = i32::from(map.elevation());
            ensure!(
                map.native.as_ref().is_some_and(|m| m.origin == [x, y, z])
                    && id == name(z, start)
                    && maps.insert(z, map).is_none(),
                "invalid BN floor column"
            );
        }
        let mut it = maps.iter();
        if let Some((&first, mut lower)) = it.next() {
            let mut prev = first;
            for (&z, upper) in it {
                ensure!(
                    prev + 1 == z && links(lower, Vertical::Up) & links(upper, Vertical::Down) != 0,
                    "disconnected BN floors"
                );
                prev = z;
                lower = upper;
            }
        }
        Ok(())
    }
    fn native_landing(&self, dir: Vertical) -> Option<(String, Point)> {
        self.map.native.as_ref()?;
        if self.is_riding()
            || !self.can_start_vertical(dir)
            || self.webbed() > 0
            || self.grabbed()
            || self.mutation_powered("SHELL2")
        {
            return None;
        }
        let start = self.zone_map("valley")?.native.as_ref()?.origin[2];
        let z = self.level_coord()?.neighbor(dir)?.z;
        let id = name(i32::from(z), start);
        let zone = self.zones.parked.get(&id)?;
        let at = closest(&zone.map, self.player, dir.opposite(), self.distance)?;
        (self.npc_in_zone(&id, at).is_none()
            && self.vehicle_in_zone(&id, at).is_none()
            && !zone.monsters.iter().any(|m| m.position == at))
        .then_some((id, at))
    }
    pub fn can_travel_native(&self, dir: Vertical) -> bool {
        self.native_landing(dir).is_some()
    }
    pub fn travel_native(&mut self, dir: Vertical) -> Result<()> {
        let (id, at) = self
            .native_landing(dir)
            .context("missing or obstructed native landing")?;
        let cost = self.elapsed_cost(MOVES_PER_TURN);
        let mut next = self.clone();
        next.enter_zone_at(&id, None, at)?;
        next.advance_time(cost)?;
        *self = next;
        Ok(())
    }
}
