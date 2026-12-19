//! A carrier keeps one living member of Claire's litter outside both
//! populations. Its original quest tag survives release in another area.
use super::{State, World, CATS, PACK_SIZE};
use crate::{
    world::community::{distance, QuestStatus},
    Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const CAGE: &str = "chicken_cage";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct CatTrip {
    slot: usize,
    origin: [i32; 3],
    cage: u64,
    hp: u16,
    caught_at: u64,
    released: Option<Release>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Release {
    zone: String,
    when: u64,
}

impl CatTrip {
    pub(super) fn destination(&self, slot: usize) -> Option<&str> {
        (slot == self.slot).then_some(self.released.as_ref()?.zone.as_str())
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
    Release,
}

impl State {
    pub(in crate::world::community) fn check_cat_cages(&self, world: &World<'_>) -> Result<()> {
        for trip in self.cat_trips.values() {
            ensure!(
                world
                    .mission_item_kind(trip.cage)
                    .map_or(trip.released.is_some(), |id| id == CAGE),
                "invalid cat carrier"
            );
        }
        Ok(())
    }
}

impl<'a> World<'a> {
    fn cat_move(&self) -> Option<(i32, Point, Move)> {
        let c = self.community.as_ref()?;
        let site = c.pack_sites.get(CATS)?;
        for (&uid, trip) in &c.state.cat_trips {
            if trip.released.is_none()
                && self
                    .instance(trip.cage)
                    .is_some_and(|i| i.position.is_none() && self.item_id(i.kind) == CAGE)
                && self.npcs().any(|n| {
                    n.zone == self.active_zone() && n.quests().any(|q| q.native_uid == Some(uid))
                })
            {
                return Some((uid, self.near_free(self.player, 1)?, Move::Release));
            }
        }
        if self.active_zone() != site.zone {
            return None;
        }
        let cage = self
            .instances()
            .find(|i| {
                i.position.is_none()
                    && self.item_id(i.kind) == CAGE
                    && self.conjuration(i.id).is_none()
                    && !self.occupied_carrier(i.id)
            })?
            .id;
        self.monsters().iter().enumerate().find_map(|(index, m)| {
            if m.kind.id() != "mon_cat"
                || distance(m.position, self.player) != 1
                || m.bleeding != 0
                || !m.spell_effects.is_empty()
                || !m.timers.can_rejoin_horde(self.elapsed_moves)
                || self.monster_origin(m).1 != m.spawn_index
            {
                return None;
            }
            let (uid, origin) = self.pack_tag(&c.state, self.active_zone(), m)?;
            (!c.state.cat_trips.contains_key(&uid)
                && self.npcs().flat_map(|n| n.quests()).any(|q| {
                    q.native_uid == Some(uid) && q.id == CATS && q.status == QuestStatus::Active
                }))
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
        let (uid, at, action) = self.cat_move()?;
        Some((uid, at, matches!(action, Move::Release)))
    }

    pub(in crate::world::community) fn handle_native_cat(&mut self) -> Result<()> {
        let (uid, at, action) = self.cat_move().context("no available mission cat")?;
        let zone = self.active_zone().to_owned();
        let c = self.community.as_mut().expect("native cat");
        match action {
            Move::Catch {
                index,
                cage,
                origin,
            } => {
                let m = self.zombies.remove(index);
                c.state.cat_trips.insert(
                    uid,
                    CatTrip {
                        slot: m.spawn_index,
                        origin,
                        cage,
                        hp: m.hp,
                        caught_at: self.elapsed_moves,
                        released: None,
                    },
                );
            }
            Move::Release => {
                let trip = c.state.cat_trips.get_mut(&uid).expect("captured cat");
                let site = &c.pack_sites[CATS];
                let wave = (trip.slot - site.slots.first) / PACK_SIZE;
                let mut actor = site
                    .actors(self.map.catalog(), wave)?
                    .into_iter()
                    .find(|m| m.spawn_index == trip.slot)
                    .context("missing cat")?;
                actor.hp = trip.hp;
                actor.position = at;
                super::super::place(&mut self.zombies, vec![actor])?;
                trip.released = Some(Release {
                    zone,
                    when: self.elapsed_moves,
                });
            }
        }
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
        let site = self
            .community
            .as_ref()
            .and_then(|c| c.pack_sites.get(CATS))
            .context("no cat site")?;
        let mut held = BTreeSet::new();
        for (&uid, trip) in &saved.cat_trips {
            let offer = events
                .spawn_book(CATS)
                .and_then(|b| b.waves.iter().find(|w| w.uid == uid))
                .context("unknown cat assignment")?;
            ensure!(
                offer.at < trip.caught_at
                    && trip.caught_at < self.elapsed_moves
                    && events.no_earlier_report(uid, trip.caught_at + 1)
                    && trip.cage > 0
                    && trip.cage <= self.items.last_id
                    && saved
                        .npcs
                        .iter()
                        .flat_map(|n| n.quests())
                        .any(|q| q.id == CATS
                            && q.native_uid == Some(uid)
                            && q.accepted_at == Some(offer.at)),
                "invalid cat assignment"
            );
            let original = &mut zones
                .get_mut(site.zone.as_str())
                .context("missing cat area")?
                .zombies;
            let index = original
                .binary_search_by_key(&trip.slot, |m| m.spawn_index)
                .ok()
                .context("missing captured cat")?;
            let actor = original.remove(index);
            let home = trip.destination(trip.slot).unwrap_or(&site.zone);
            ensure!(
                actor.kind.id() == "mon_cat"
                    && (1..=actor.hp).contains(&trip.hp)
                    && self.pack_tag(saved, home, &actor) == Some((uid, trip.origin)),
                "incorrect captured cat"
            );
            if let Some(release) = &trip.released {
                ensure!(
                    trip.caught_at < release.when && release.when < self.elapsed_moves,
                    "invalid cat release time"
                );
                let target = zones
                    .get_mut(release.zone.as_str())
                    .context("missing cat destination")?;
                super::super::place(&mut target.zombies, vec![actor])?;
            } else {
                ensure!(held.insert(trip.cage), "occupied carrier");
            }
        }
        Ok(held.len())
    }
}
