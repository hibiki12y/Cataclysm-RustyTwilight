//! The survivor, global clock and random streams stay live while another
//! local map is active. Parked maps resume at their last player position.

use std::collections::BTreeMap;
use std::mem::replace;
use std::sync::Arc;

use anyhow::{ensure, Context, Result};

use super::{items::Ground, Monster, World};
use crate::{Map, Point};

/// Navigation and replay previews clone the live world frequently. Parked
/// zones are immutable, so they can be shared until a copy actually enters one.
#[derive(Clone, Debug, Default)]
pub(super) struct Zones<'a> {
    pub(super) active: Option<String>,
    pub(super) parked: BTreeMap<String, Arc<Zone<'a>>>,
    /// Only while a blow is being resolved on an adjacent map.
    pub(super) edge: Option<Box<super::combat::EdgeCombat<'a>>>,
    /// Active zone id and native origin temporarily swapped out by `with_parked_area` (#441).
    pub(super) swapped_home: Option<(String, Option<[i32; 3]>)>,
    /// Creatures that died of lost fractional HP during initial BN catch-up
    /// still occupy source slots when the first checkpoint is regenerated.
    pub(super) initial_losses: Arc<Vec<Monster<'a>>>,
}

#[derive(Clone, Debug)]
pub(super) struct Zone<'a> {
    pub(super) map: Map<'a>,
    pub(super) player: Point,
    pub(super) ground: Ground,
    pub(super) monsters: Vec<Monster<'a>>,
    pub(super) unplaced: u64,
    pub(super) charger: Option<Point>,
    pub(super) paused_at: u64,
}

impl Zone<'_> {
    /// Old sessions suspended a monster's last sighting while away.
    /// Layered campaigns age it on the same clock as its stun and rally.
    pub(super) fn resume_monster_clocks(&mut self, now: u64, layered: bool) {
        let away = now.saturating_sub(self.paused_at);
        for actor in &mut self.monsters {
            actor.expire_friendship(now);
            actor.expire_retreat(now);
            if let Some((_, deadline)) = &mut actor.last_seen {
                if !layered {
                    *deadline = deadline.saturating_add(away);
                } else if *deadline < now {
                    actor.last_seen = None;
                }
            }
        }
    }
}

/// Explicit passage endpoints recorded when transitioning via a vehicle or ramp.
#[derive(Clone, Copy)]
pub(super) struct Crossing {
    pub(super) driver: Option<u32>,
    /// The deck of a vehicle on which the stairs of the vehicle end.
    pub(super) deck: Option<u32>,
    pub(super) from: Point,
    pub(super) to: Point,
}

impl<'a> World<'a> {
    /// Exchange just the map-local contents. Carried items stay with the
    /// survivor, even if a secondary effect destroyed or dropped one.
    pub(super) fn swap_area_contents(&mut self, zone: &mut Zone<'a>) {
        zone.ground = self
            .items
            .change_ground(replace(&mut zone.ground, Ground::empty()));
        self.swap_area_creatures(zone);
    }

    /// The map with its creatures, without the items.
    fn swap_area_creatures(&mut self, zone: &mut Zone<'a>) {
        std::mem::swap(&mut self.map, &mut zone.map);
        std::mem::swap(&mut self.zombies, &mut zone.monsters);
    }

    /// Run a local operation on a parked map without crossing, advancing
    /// time or changing the square reserved for a return. The inventory,
    /// random streams and combat report remain those of the same survivor.
    pub(in crate::world) fn with_parked_area<T>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let mut floor = self.zones.parked.remove(id)?;
        let zone = Arc::make_mut(&mut floor);
        let next = replace(&mut zone.ground, Ground::empty());
        let (home, visit) = self.items.visit_ground(next);
        // Record the active home zone and origin before swapping maps (#441).
        let set_home = self.zones.swapped_home.is_none();
        if set_home {
            self.zones.swapped_home = Some((
                self.active_zone().to_owned(),
                self.map.native.as_ref().map(|n| n.origin),
            ));
        }
        self.swap_area_creatures(zone);
        let player = replace(&mut self.player, zone.player);
        let active = self.zones.active.replace(id.to_owned());
        // A ridden slot belongs to the source even if a slot here has the same number.
        let mounts = self.mounts.take();
        self.swap_parked_fields(id);
        let result = f(self);
        self.swap_parked_fields(id);
        self.mounts = mounts;
        self.zones.active = active;
        if set_home {
            self.zones.swapped_home = None;
        }
        self.player = player;
        self.swap_area_creatures(zone);
        zone.ground = self.items.leave_ground(home, visit);
        self.zones.parked.insert(id.to_owned(), floor);
        Some(result)
    }

    /// A direct interaction can give a parked actor a new timed effect.
    /// Its checkpoint must use the time of that interaction for validation.
    pub(in crate::world) fn touch_parked_area(&mut self, id: &str) {
        let layered = self.layered_floors_enabled();
        if let Some(area) = self.zones.parked.get_mut(id) {
            let area = Arc::make_mut(area);
            area.resume_monster_clocks(self.elapsed_moves, layered);
            area.paused_at = self.elapsed_moves;
            self.end_pursuit_from(id);
        }
    }

    pub fn active_zone(&self) -> &str {
        self.zones
            .active
            .as_deref()
            .unwrap_or_else(|| self.initial_zone_id())
    }

    /// Every visited zone, including the active map, in lexical id order.
    pub fn visited_zones(&self) -> impl Iterator<Item = &str> {
        let mut ids: Vec<_> = self.zones.parked.keys().map(String::as_str).collect();
        let current = self.active_zone();
        ids.insert(ids.partition_point(|&id| id < current), current);
        ids.into_iter()
    }

    /// A parked map can have opened doors or other local changes. Inspect
    /// its actual boundary before attempting to enter it from another side.
    pub fn zone_map(&self, id: &str) -> Option<&Map<'a>> {
        if self.active_zone() == id {
            Some(self.map())
        } else {
            self.zones.parked.get(id).map(|zone| &zone.map)
        }
    }

    /// Cross a boundary at an explicit destination, even on a revisit.
    /// Check occupancy before registering items or removing a parked zone.
    pub fn enter_zone_at(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
    ) -> Result<()> {
        let (from, gait) = (self.elevation(), self.move_gait());
        self.place_in_zone(id, destination, arrival)?;
        self.moved_to(from, gait);
        Ok(())
    }

    /// Check occupancy on `id` (or `destination`) before registering items or
    /// removing a parked zone.
    fn ensure_open_landing(
        &self,
        id: &str,
        destination: Option<&Self>,
        arrival: Point,
    ) -> Result<()> {
        let (map, actors) = match destination {
            Some(world) => (world.map(), world.monsters()),
            None => {
                let zone = self
                    .zones
                    .parked
                    .get(id)
                    .with_context(|| format!("zone {id} has not been visited"))?;
                (&zone.map, zone.monsters.as_slice())
            }
        };
        ensure!(
            map.standing_cost(arrival).is_some()
                && !actors.iter().any(|actor| actor.position == arrival),
            "blocked frontier entrance {arrival:?}"
        );
        Ok(())
    }

    /// As [`World::enter_zone_at`] for an arrival that is no move of the
    /// survivor, such as a start, a teleport or a ride in a shaft.
    pub fn place_in_zone(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
    ) -> Result<()> {
        self.ensure_open_landing(id, destination.as_ref(), arrival)?;
        self.change_zone(id, destination, Some(arrival))
    }

    /// As [`World::place_in_zone`], recording explicit passage endpoints on
    /// the departed and arrived floors (used for ramps and mounted crossings).
    pub(in crate::world) fn place_crossing(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Point,
        from: Point,
        to: Point,
    ) -> Result<()> {
        self.ensure_open_landing(id, destination.as_ref(), arrival)?;
        self.transition(
            id,
            destination,
            Some(arrival),
            Some(Crossing {
                driver: None,
                deck: None,
                from,
                to,
            }),
        )
    }

    /// Walk onto a ramp square `target` and arrive on the same square of `id`.
    pub(in crate::world) fn place_via_ramp(&mut self, id: &str, target: Point) -> Result<()> {
        let (from, gait) = (self.elevation(), self.move_gait());
        self.place_crossing(id, None, target, target, target)?;
        self.moved_to(from, gait);
        Ok(())
    }

    /// Enter a newly generated map with Some(world), or resume a parked
    /// map with None. This swap is free. The client prices travel separately.
    /// A rejected transition never changes the clock, inventory or map.
    pub fn enter_zone(&mut self, id: &str, destination: Option<Self>) -> Result<()> {
        let (from, gait) = (self.elevation(), self.move_gait());
        self.change_zone(id, destination, None)?;
        self.moved_to(from, gait);
        Ok(())
    }

    /// Enter a zone without a move, as an import does while it builds.
    pub(in crate::world) fn change_zone(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Option<Point>,
    ) -> Result<()> {
        self.transition(id, destination, arrival, None)
    }

    /// Only a vehicle transfer may move the driver onto a reserved mount.
    pub(super) fn transition(
        &mut self,
        id: &str,
        destination: Option<Self>,
        arrival: Option<Point>,
        crossing: Option<Crossing>,
    ) -> Result<()> {
        let driver = crossing.and_then(|c| c.driver);
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
        ensure!(!self.is_riding(), "dismount first");
        ensure!(self.webbed() == 0, "escape the web first");
        ensure!(!self.grabbed(), "break the grab first");
        ensure!(!id.trim().is_empty(), "empty zone id");
        ensure!(id != self.active_zone(), "already in zone {id}");
        ensure!(
            self.active_explosives().is_empty(),
            "cannot leave an active explosive"
        );
        let landing = arrival
            .or_else(|| destination.as_ref().map(World::player))
            .or_else(|| self.zones.parked.get(id).map(|zone| zone.player))
            .with_context(|| format!("zone {id} has not been visited"))?;
        ensure!(
            self.npc_in_zone(id, landing).is_none(),
            "NPC blocking arrival"
        );
        ensure!(
            self.boarded_vehicle().map(|v| v.id) == driver
                && self.vehicle_in_zone(id, landing).map(|v| v.id)
                    == crossing.and_then(|c| c.deck).or(driver),
            "vehicle blocking transition"
        );
        // On foot one does not leave the map from a vehicle square. A drive
        // has already taken its vehicle away from here.
        ensure!(
            !self.in_wave(super::gates::VEH_ACCESS_DOORS)
                || crossing.is_some()
                || self.boarded_vehicle().is_some()
                // Over the side of an upper deck one goes down.
                || self
                    .vehicle_at(self.player)
                    .map_or(true, super::vehicles::Vehicle::is_upper_deck),
            "vehicle blocking transition"
        );
        let fresh = destination.is_some();
        let mut next = if let Some(new) = destination {
            ensure!(
                !self.zones.parked.contains_key(id),
                "zone {id} has already been visited"
            );
            ensure!(
                std::ptr::eq(self.map.catalog(), new.map.catalog()),
                "zone {id} belongs to another catalog"
            );
            ensure!(
                new.elapsed_moves == 0
                    && new.hp > 0
                    && new.community.is_none()
                    && new.fleet.is_none()
                    && new.zones.parked.is_empty()
                    && new.active_explosives().is_empty(),
                "expected a fresh map for zone {id}"
            );
            // The candidate map was populated before receiving the active
            // world's Lua hooks. Notify only for fresh arrivals, and delay
            // committing hook state until item registration succeeds.
            #[cfg(feature = "lua")]
            let new = {
                let mut initial = new;
                self.prepare_civilians(&mut initial, id, self.elapsed_moves)?;
                ensure!(
                    initial
                        .monsters()
                        .iter()
                        .all(|actor| actor.position != landing),
                    "civilian blocking arrival"
                );
                initial
            };
            #[cfg(feature = "lua")]
            let session = self.lua_entering_zone(id, &new)?;
            let mut new = new;
            if self.gun_wear && !new.gun_mods_enabled {
                new.prepare_gun_mods()?;
            }
            new.settle_found(self)?;
            let limit = self.quantity_limit();
            let ground = self.items.register_ground(new.items, limit)?;
            #[cfg(feature = "lua")]
            {
                self.lua_session = session;
            }
            Zone {
                ground,
                map: new.map,
                player: new.player,
                monsters: new.zombies,
                unplaced: new.unplaced_monsters,
                charger: new.charger,
                paused_at: self.elapsed_moves,
            }
        } else {
            let zone = self
                .zones
                .parked
                .remove(id)
                .with_context(|| format!("zone {id} has not been visited"))?;
            Arc::try_unwrap(zone).unwrap_or_else(|shared| (*shared).clone())
        };

        let gates = crossing
            .map(|c| (c.from, c.to))
            .or_else(|| arrival.map(|p| (self.player, p)));
        self.resume_food_temperature(&mut next.ground);
        self.remember_stairs(id, &next.map, gates);
        self.departing_pursuit(id, &next.map, gates);
        self.park_offscreen(id);

        next.resume_monster_clocks(self.elapsed_moves, self.layered_floors_enabled());
        let previous = Zone {
            map: replace(&mut self.map, next.map),
            player: replace(&mut self.player, landing),
            ground: self.items.change_ground(next.ground),
            monsters: replace(&mut self.zombies, next.monsters),
            unplaced: replace(&mut self.unplaced_monsters, next.unplaced),
            charger: replace(&mut self.charger, next.charger),
            paused_at: self.elapsed_moves,
        };
        let old = self
            .zones
            .active
            .replace(id.to_owned())
            .unwrap_or_else(|| "valley".to_owned());
        let departure = previous.player;
        self.zones.parked.insert(old.clone(), Arc::new(previous));
        self.welcome_distant_followers(id);
        self.enter_environment(&old, id, next.paused_at);
        self.enter_traps();
        self.enter_settlement(next.paused_at);
        self.refresh_vehicle_sight();
        self.sync_helm_senses(&old);
        self.change_senses_zone(&old, id);
        let stayed = self.monster_slots();
        self.advance_lifecycle(next.paused_at, true);
        self.settle_moods(next.paused_at, &stayed);
        self.enter_water();
        // BN marks the things of a faction when its ground is first made.
        if let Some((faction, a, b)) = self.map.territory().filter(|_| fresh) {
            self.own_ground(&faction, a, b);
        }
        self.haul_report = None;
        self.haul_rest = None;
        self.haul_across(&old, departure, driver.is_some());
        let climbed = self.level_of(&old) != self.level_of(id);
        self.grip_after_transition(climbed);
        self.observe();
        self.follow_across(&old, departure);
        self.follow_rescue_dogs(&old, departure);
        self.resolve_resident_webs();
        self.breed_on_return(next.paused_at);
        let hauled = self.haul_report.take();
        self.clear_action_feedback();
        self.haul_report = hauled;
        self.reset_aim();
        // Start placement can visit intermediate floors at zero cost.
        // Only a paid crossing steps on the landing square.
        if arrival.is_none() {
            self.search_traps();
        }
        Ok(())
    }
}
