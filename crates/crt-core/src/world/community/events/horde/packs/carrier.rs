//! A carrier keeps one living member of Claire's litter outside both
//! populations. Its original quest tag survives release in another area.
mod capture;
mod contained;
pub use capture::{CatOutcome, CatReport};
mod originals;
use super::{State, World, CATS, PACK_SIZE};
use crate::{
    world::community::{distance, QuestStatus},
    Direction, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
pub(in crate::world::community) use originals::OriginalCats;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const CAGE: &str = "chicken_cage";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct CatTrip {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    past: Vec<capture::Passage>,
    slot: usize,
    origin: [i32; 3],
    cage: u64,
    hp: u16,
    caught_at: u64,
    released: Option<Release>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    timers: Option<crate::world::tactics::Timers>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Release {
    // Imported cats use lifecycle's visitor table, including later moves.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    zone: Option<String>,
    when: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    broken: bool,
}

impl CatTrip {
    pub(super) fn destination(&self, slot: usize) -> Option<&str> {
        (slot == self.slot).then_some(self.released.as_ref()?.zone.as_deref()?)
    }

    /// The first tagged death fails the quest, so even a littermate
    /// cannot have died before this capture was attempted.
    pub(in crate::world::community) fn allows_death(&self, at: [i32; 3], when: u64) -> bool {
        self.caught_at <= when && !self.held(at, when)
    }

    pub(in crate::world::community) fn held(&self, at: [i32; 3], when: u64) -> bool {
        self.origin == at
            && self.caught_at <= when
            && self.released.as_ref().map_or(true, |r| when < r.when)
    }
}

enum Move {
    Catch {
        index: usize,
        cage: u64,
        origin: [i32; 3],
    },
    Release {
        cage: u64,
    },
}

impl State {
    pub(in crate::world::community) fn check_cat_cages(&self, world: &World<'_>) -> Result<()> {
        for trip in self.cat_trips.values() {
            ensure!(
                if trip.released.as_ref().is_some_and(|r| r.broken) {
                    self.events
                        .as_ref()
                        .is_some_and(|e| e.contained_rules.is_some())
                        && world.mission_item_kind(trip.cage).is_none()
                } else {
                    world
                        .mission_item_kind(trip.cage)
                        .map_or(trip.released.is_some(), |id| id == CAGE)
                },
                "invalid cat carrier"
            );
        }
        Ok(())
    }
}

impl<'a> World<'a> {
    fn cat_move(&self, direction: Option<Direction>) -> Option<(i32, Point, Move)> {
        let c = self.community.as_ref()?;
        let modern = self.native_cat_capture_enabled();
        if modern && self.is_riding() {
            return None;
        }
        let selected = if let Some(dir) = direction {
            if !modern {
                return None;
            }
            let at = self.player.neighbor(dir)?;
            self.map.at(at)?;
            Some(at)
        } else {
            None
        };
        for (&uid, trip) in &c.state.cat_trips {
            if trip.released.is_none()
                && self
                    .instance(trip.cage)
                    .is_some_and(|i| i.position.is_none() && self.item_id(i.kind) == CAGE)
                && (modern
                    || self.npcs().any(|n| {
                        n.zone == self.active_zone()
                            && n.quests().any(|q| q.native_uid == Some(uid))
                    }))
            {
                let at = selected.or_else(|| self.near_free(self.player, 1))?;
                return Some((uid, at, Move::Release { cage: trip.cage }));
            }
        }
        if c.original_cats.is_none()
            && !c
                .pack_sites
                .get(CATS)
                .is_some_and(|s| self.active_zone() == s.zone)
        {
            return None;
        }
        self.monsters().iter().enumerate().find_map(|(index, m)| {
            if m.kind.id() != "mon_cat"
                || selected.is_some_and(|at| at != m.position)
                || distance(m.position, self.player) != 1
                || m.bleeding != 0
                || !m.spell_effects.is_empty()
                || !c.original_cats.as_ref().map_or_else(
                    || m.timers.can_rejoin_horde(self.elapsed_moves),
                    |_| originals::portable(&m.timers),
                )
                || self.quest_revival(self.active_zone(), m.spawn_index)
                || (!modern && self.monster_origin(m).1 != m.spawn_index)
            {
                return None;
            }
            let (uid, origin) = self.animal_tag(&c.state, self.active_zone(), m)?;
            let cage = self.empty_cat_carrier(uid, origin)?;
            let (home, slot) = self.monster_origin(m);
            if m.native.is_some() {
                let cat = c.original_cats.as_ref()?.get(&(uid, origin))?;
                if cat.zone != home || cat.slot != slot {
                    return None;
                }
            }
            if let Some(prior) = c.state.cat_trips.get(&uid) {
                if !modern
                    || prior.released.is_none()
                    || prior.slot != slot
                    || prior.origin != origin
                {
                    return None;
                }
            }
            self.npcs()
                .flat_map(|n| n.quests())
                .any(|q| {
                    q.native_uid == Some(uid) && q.id == CATS && q.status == QuestStatus::Active
                })
                .then_some((
                    uid,
                    m.position,
                    Move::Catch {
                        index,
                        cage,
                        origin,
                    },
                ))
        })
    }

    /// Locate the same physical carrier after it is dropped or stowed.
    pub fn native_cat_cage(&self, uid: i32) -> Option<u64> {
        let trip = self.community.as_ref()?.state.cat_trips.get(&uid)?;
        trip.released.is_none().then_some(trip.cage)
    }

    pub(in crate::world::community) fn occupied_carrier(&self, id: u64) -> bool {
        self.community.as_ref().is_some_and(|c| {
            c.state
                .cat_trips
                .values()
                .any(|trip| trip.released.is_none() && trip.cage == id)
        })
    }

    /// The final flag distinguishes release from catching an adjacent cat.
    /// Previewing either action never moves a creature or consumes a turn.
    pub fn native_cat_action(&self) -> Option<(i32, Point, bool)> {
        self.preview_cat(None)
    }

    pub(in crate::world::community) fn handle_native_cat(
        &mut self,
        direction: Option<Direction>,
    ) -> Result<CatReport> {
        let (uid, at, action) = self
            .cat_move(direction)
            .context("no available mission cat")?;
        let zone = self.active_zone().to_owned();
        let mut report = self.cat_report(uid, at, &action);
        if matches!(report.outcome, CatOutcome::Captured | CatOutcome::Released) {
            self.move_cat(uid, at, action, &zone)?;
        }
        if !self.native_cat_capture_enabled() || report.outcome == CatOutcome::Escaped {
            report.moves = MOVES_PER_TURN;
            self.advance_time(self.elapsed_cost(report.moves))?;
        }
        Ok(report)
    }

    fn move_cat(&mut self, uid: i32, at: Point, action: Move, zone: &str) -> Result<()> {
        match action {
            Move::Catch {
                index,
                cage,
                origin,
            } => {
                let mut m = self.zombies.remove(index);
                let (home, _) = self.monster_origin(&m);
                if home != zone {
                    // A second trip can start on a map visited after release.
                    // Free the visitor slot before putting the actor away.
                    let home = home.to_owned();
                    let old_slot = m.spawn_index;
                    self.lifecycle
                        .as_mut()
                        .context("missing cat migration")?
                        .migrate(zone, &home, &mut m);
                    self.move_drop_state(zone, old_slot, &home, m.spawn_index);
                }
                m.clear_pursuit();
                let c = self.community.as_mut().expect("native cat");
                let past = c
                    .state
                    .cat_trips
                    .remove(&uid)
                    .map(CatTrip::finish)
                    .unwrap_or_default();
                c.state.cat_trips.insert(
                    uid,
                    CatTrip {
                        past,
                        slot: m.spawn_index,
                        origin,
                        cage,
                        hp: m.hp,
                        caught_at: self.elapsed_moves,
                        released: None,
                        timers: c.original_cats.as_ref().map(|_| m.timers),
                    },
                );
            }
            Move::Release { .. } => {
                self.release_carried_cat(uid, at, zone, false)?;
            }
        }
        Ok(())
    }

    /// Destruction is part of the strike, so spilling the occupant
    /// must not advance the clock again or require a conversation.
    pub(in crate::world) fn spill_caged_cat(&mut self, uid: i32) -> Option<()> {
        let at = self.near_free(self.player, 1)?;
        let zone = self.active_zone().to_owned();
        let mut next = self.clone();
        next.release_carried_cat(uid, at, &zone, true).ok()?;
        *self = next;
        Some(())
    }

    fn release_carried_cat(&mut self, uid: i32, at: Point, zone: &str, broken: bool) -> Result<()> {
        let c = self.community.as_mut().expect("native cat");
        let trip = c.state.cat_trips.get_mut(&uid).expect("captured cat");
        let original = c
            .original_cats
            .as_ref()
            .and_then(|cats| cats.get(&(uid, trip.origin)));
        let mut actor = if let Some(cat) = original {
            let mut actor = cat.actor(self.map.catalog(), at)?;
            if cat.zone != zone {
                let old_slot = actor.spawn_index;
                self.lifecycle
                    .as_mut()
                    .context("missing cat migration")?
                    .migrate(&cat.zone, zone, &mut actor);
                crate::world::drops::move_drop_state(
                    &mut self.drop_states,
                    &cat.zone,
                    old_slot,
                    zone,
                    actor.spawn_index,
                );
            }
            actor
        } else {
            let site = c.pack_sites.get(CATS).context("missing cat site")?;
            let wave = (trip.slot - site.slots.first) / PACK_SIZE;
            site.actors(self.map.catalog(), wave)?
                .into_iter()
                .find(|m| m.spawn_index == trip.slot)
                .context("missing cat")?
        };
        actor.hp = trip.hp;
        actor.position = at;
        if let Some(timers) = &trip.timers {
            actor.timers.clone_from(timers);
        }
        super::super::place(&mut self.zombies, vec![actor])?;
        trip.released = Some(Release {
            zone: original.is_none().then(|| zone.to_owned()),
            when: self.elapsed_moves,
            broken,
        });
        Ok(())
    }

    /// Rebuild from the immutable wave before replaying visitor routes.
    /// A caged cat is neither a live actor on a map nor a recorded kill.
    pub(in crate::world::community::events::horde) fn restore_cat_trips(
        &self,
        saved: &State,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        if saved.cat_trips.is_empty() {
            return Ok(0);
        }
        let events = saved.events.as_ref().context("no cat assignments")?;
        let c = self.community.as_ref().context("missing cat campaign")?;
        let mut held = BTreeSet::new();
        for (&uid, trip) in &saved.cat_trips {
            let original = c
                .original_cats
                .as_ref()
                .and_then(|cats| cats.get(&(uid, trip.origin)));
            let imported = original.is_some_and(|cat| cat.initial.is_some());
            let (zone, accepted) = if let Some(cat) = original {
                ensure!(cat.slot == trip.slot, "incorrect original cat");
                (cat.zone.as_str(), 0)
            } else {
                let offer = events
                    .spawn_book(CATS)
                    .and_then(|b| b.waves.iter().find(|w| w.uid == uid))
                    .context("unknown cat assignment")?;
                ensure!(offer.at < trip.caught_at, "capture before assignment");
                let site = c.pack_sites.get(CATS).context("no cat site")?;
                (site.zone.as_str(), offer.at)
            };
            ensure!(
                (if self.native_cat_capture_enabled() {
                    trip.caught_at <= self.elapsed_moves
                        && events.no_earlier_report(uid, trip.caught_at)
                } else {
                    imported
                        || (trip.caught_at < self.elapsed_moves
                            && events.no_earlier_report(uid, trip.caught_at + 1))
                }) && trip.cage > 0
                    && trip.cage <= self.items.last_id
                    && saved
                        .npcs
                        .iter()
                        .flat_map(|n| n.quests())
                        .any(|q| q.id == CATS
                            && q.native_uid == Some(uid)
                            && q.accepted_at == Some(accepted)),
                "invalid cat assignment"
            );
            let source = zones.get_mut(zone).context("missing cat area")?;
            let index = source
                .zombies
                .binary_search_by_key(&trip.slot, |m| m.spawn_index)
                .ok()
                .context("missing captured cat")?;
            let actor = &source.zombies[index];
            let home = trip.destination(trip.slot).unwrap_or(zone);
            ensure!(
                actor.kind.id() == "mon_cat"
                    && (1..=actor.hp).contains(&trip.hp)
                    && actor.native.is_some() == original.is_some()
                    && self.animal_tag(saved, home, actor) == Some((uid, trip.origin)),
                "incorrect captured cat"
            );
            self.check_cat_timers(trip, source, actor)?;
            self.check_cat_captures(uid, trip, actor, imported, accepted)?;
            if let Some(release) = &trip.released {
                ensure!(
                    (if self.native_cat_capture_enabled() {
                        trip.caught_at <= release.when && release.when <= self.elapsed_moves
                    } else {
                        (imported || trip.caught_at < release.when)
                            && (release.when < self.elapsed_moves
                                || (release.broken && release.when == self.elapsed_moves))
                    }) && release.zone.is_none() == original.is_some(),
                    "invalid cat release"
                );
                if let Some(dest) = release.zone.as_deref() {
                    let actor = source.zombies.remove(index);
                    let target = zones.get_mut(dest).context("missing cat destination")?;
                    super::super::place(&mut target.zombies, vec![actor])?;
                }
                // The ordinary visitor replay transfers an imported cat once.
            } else {
                ensure!(held.insert(trip.cage), "occupied carrier");
                source.zombies.remove(index);
            }
        }
        Ok(held.len())
    }
}
