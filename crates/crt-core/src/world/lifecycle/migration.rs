//! A migrant keeps its native map and spawn slot for regeneration, even
//! when it dies elsewhere. A local slot orders turns and identifies bodies.
pub(super) mod hordes;
mod offscreen;
mod pursuit;
pub(super) use hordes::Hordes;
pub use hordes::{HordeSighting, OvermapHorde};
pub(super) use offscreen::Offscreen;
pub use offscreen::{OFFSCREEN_MONSTERS, OFFSCREEN_TURNS, OFFSCREEN_ZONES};

use super::{
    ensure, Context, Deserialize, Lifecycle, Monster, Population, Result, Serialize, World,
};
use crate::{world::gates, Point};
pub(super) use pursuit::Pursuit;
use std::collections::{BTreeMap, BTreeSet};

// A legal snapshot has at most 2^22 squares and at most one spawn on
// each square. Reserve the next range for visitors and reuse vacant slots.
const VISITOR: usize = super::SlotRange::Visitors.start();

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Origin {
    zone: String,
    slot: usize,
    pub(super) born: u64,
}

pub(super) fn origin<'a>(
    visitors: &'a BTreeMap<usize, Origin>,
    id: &'a str,
    slot: usize,
    arrived: u64,
) -> (&'a str, usize, u64) {
    visitors
        .get(&slot)
        .map_or((id, slot, arrived), |v| (&v.zone, v.slot, v.born))
}

impl Lifecycle {
    /// Called after both endpoints are clear. The living actor, all prior
    /// transformations and previous revival counts move as one.
    pub(in crate::world) fn migrate(&mut self, from: &str, to: &str, actor: &mut Monster<'_>) {
        let slot = self.rehome(from, to, actor.spawn_index);
        debug_assert!(self.zones[to]
            .changed
            .get(&slot)
            .map_or(true, |fate| !fate.dead && fate.remains.is_none()));
        actor.spawn_index = slot;
        actor.clear_pursuit();
    }

    /// Move the record of a creature or a body, and return its new slot.
    fn rehome(&mut self, from: &str, to: &str, prior: usize) -> usize {
        let source = std::sync::Arc::make_mut(self.zones.get_mut(from).expect("source population"));
        let home = source.visitors.remove(&prior).unwrap_or_else(|| Origin {
            zone: from.into(),
            slot: prior,
            born: source.born(prior),
        });
        let history = source.changed.remove(&prior);
        if let Some(set) = &mut source.rotting_fates {
            set.remove(&prior);
        }
        let target =
            std::sync::Arc::make_mut(self.zones.get_mut(to).expect("destination population"));
        let next = if home.zone == to {
            home.slot
        } else {
            let slot = (VISITOR..)
                .find(|s| !target.visitors.contains_key(s))
                .expect("bounded visitors");
            target.visitors.insert(slot, home);
            slot
        };
        if let Some(fate) = history {
            target.changed.insert(next, fate);
            target.sync_rotting_fate(next);
        }
        next
    }
}

impl Population {
    fn bodies_at(&self, at: Point) -> impl Iterator<Item = usize> + '_ {
        let bodies = self.changed.values().filter_map(|f| f.remains.as_ref());
        bodies.filter(move |c| c.position == at).map(|c| c.slot)
    }
}

impl World<'_> {
    /// Transfer an existing animal from a parked map to a checked free
    /// square. Preserve its home slot and keep the local turn order sorted.
    pub(in crate::world) fn bring_monster_here(
        &mut self,
        old: &str,
        slot: usize,
        at: Point,
    ) -> usize {
        let target = self.active_zone().to_owned();
        let src = std::sync::Arc::make_mut(self.zones.parked.get_mut(old).expect("previous area"));
        let idx = src
            .monsters
            .binary_search_by_key(&slot, |m| m.spawn_index)
            .expect("departing actor");
        let mut actor = src.monsters.remove(idx);
        self.lifecycle
            .as_mut()
            .expect("creature migration enabled")
            .migrate(old, &target, &mut actor);
        self.move_drop_state(old, slot, &target, actor.spawn_index);
        actor.position = at;
        let index = self
            .zombies
            .partition_point(|m| m.spawn_index < actor.spawn_index);
        self.zombies.insert(index, actor);
        index
    }

    /// Send a creature of the active area to a parked one.
    pub(in crate::world) fn send_monster(&mut self, slot: usize, to: &str, at: Point) {
        let from = self.active_zone().to_owned();
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let mut actor = self.zombies.remove(index);
        self.lifecycle
            .as_mut()
            .expect("creature migration enabled")
            .migrate(&from, to, &mut actor);
        self.move_drop_state(&from, slot, to, actor.spawn_index);
        actor.position = at;
        let area = std::sync::Arc::make_mut(self.zones.parked.get_mut(to).expect("next area"));
        let index = area
            .monsters
            .partition_point(|m| m.spawn_index < actor.spawn_index);
        area.monsters.insert(index, actor);
    }

    /// Whether a save can find the origin of every body on this square again
    /// after it has fallen to another map. The targets, gifts and guards of
    /// a job stay on record where they died, and so does a parent whose
    /// offspring is counted from its body. A body from a BN save stays on
    /// record where BN left it.
    pub(in crate::world) fn bodies_can_fall(&self, zone: &str, at: Point) -> bool {
        let Some(life) = &self.lifecycle else {
            return true;
        };
        let source = &life.zones[zone];
        !source.imported_body_at(at)
            && source.bodies_at(at).all(|slot| {
                let (home, original, _) = origin(&source.visitors, zone, slot, 0);
                let ordinary =
                    || original < VISITOR || life.zones[home].birthday(original).is_some();
                let wanted = || {
                    let job = self.zone_map(home).and_then(|m| m.assignment.as_ref());
                    job.is_some_and(|job| job.targets.contains(&original))
                };
                self.advanced_tactics_enabled()
                    && !source.is_parent(slot)
                    && (home == hordes::ORIGIN || ordinary() && !wanted())
            })
    }

    /// The bodies on a square of the active map move with its other things.
    /// They keep their slot, clocks and origin. True if there was one.
    pub(in crate::world) fn shift_bodies(&mut self, from: Point, to: Point) -> bool {
        let zone = self.active_zone().to_owned();
        let Some(population) = self.lifecycle.as_mut().and_then(|l| l.zones.get_mut(&zone)) else {
            return false;
        };
        let has_body = population
            .changed
            .values()
            .filter_map(|fate| fate.remains.as_ref())
            .any(|body| body.position == from)
            || population
                .bodies
                .iter()
                .filter_map(|b| b.remains.as_ref())
                .any(|body| body.position == from);
        if !has_body {
            return false;
        }
        let population = std::sync::Arc::make_mut(population);
        let own = population.changed.values_mut();
        let own = own.filter_map(|fate| fate.remains.as_mut());
        let mut moved = false;
        for body in own.filter(|body| body.position == from) {
            body.position = to;
            moved = true;
        }
        for body in &mut population.bodies {
            let Some(remains) = body.remains.as_mut().filter(|r| r.position == from) else {
                continue;
            };
            remains.position = to;
            body.shifted = Some(to);
            moved = true;
        }
        moved
    }

    /// The bodies on a square fall with the other things that lie there.
    pub(in crate::world) fn drop_bodies(
        &mut self,
        (from, at): (&str, Point),
        (to, landing): (&str, Point),
    ) {
        let Some(life) = &mut self.lifecycle else {
            return;
        };
        let mut moved = Vec::new();
        for prior in life.zones[from].bodies_at(at).collect::<Vec<_>>() {
            let slot = life.rehome(from, to, prior);
            let target =
                std::sync::Arc::make_mut(life.zones.get_mut(to).expect("destination population"));
            let fate = target.changed.get_mut(&slot).expect("moved body");
            let body = fate.remains.as_mut().expect("moved body");
            (body.slot, body.position) = (slot, landing);
            moved.push((prior, slot));
        }
        for (prior, slot) in moved {
            self.follow_sampled_body((from, prior), (to, slot));
        }
    }
}

impl<'a> World<'a> {
    /// Whether a save may say that this creature of `from` is on another map,
    /// see [`Self::route_original_monsters`].
    pub(in crate::world) fn may_change_map(&self, from: &str, m: &Monster<'_>) -> bool {
        if !self.advanced_tactics_enabled() || m.is_passing() {
            return false;
        }
        let Some(life) = &self.lifecycle else {
            return false;
        };
        let (home, slot) = self.monster_origin_in(from, m);
        slot < VISITOR
            || life
                .zones
                .get(home)
                .is_some_and(|z| z.birthday(slot).is_some())
            || m.mission_pet.is_some() && self.in_wave(gates::ANIMAL_CARRIER)
    }

    /// Expose the regeneration identity, independent of current turn order.
    pub fn monster_origin(&self, actor: &Monster<'_>) -> (&str, usize) {
        self.monster_origin_in(self.active_zone(), actor)
    }

    /// A parked actor can be a visitor too. Look up its slot in the
    /// population of its current map before testing a mission target.
    pub(in crate::world) fn monster_origin_in<'b>(
        &'b self,
        id: &'b str,
        actor: &Monster<'_>,
    ) -> (&'b str, usize) {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(id))
            .and_then(|z| z.visitors.get(&actor.spawn_index))
            .map_or((id, actor.spawn_index), |v| (&v.zone, v.slot))
    }

    /// Validate every source before moving any regenerated actors. Never
    /// take a saved kind, original HP, held weapon or loot draw on trust.
    pub(in crate::world) fn route_original_monsters(
        &self,
        maps: &mut BTreeMap<&str, World<'a>>,
    ) -> Result<usize> {
        let Some(state) = &self.lifecycle else {
            return Ok(0);
        };
        // A creature born in play can have moved like any other.
        let mut deployed = self.restore_births(maps)?;
        let mut away = BTreeMap::<&str, BTreeSet<usize>>::new();
        let mut incoming = BTreeMap::<&str, Vec<Monster>>::new();
        for (dest, pop) in &state.zones {
            for (&slot, home) in &pop.visitors {
                if home.zone == hordes::ORIGIN {
                    ensure!(
                        (VISITOR..2 * VISITOR).contains(&slot)
                            && home.born == 0
                            && self.advanced_tactics_enabled(),
                        "invalid horde visitor"
                    );
                    let roster = state
                        .hordes
                        .as_ref()
                        .context("horde visitor without roster")?;
                    let actor = roster.original(self.map.catalog(), home.slot, slot)?;
                    incoming.entry(dest).or_default().push(actor);
                    deployed += 1;
                    continue;
                }
                let source = state
                    .zones
                    .get(&home.zone)
                    .context("unknown migrant origin")?;
                let spawned = source.birthday(home.slot).is_some();
                // A mission reward has a high home slot. A led gift can
                // change levels within a native column even when it is
                // too small to ride across the surface frontier.
                let stair_pet = self.pet_stairs
                    && home.slot >= super::super::community::events::PET_SLOT
                    && maps
                        .get(home.zone.as_str())
                        .and_then(|w| w.map.native.as_ref())
                        .zip(maps.get(dest.as_str()).and_then(|w| w.map.native.as_ref()))
                        .is_some_and(|(a, b)| {
                            a.origin[..2] == b.origin[..2] && a.origin[2] != b.origin[2]
                        });
                ensure!(
                    self.advanced_tactics_enabled()
                        && home.zone != *dest
                        && (VISITOR..2 * VISITOR).contains(&slot)
                        && (home.slot < VISITOR
                            || spawned
                            || stair_pet
                            // A small reward animal can travel in a carrier.
                            || self.in_wave(gates::ANIMAL_CARRIER)
                                && home.slot >= super::super::community::events::PET_SLOT
                            || (self.mounted_travel_enabled()
                                && home.slot >= super::super::community::events::PET_SLOT
                                && crate::overmap::RegionCoord::from_zone_id(&home.zone)
                                    .is_some()
                                && crate::overmap::RegionCoord::from_zone_id(dest).is_some()))
                        && source.born(home.slot) == home.born
                        && !self.is_retired(&home.zone, home.slot)
                        && away.entry(&home.zone).or_default().insert(home.slot),
                    "invalid or duplicate migrant origin"
                );
                let original = maps
                    .get(home.zone.as_str())
                    .filter(|world| {
                        !world
                            .map
                            .assignment
                            .as_ref()
                            .is_some_and(|s| s.targets.contains(&home.slot))
                    })
                    .and_then(|map| {
                        map.zombies
                            .binary_search_by_key(&home.slot, |m| m.spawn_index)
                            .ok()
                            .map(|index| &map.zombies[index])
                    })
                    .context("unknown migrant source")?;
                ensure!(
                    original.spawn_index == home.slot
                        && (home.slot < VISITOR
                            || spawned
                            || original
                                .mission_pet
                                .as_ref()
                                .is_some_and(|p| p.at >= home.born
                                    && (stair_pet
                                        || original.is_animal_mount()
                                        || self.in_wave(gates::ANIMAL_CARRIER)))),
                    "changed native spawn order"
                );
                let mut actor = original.clone();
                actor.spawn_index = slot;
                incoming.entry(dest).or_default().push(actor);
            }
        }
        for (id, slots) in away {
            maps.get_mut(id)
                .expect("verified source")
                .zombies
                .retain(|m| !slots.contains(&m.spawn_index));
        }
        for (id, actors) in incoming {
            let dest = maps.get_mut(id).context("unknown migration destination")?;
            dest.zombies.extend(actors);
            // Mission animals have high, stable slots above all visitors.
            dest.zombies.sort_unstable_by_key(|m| m.spawn_index);
        }
        Ok(deployed)
    }
}
