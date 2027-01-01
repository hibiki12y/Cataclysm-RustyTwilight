//! Carried items that hold one living creature, as `iuse::capture_monster_act`
//! and `item::release_monster` of BN.
//!
//! A creature inside stays registered in the population of the zone where it
//! was caught. It leaves the map, but it is neither dead nor born, so the kill
//! count and the ownership of its gear do not change. `holds_animal` is the
//! question for everything that would consume, sell or take apart an item.
//! `contain`, `free` and `every_creature` are what other packages use.

use std::{collections::BTreeMap, sync::Arc};

use anyhow::{ensure, Context, Result};

use super::{gates, lifecycle::SlotRange, Monster, World};
use crate::{CreatureSize, Direction, MonsterAttitude, Point};

/// The BN action of a carrier in the hand.
pub(in crate::world) const CAPTURE: &str = "CAPTURE_MONSTER_ACT";
/// BN's moves for a creature that avoids the carrier. A catch or a release
/// costs nothing.
pub(in crate::world) const ESCAPE_MOVES: u32 = 100;

/// A creature inside a carried item. It is still registered in `zone`.
#[derive(Clone, Debug)]
pub(in crate::world) struct Occupant<'a> {
    pub zone: String,
    /// Elapsed moves at the catch.
    pub caught_at: u64,
    pub actor: Monster<'a>,
}

/// The occupied carriers by item id.
pub(in crate::world) type Carriers<'a> = Arc<BTreeMap<u64, Occupant<'a>>>;

/// Why a carrier cannot be used now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CarrierDenial {
    Mounted,
    NoCreature,
    TooBig,
    /// A job or a script counts the creature on its map.
    Bound,
    /// The full carrier would need the hand that holds the shield.
    TwoHanded,
    Conjured,
    NoRoom,
    QuestCage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CarrierOutcome {
    Caught,
    Escaped,
    Released,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CarrierReport {
    pub outcome: CarrierOutcome,
    pub item: u64,
    /// The name of the species.
    pub creature: String,
    /// BN moves, before the speed of the survivor.
    pub moves: u32,
}

/// One square that a carrier can act on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CarrierTarget {
    pub at: Point,
    /// The name of the species that is caught or set down.
    pub creature: String,
    /// The catch succeeds once in this many tries. `None` means certain.
    pub one_in: Option<u32>,
}

impl<'a> World<'a> {
    /// Old campaigns have no carrier. The population and the visitor table
    /// that the rules need come with the lifecycle and the advanced tactics.
    pub(in crate::world) fn carriers_possible(&self) -> bool {
        self.in_wave(gates::ANIMAL_CARRIER)
            && self.lifecycle_enabled()
            && self.advanced_tactics_enabled()
    }

    /// The creature in a carrier.
    pub fn carried_creature(&self, item: u64) -> Option<&Monster<'a>> {
        self.carriers.get(&item).map(|o| &o.actor)
    }

    /// Whether the item must not be consumed, sold or taken apart, because an
    /// animal lives in it.
    pub fn holds_animal(&self, item: u64) -> bool {
        self.caged_cat(item).is_some() || self.carriers.contains_key(&item)
    }

    /// The creatures of this world that are inside carriers.
    pub(in crate::world) fn contained_creatures(&self) -> impl Iterator<Item = &Monster<'a>> {
        self.carriers.values().map(|o| &o.actor)
    }

    /// The name of the species, as BN writes it in the messages.
    pub fn creature_name(&self, m: &Monster<'_>) -> String {
        self.monster_definition(m.kind)
            .map_or_else(|| m.kind.id().to_owned(), |def| def.name.clone())
    }

    pub(in crate::world) fn creature_size_of(&self, m: &Monster<'_>) -> CreatureSize {
        self.monster_definition(m.kind)
            .map_or(CreatureSize::Medium, |def| def.creature_size())
    }

    fn carrier_capacity(&self, item: u64) -> Option<CreatureSize> {
        let kind = self.kind_anywhere(item)?;
        self.item_definition(kind)?.creature_capacity
    }

    /// The weight of the body and of what it carries, BN's `get_weight` and
    /// `get_carried_weight`.
    pub(in crate::world) fn creature_weight(&self, m: &Monster<'_>) -> u64 {
        let body = self
            .monster_definition(m.kind)
            .map_or(0, |def| def.life.weight_mg);
        body.saturating_add(self.animal_gear_weight(m))
    }

    /// What the creatures in the items of one batch add to its mass.
    pub(in crate::world) fn occupant_weight(&self, first: u64, count: u16) -> u64 {
        if self.carriers.is_empty() {
            return 0;
        }
        self.carriers
            .range(first..first.saturating_add(u64::from(count)))
            .fold(0u64, |sum, (_, o)| {
                sum.saturating_add(self.creature_weight(&o.actor))
            })
    }

    /// A creature that a job, a place or a script counts on its map. BN lets
    /// any creature in; the saves of CRT would lose the job.
    pub(in crate::world) fn bound_creature(&self, m: &Monster<'_>) -> bool {
        let (home, slot) = self.monster_origin(m);
        let assigned = self
            .zone_map(home)
            .and_then(|map| map.assignment.as_ref())
            .is_some_and(|a| a.targets.contains(&slot));
        let quest = (SlotRange::Packs.start()..SlotRange::Visitors.start()).contains(&slot)
            || (SlotRange::Visitors.start()..SlotRange::Births.start()).contains(&slot)
                && m.mission_pet.is_none();
        #[cfg(feature = "lua")]
        let scripted = m
            .definition
            .is_some_and(|def| self.lua_session.as_ref().is_some_and(|s| s.handles_ai(def)));
        #[cfg(not(feature = "lua"))]
        let scripted = false;
        m.summon.is_some()
            || m.hub_turret
            || m.native.as_ref().is_some_and(|n| n.mission.is_some())
            || assigned
            || quest
            || scripted
            || m.kind.id().starts_with("mon_lua_")
            || self
                .animal_work
                .is_some_and(|work| work.slot == m.spawn_index)
    }

    /// BN `critter_at` finds no hallucination: the square is empty.
    pub(in crate::world) fn catchable(&self, m: &Monster<'_>) -> bool {
        !m.is_hallucination() && self.can_see_monster(m)
    }

    /// Why the empty carrier cannot take this creature.
    fn catch_refusal(&self, item: u64, m: &Monster<'_>) -> Option<CarrierDenial> {
        let capacity = self.carrier_capacity(item);
        if capacity.map_or(true, |most| self.creature_size_of(m) > most) {
            return Some(CarrierDenial::TooBig);
        }
        if self.bound_creature(m) {
            return Some(CarrierDenial::Bound);
        }
        let overweight = self.weapon_instance() == Some(item)
            && self.hands_restricted()
            && self.instance(item).is_some_and(|it| {
                let weight = self.dimensions(it).0;
                self.needs_two_hands(it, weight.saturating_add(self.creature_weight(m)))
            });
        overweight.then_some(CarrierDenial::TwoHanded)
    }

    /// Whether the creature could stand on an adjacent free square.
    pub(in crate::world) fn may_release(&self, m: &Monster<'_>, at: Point) -> bool {
        self.free_square(at)
            // BN's `will_move_to` minds sharp ground unless the creature attacks.
            && self.stands_on(m, at, m.attitude(self.player) != MonsterAttitude::Attack)
            && !(self.hazard_fields_enabled() && self.avoids_field_as(m, at, true))
    }

    pub(in crate::world) fn adjacent_squares(&self) -> impl Iterator<Item = Point> + '_ {
        Direction::ALL
            .into_iter()
            .filter_map(|d| self.player.neighbor(d))
            .filter(|&p| self.map.at(p).is_some())
    }

    pub(in crate::world) fn one_in(m: &Monster<'_>, friendly: bool) -> Option<u32> {
        let chance = u32::from(m.hp) * 10 / u32::from(m.max_hp().max(1));
        (!friendly && chance > 1).then_some(chance)
    }

    /// BN's `friendly != 0`, which includes friends for a time.
    pub(in crate::world) fn friend_now(&self, m: &Monster<'_>) -> bool {
        m.friendly_animal()
            || m.timers
                .friendly_until
                .is_some_and(|until| until > self.elapsed_moves)
    }

    /// The squares that one carried carrier can act on now: the creatures to
    /// catch, or the places for the one inside.
    pub fn carrier_targets(&self, item: u64) -> Result<Vec<CarrierTarget>, CarrierDenial> {
        if self.ridden_animal().is_some() {
            return Err(CarrierDenial::Mounted);
        }
        if self.caged_cat(item).is_some() || self.is_rescued_carrier(item) {
            return Err(CarrierDenial::QuestCage);
        }
        if self.conjured_seconds(item).is_some() {
            return Err(CarrierDenial::Conjured);
        }
        if let Some(inside) = self.carried_creature(item) {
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
        let mut targets = Vec::new();
        let mut refusals = Vec::new();
        for at in self.adjacent_squares() {
            let Some(m) = self
                .zombies
                .iter()
                .find(|m| m.position == at && self.catchable(m))
            else {
                continue;
            };
            match self.catch_refusal(item, m) {
                Some(why) => refusals.push(why),
                None => targets.push(CarrierTarget {
                    at,
                    creature: self.creature_name(m),
                    one_in: Self::one_in(m, self.friend_now(m)),
                }),
            }
        }
        if !targets.is_empty() {
            return Ok(targets);
        }
        Err([CarrierDenial::TwoHanded, CarrierDenial::Bound]
            .into_iter()
            .find(|why| refusals.contains(why))
            .or_else(|| refusals.first().copied())
            .unwrap_or(CarrierDenial::NoCreature))
    }

    /// Why one square is no target, for the message of a wrong choice.
    pub fn carrier_refusal(&self, item: u64, at: Point) -> Option<CarrierDenial> {
        let targets = self.carrier_targets(item);
        if targets.as_ref().is_ok_and(|t| t.iter().any(|t| t.at == at)) {
            return None;
        }
        if self.is_rescued_carrier(item) {
            return Some(CarrierDenial::QuestCage);
        }
        if self.carriers.contains_key(&item) {
            return Some(CarrierDenial::NoRoom);
        }
        let creature = self
            .adjacent_squares()
            .any(|p| p == at)
            .then(|| {
                self.zombies
                    .iter()
                    .find(|m| m.position == at && self.catchable(m))
            })
            .flatten();
        match (targets, creature) {
            (Err(why @ (CarrierDenial::Mounted | CarrierDenial::QuestCage)), _)
            | (Err(why @ CarrierDenial::Conjured), _) => Some(why),
            (_, Some(m)) => self.catch_refusal(item, m),
            _ => Some(CarrierDenial::NoCreature),
        }
    }

    /// Use one carrier on an adjacent square: catch the creature there, or set
    /// the one inside down on it. A refusal changes nothing.
    pub fn use_item_at(&mut self, item: u64, slot: usize, at: Point) -> Result<CarrierReport> {
        ensure!(self.hp > 0, "only the living use items");
        ensure!(
            !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "stop the vehicle first"
        );
        let instance = self.instance(item).context("no such item")?;
        ensure!(instance.position.is_none(), "pick the item up first");
        let carrier = self
            .item_definition(instance.kind)
            .and_then(|def| def.uses.values().nth(slot))
            .is_some_and(|action| action.action == CAPTURE);
        ensure!(
            carrier && self.carriers_possible(),
            "the item has no such action"
        );
        if let Some(why) = self.carrier_refusal(item, at) {
            anyhow::bail!("the carrier cannot be used there: {why:?}");
        }
        let mut next = self.clone();
        let report = next.use_carrier(item, at)?;
        *self = next;
        Ok(report)
    }

    /// The square is one of `carrier_targets`.
    fn use_carrier(&mut self, item: u64, at: Point) -> Result<CarrierReport> {
        let (outcome, creature) = if let Some(inside) = self.carried_creature(item) {
            let creature = self.creature_name(inside);
            self.free(item, at)?;
            (CarrierOutcome::Released, creature)
        } else {
            let index = self
                .zombies
                .iter()
                .position(|m| m.position == at)
                .context("no creature there")?;
            let m = &self.zombies[index];
            let creature = self.creature_name(m);
            let caught = Self::one_in(m, self.friend_now(m)).map_or(true, |chance| {
                self.lifecycle_rolls(m.spawn_index, self.elapsed_moves, b"capture")
                    .below(u64::from(chance))
                    == 0
            });
            if caught {
                self.contain(index, item)?;
                (CarrierOutcome::Caught, creature)
            } else {
                (CarrierOutcome::Escaped, creature)
            }
        };
        let moves = if outcome == CarrierOutcome::Escaped {
            self.work(self.elapsed_cost(ESCAPE_MOVES))?;
            ESCAPE_MOVES
        } else {
            self.reset_aim();
            self.clear_action_feedback();
            self.invalidate_visibility();
            self.observe();
            0
        };
        Ok(CarrierReport {
            outcome,
            item,
            creature,
            moves,
        })
    }

    /// Put a creature of the active map into an empty carrier. No corpse, no
    /// loot, no kill. The checks of the use belong to the caller.
    pub(in crate::world) fn contain(&mut self, index: usize, item: u64) -> Result<()> {
        ensure!(
            index < self.zombies.len() && !self.carriers.contains_key(&item),
            "the carrier cannot take a creature"
        );
        // An occupied unit is a batch of its own.
        ensure!(self.items.set_apart(item), "no such carrier");
        let mut actor = self.zombies.remove(index);
        actor.clear_pursuit();
        if let Some(play) = &mut actor.timers.pet_play {
            if play.unfinished() {
                play.paused = true;
            }
        }
        let occupant = Occupant {
            zone: self.active_zone().to_owned(),
            caught_at: self.elapsed_moves,
            actor,
        };
        Arc::make_mut(&mut self.carriers).insert(item, occupant);
        Ok(())
    }

    /// Set the creature of a carrier down on a free square of the active map.
    /// The time inside does not count for its effects and waits.
    pub(in crate::world) fn free(&mut self, item: u64, at: Point) -> Result<()> {
        let occupant = Arc::make_mut(&mut self.carriers)
            .remove(&item)
            .context("empty carrier")?;
        let Occupant {
            zone,
            caught_at,
            mut actor,
        } = occupant;
        let inside = self.elapsed_moves.saturating_sub(caught_at);
        actor.timers.postpone(caught_at, inside);
        if zone != self.active_zone() {
            let here = self.active_zone().to_owned();
            let old_slot = actor.spawn_index;
            self.lifecycle
                .as_mut()
                .context("missing population")?
                .migrate(&zone, &here, &mut actor);
            self.move_drop_state(&zone, old_slot, &here, actor.spawn_index);
        }
        actor.position = at;
        let index = self
            .zombies
            .partition_point(|m| m.spawn_index < actor.spawn_index);
        self.zombies.insert(index, actor);
        Ok(())
    }

    /// Set the creature down next to the survivor, without time or a draw.
    /// False means that there is no room for it.
    pub(in crate::world) fn escape(&mut self, item: u64) -> bool {
        let Some(inside) = self.carried_creature(item) else {
            return false;
        };
        let at = self
            .adjacent_squares()
            .find(|&p| self.may_release(inside, p));
        let Some(at) = at else {
            return false;
        };
        let mut next = self.clone();
        if next.free(item, at).is_err() {
            return false;
        }
        next.invalidate_visibility();
        *self = next;
        true
    }

    /// Ask before a blow destroys a carrier. A creature that cannot get out
    /// keeps the carrier together. BN loses the creature with the item.
    pub(in crate::world) fn release_before_breaking(&mut self, item: u64) -> bool {
        if self.is_rescued_carrier(item) {
            return false;
        }
        if let Some((uid, _)) = self.caged_cat(item) {
            return self.spill_caged_cat(uid).is_some();
        }
        !self.carriers.contains_key(&item) || self.escape(item)
    }

    /// The number after the contained creatures of the active zone, so that a
    /// new creature never takes the number of one inside a carrier.
    pub(in crate::world) fn after_contained_slot(&self) -> usize {
        self.carriers
            .values()
            .filter(|o| {
                o.zone == self.active_zone() && o.actor.spawn_index < SlotRange::Births.start()
            })
            .map(|o| o.actor.spawn_index + 1)
            .max()
            .unwrap_or(0)
    }

    /// Refuse carriers that play cannot reach. An item that no longer exists
    /// took its creature with it, as in BN.
    pub(in crate::world) fn validate_carriers(&self) -> Result<()> {
        ensure!(
            self.carriers.is_empty() || self.carriers_possible(),
            "creature in a carrier without its rules"
        );
        for (&item, occupant) in self.carriers.iter() {
            ensure!(
                item > 0 && item <= self.items.last_id,
                "unknown carrier item"
            );
            let actor = &occupant.actor;
            ensure!(
                actor.summon.is_none()
                    && !actor.native.as_ref().is_some_and(|n| n.mission.is_some()),
                "invalid creature in a carrier"
            );
            if self.kind_anywhere(item).is_none() {
                continue;
            }
            ensure!(
                self.carrier_capacity(item)
                    .is_some_and(|most| self.creature_size_of(actor) <= most),
                "creature does not fit its carrier"
            );
            ensure!(self.items.stands_alone(item), "stacked occupied carrier");
            ensure!(
                self.conjured_seconds(item).is_none() && self.caged_cat(item).is_none(),
                "carrier holds two things"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
