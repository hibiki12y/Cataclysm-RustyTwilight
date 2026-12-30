//! Bodies that a BN save left on the ground.
//!
//! BN keeps a body as an item with the species inside. When a game starts,
//! each one leaves the ground and becomes a [`Body`] of its map, so that it
//! rots, is pulped, butchered or rises like the bodies of this game. A body
//! that rises is an ordinary birth from then on, and its record only names
//! the creature. Thus one of them is there at a time, never both.

use super::{
    births::{BirthCause, Newborn},
    distance,
    offspring::Side,
    Carved, Corpse, Lifecycle, Monster, Population, SlotRange, World, MOVES_PER_TURN,
};
use crate::world::{
    bionics::{marked_volume, whole_water},
    gates,
};
use crate::{
    character::CorpseState, fingerprint::Fingerprint, random::Random, MonsterDefinition, Point,
    SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The rule wave that brought these bodies.
const WAVE: u16 = 2;
/// BN looks at a body on the ground once in so many turns.
const CHECK: u64 = 601;
/// The default of BN's option REVIVIFICATION_FREQUENCY. A body can rise after
/// so many hours, with a chance of one in so many at each look. After twice
/// the time it does.
const FREQUENCY: u64 = 6;
/// A singed body can fail to rise at each look. Give up in the end.
const MAX_CHECKS: u64 = 4096;
/// BN's revive_corpse leaves a creature lying for five turns.
const DOWN: u64 = 5 * MOVES_PER_TURN as u64;
const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Body {
    /// What the BN save says. A load compares this with that save.
    pub(super) found: CorpseState,
    position: Point,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) remains: Option<Corpse>,
    /// Where construction moved the body to. Older games move none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) shifted: Option<Point>,
    /// The number of the creature that got up from here.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    risen: Option<usize>,
}

/// BN weakens a creature by the damage to its body, in four steps. Fire takes
/// more of its health, but that is no part of its shape.
pub(super) static RISEN: [BirthCause; 4] = [
    risen::<0>("imported_corpse"),
    risen::<1>("imported_corpse_scratched"),
    risen::<2>("imported_corpse_torn"),
    risen::<3>("imported_corpse_mangled"),
];

const fn risen<const LEVEL: u8>(name: &'static str) -> BirthCause {
    BirthCause {
        name,
        wave: WAVE,
        body_only: false,
        allows: |data, birth| {
            birth.maker.is_none()
                && birth.side == Side::Wild
                && data.monster_definition(&birth.kind).is_some_and(rises)
        },
        shape: |actor, _| weaken(actor, LEVEL),
    }
}

fn rises(def: &MonsterDefinition) -> bool {
    def.flags.contains("REVIVES")
}

/// monster::init_from_item, without what fire has done.
fn weaken(actor: &mut Monster<'_>, level: u8) {
    // Its first death already left these on the ground.
    actor.loot.clear();
    actor.held.clear();
    let Some(def) = actor.definition else { return };
    if !def.flags.contains("REVIVES_HEALTHY") {
        actor.hp = health(def, level).max(1);
        actor.stats.speed = (f64::from(def.speed) * 0.8) as u16 / (u16::from(level) + 1);
    }
}

fn health(def: &MonsterDefinition, level: u8) -> u16 {
    (f64::from(def.hp) * 0.7) as u16 / (u16::from(level) + 1)
}

/// The water record of an imported body: what BN wrote down, or the smaller
/// amount of a butchered one.
fn water_of(state: &CorpseState, def: &MonsterDefinition) -> Option<u16> {
    let ml = marked_volume(def.volume_ml, |mark| state.marked(mark));
    state
        .water_left
        .or_else(|| (ml != def.volume_ml).then(|| whole_water(ml)))
}

/// How much later a body rises that fire has fed on, and how many quarter
/// liters it has, as BN counts them.
fn singed(state: &CorpseState, def: &MonsterDefinition) -> (u64, u64) {
    let ml = state.share(def.volume_ml);
    let hours = f64::from(state.burnt) / (ml as f64 / 250.).max(1.);
    (hours as u64, ml / 250)
}

/// Moves until the body gets up, or None if it never does.
fn due(state: &CorpseState, def: &MonsterDefinition, mut rolls: Random) -> Option<u64> {
    let cut = ["FIELD_DRESS", "FIELD_DRESS_FAILED", "QUARTERED", "SKINNED"];
    if !rises(def)
        || def.hp == 0
        || def.attack_cost == 0
        || state.pulped()
        || cut.iter().any(|mark| state.marked(mark))
        || u32::from(health(def, state.damage_level())) <= state.burnt
    {
        return None;
    }
    let steps = u64::from(state.damage_level()) + 1;
    let (delay, bulk) = singed(state, def);
    // The place in BN's queue of active items decides on the first look.
    let first = 1 + rolls.below(CHECK);
    let earliest = (FREQUENCY * steps + delay) * 3600;
    let age = u64::from(state.age);
    let skipped = earliest.saturating_sub(age + first).div_ceil(CHECK);
    (skipped..skipped + MAX_CHECKS)
        .map(|n| first + n * CHECK)
        .find(|at| {
            let hours = ((age + at) / 3600 - delay) / steps;
            (hours >= 2 * FREQUENCY || rolls.below(FREQUENCY) == 0)
                && rolls.below(bulk + 1) > u64::from(state.burnt)
        })
        .map(|at| at * SECOND)
}

impl Population {
    fn imported(&self, slot: usize) -> Option<&Body> {
        self.bodies
            .get(slot.checked_sub(SlotRange::Bodies.start())?)
    }

    /// Whether a body from the BN save still lies on this square.
    pub(super) fn imported_body_at(&self, at: Point) -> bool {
        let mut remains = self.bodies.iter().filter_map(|b| b.remains.as_ref());
        remains.any(|body| body.position == at)
    }

    /// What the BN save said about the body `slot`.
    pub(super) fn found_state(&self, slot: usize) -> Option<&CorpseState> {
        self.imported(slot).map(|body| &body.found)
    }

    pub(super) fn imported_remains(&mut self, slot: usize) -> Option<&mut Option<Corpse>> {
        let index = slot.checked_sub(SlotRange::Bodies.start())?;
        Some(&mut self.bodies.get_mut(index)?.remains)
    }

    /// Whether the BN save left the body `slot` of this species, which had
    /// not risen yet at `seen`.
    pub(super) fn imported_body(
        &self,
        slot: usize,
        (died, seen): (u64, u64),
        monster: &str,
    ) -> bool {
        self.imported(slot).is_some_and(|body| {
            let rose = body.risen.and_then(|young| self.recorded_birth(young));
            died == 0 && body.found.monster == monster && rose.map_or(true, |at| seen <= at)
        })
    }

    /// Compare the bodies of a save with those of the BN save it started
    /// from. `world` has the clock of the save and `fresh` its first moment.
    pub(super) fn check_bodies(
        &self,
        world: &World<'_>,
        saved: &Lifecycle,
        fresh: &[Body],
    ) -> Result<()> {
        ensure!(self.bodies.len() == fresh.len(), "missing or extra bodies");
        let mut creatures = BTreeSet::new();
        for (body, first) in self.bodies.iter().zip(fresh) {
            ensure!(
                body.found == first.found && body.position == first.position,
                "a body changed its origin"
            );
            let before = first.remains.as_ref().context("a body without remains")?;
            // Only finished construction moves a body.
            let moved = world.settlement_enabled()
                && world.in_wave(crate::world::gates::ITEMS_DECONSTRUCTION_CONDITIONS);
            ensure!(
                body.shifted.map_or(true, |_| moved),
                "a body changed its place"
            );
            match (&body.remains, body.risen) {
                (Some(now), None) => check_remains(now, before, world, saved, body.shifted)?,
                (None, Some(slot)) => {
                    let birth = slot
                        .checked_sub(SlotRange::Births.start())
                        .and_then(|index| self.births.get(index))
                        .context("no creature rose from a body")?;
                    ensure!(
                        birth.cause == RISEN[usize::from(body.found.damage_level()).min(3)].name
                            && birth.kind == body.found.monster
                            && birth.position == body.shifted.unwrap_or(body.position)
                            && before.revive_at.is_some_and(|due| due <= birth.at)
                            && creatures.insert(slot),
                        "another creature rose from a body"
                    );
                }
                (None, None) => ensure!(world.elapsed_moves > 0, "a body is gone too early"),
                (Some(_), Some(_)) => anyhow::bail!("a body lies beside its own creature"),
            }
        }
        let risen = |cause: &str| RISEN.iter().any(|c| c.name == cause);
        ensure!(
            self.births.iter().filter(|b| risen(&b.cause)).count() == creatures.len(),
            "a creature rose without a body"
        );
        Ok(())
    }
}

impl World<'_> {
    /// A moved body lies on the map of its own floor. The floors are restored
    /// after the lifecycle records, so a load asks this at its end.
    pub(in crate::world) fn check_shifted_bodies(&self) -> Result<()> {
        let zones = self.lifecycle.iter().flat_map(|l| &l.zones);
        for (zone, population) in zones {
            for place in population.bodies.iter().filter_map(|b| b.shifted) {
                // A save without zones has one map.
                let map = self.zone_map(zone).unwrap_or(self.map());
                ensure!(map.at(place).is_some(), "a body changed its place");
            }
        }
        Ok(())
    }
}

fn check_remains(
    now: &Corpse,
    before: &Corpse,
    world: &World<'_>,
    saved: &Lifecycle,
    shifted: Option<Point>,
) -> Result<()> {
    let cut = world.butchery_methods_enabled()
        && now.carved.follows(&before.carved, world.elapsed_moves)
        && now.carved.check(now.died_at, world.elapsed_moves);
    let carved = if cut { &now.carved } else { &before.carved };
    let expected = Corpse {
        position: shifted.unwrap_or(before.position),
        pulped: now.pulped,
        revive_at: before
            .revive_at
            .filter(|_| !now.pulped && carved.is_empty()),
        carved: carved.clone(),
        // Pulping is the only change of the damage after the start.
        damage: if now.pulped && saved.yield_rules.is_some() {
            4000
        } else {
            before.damage
        },
        age_seconds: now.age_seconds,
        rot_remainder: now.rot_remainder,
        water_left: now.water_left,
        burnt: now.burnt,
        zlave: now.zlave,
        ..before.clone()
    };
    // Only an implant takes water, and it takes some each time it is recorded.
    let whole = world
        .map
        .catalog()
        .monster_definition(&before.monster)
        .map_or(0, |d| whole_water(d.volume_ml));
    ensure!(
        now.water_left == before.water_left
            || world.in_wave(gates::SM_BIONIC_SURVIVAL)
                && now
                    .water_left
                    .is_some_and(|n| n > 0 && n < before.water_left.unwrap_or(whole)),
        "invalid water in a body"
    );
    ensure!(
        *now == expected && (now.pulped || !before.pulped),
        "a body changed"
    );
    let grown = match (now.exact_age(), before.exact_age()) {
        (Some(now), Some(before)) => now.checked_sub(before),
        (None, None) => (now.rot_remainder == 0).then_some(0),
        _ => None,
    };
    let rots = before.age_seconds.is_some() && saved.decay_rules.is_some();
    let elapsed = world.elapsed_moves;
    let options = world.fastest_rot_options();
    let hottest =
        u128::from(options.rot_rate(crate::FoodStorage::Ambient.at(41., false).rot_per_hour));
    ensure!(
        u128::from(now.rot_remainder) < now.remainder_limit()
            && grown.is_some_and(|n| match (rots, world.food_temperature_enabled()) {
                (false, _) => n == 0,
                (true, false) => n == now.most_rot(0, elapsed, options.rot_rate(3600).into()),
                (true, true) => n <= now.most_rot(0, elapsed, hottest),
            })
            // What had rotted away in BN goes with the first moment here.
            && (!rots || elapsed == 0 || !now.rotted_away()),
        "invalid age of a body"
    );
    Ok(())
}

impl World<'_> {
    /// Take the bodies of the BN save from the ground of this map. Only a new
    /// game does this, and a load does it again to know how it started. The
    /// contents of a body lie beside it already.
    pub(super) fn adopt_bodies(&mut self, seed: u64, yields: bool, cuts: bool) -> Vec<Body> {
        if !self.in_wave(WAVE) || self.elapsed_moves != 0 {
            return Vec::new();
        }
        let data = self.map.catalog();
        let mut found: Vec<_> = self
            .instances()
            .filter_map(|item| {
                let state = self.item_state(item.id)?.corpse.clone()?;
                let def = data.monster_definition(&state.monster)?;
                // A mission can want this very object.
                let wanted = self.items.native_tags.contains_key(&item.id);
                (!wanted).then_some((item.id, item.position?, state, def))
            })
            .collect();
        found.sort_unstable_by_key(|&(id, ..)| id);
        let water = self.in_wave(gates::SM_BIONIC_SURVIVAL);
        let zombify = self.zombify_corpses_enabled();
        let body_target = self.items.imported_targets.body;
        let zone = self.active_zone().to_owned();
        let mut target_slot = None;
        let bodies = (SlotRange::Bodies.start()..)
            .zip(found)
            .map(|(slot, (id, position, state, def))| {
                if body_target == Some(id) {
                    target_slot = Some(slot);
                }
                let mut state = state;
                // A part of the identity and the dice, which an import of an
                // older game must not see.
                if !yields {
                    state.marks.remove("BLED");
                }
                self.dismiss_item(id);
                let mut key = Fingerprint::new();
                key.record(&("imported corpse", seed, &zone, slot, &state))
                    .expect("body identity");
                let enabled = data.spawn_enabled(SpawnKind::Monster, &def.id);
                let remains = Corpse {
                    slot,
                    monster: state.monster.clone(),
                    position,
                    died_at: 0,
                    revive_at: due(&state, def, Random(key.finish())).filter(|_| enabled),
                    pulped: state.pulped(),
                    // BN's GIBBED can sit on any damage, and counts too.
                    damage: match (yields, state.pulped()) {
                        (false, _) => 0,
                        (true, true) => 4000,
                        (true, false) => state.damage as u16,
                    },
                    gibbed: yields && state.marked("GIBBED"),
                    age_seconds: (data.corpse_shelf_seconds(def) > 0)
                        .then_some(u64::from(state.rot)),
                    rot_remainder: 0,
                    carved: if cuts {
                        Carved::found(&state)
                    } else {
                        Carved::default()
                    },
                    water_left: water.then(|| water_of(&state, def)).flatten(),
                    zlave: None,
                    burnt: if zombify { state.burnt } else { 0 },
                };
                Body {
                    shifted: None,
                    found: state,
                    position,
                    remains: Some(remains),
                    risen: None,
                }
            })
            .collect();
        if let Some(slot) = target_slot {
            self.items.imported_targets.slot = Some(slot);
        }
        bodies
    }

    /// What cutting has left of the weight of the creature.
    pub(super) fn body_share(&self, slot: usize, whole: u64) -> u64 {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(self.active_zone())?.imported(slot))
            .map_or(whole, |body| body.found.share(whole))
    }

    /// Let every body rise whose time has come and that has room.
    pub(super) fn raise_imported(&mut self) {
        let bodies = |world: &Self| -> Vec<Body> {
            let zone = world.lifecycle.as_ref();
            let zone = zone.and_then(|s| s.zones.get(world.active_zone()));
            let now = world.elapsed_moves;
            let ready = |b: &&Body| {
                let at = b.remains.as_ref().and_then(|c| c.revive_at);
                at.is_some_and(|at| at <= now)
            };
            zone.map_or_else(Vec::new, |z| {
                z.bodies.iter().filter(ready).cloned().collect()
            })
        };
        for body in bodies(self) {
            let slot = body.remains.as_ref().expect("a ready body").slot;
            if let Some(young) = self.raise_body(&body) {
                let zone = self.active_zone().to_owned();
                let zones = &mut self.lifecycle.as_mut().expect("body record").zones;
                let list =
                    &mut std::sync::Arc::make_mut(zones.get_mut(&zone).expect("body record"))
                        .bodies;
                let record = &mut list[slot - SlotRange::Bodies.start()];
                record.remains = None;
                record.risen = Some(young);
            }
        }
    }

    fn raise_body(&mut self, body: &Body) -> Option<usize> {
        // Where it lies now. In older games no body moves.
        let at = body.remains.as_ref().map_or(body.position, |c| c.position);
        let state = &body.found;
        let def = self.map.catalog().monster_definition(&state.monster)?;
        // Someone hid this body to surprise the survivor.
        let waits = state.marked("REVIVE_SPECIAL") || def.flags.contains("REVIVE_SPECIAL");
        if !self.room_to_rise(at, def) || waits && distance(self.player, at) > 3 {
            return None;
        }
        let cause = &RISEN[usize::from(state.damage_level()).min(3)];
        let young = Newborn {
            kind: &state.monster,
            maker: None,
            side: Side::Wild,
            position: at,
        };
        let slot = self.give_birth(cause, young).ok()?;
        let down = self.advanced_tactics_enabled();
        let until = self.elapsed_moves + DOWN;
        let cut = body.remains.as_ref().and_then(|c| c.zlave);
        let thrall =
            self.in_wave(crate::world::gates::ZOMBIE_THRALLS) && cut == Some(super::Zlave::Bound);
        let index = self
            .zombies
            .binary_search_by_key(&slot, |m| m.spawn_index)
            .ok()?;
        let actor = &mut self.zombies[index];
        // A body that was cut for this rises as a slave.
        actor.timers.thrall = thrall;
        if !def.flags.contains("REVIVES_HEALTHY") {
            actor.hp = actor.hp.saturating_sub(state.burnt as u16).max(1);
        }
        if down {
            actor.timers.down_until = until;
        }
        self.note_rising(at, def);
        Some(slot)
    }
}
