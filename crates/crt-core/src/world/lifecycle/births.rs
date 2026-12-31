//! Permanent creatures that appear during play, and what became of a body.
//!
//! A save never supplies stats, equipment or a new species for either. It
//! names a cause from the tables below and the moment, and the creature is
//! built again from the catalog. A new cause is a constant beside its own
//! rule and one line in [`BIRTHS`] or [`BODIES`].

use super::{
    imported,
    offspring::{Offspring, Side},
    Fate, Monster, Population, World, DAY,
};
use crate::{
    catalog::CorpseRules, fingerprint::Fingerprint, Catalog, MonsterDefinition, Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, iter::Peekable, slice::Iter};

/// Who hands out a spawn number. Turn order follows the number, and a save
/// finds the origin of a creature by it, so the ranges may never move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum SlotRange {
    /// Placed with the map. A late ordinary spawn takes the number after the
    /// last one in use, which can lie in the range of a mission.
    Map,
    /// Monsters of an accepted job, a block for each job and offer.
    Packs,
    /// Cats that were in a cage when their BN save was imported.
    CagedCats,
    /// The zombie horde of an accepted job, a block for each offer.
    Hordes,
    /// Came from another map. An ordinary late spawn may follow it here.
    Visitors,
    /// Every cause in [`BIRTHS`].
    Births,
    Spores,
    Robots,
    Offspring,
    /// Animals given as a mission reward.
    Gifts,
    /// Defenders of a security terminal.
    Guards,
    /// Temporary creatures outside the population.
    Summons,
    /// Bodies from a BN save. A body has the number of its creature, and
    /// here the creature is not known. One that rises is a birth.
    Bodies,
}

/// The first number of each range. It ends where the next one starts.
const RANGES: [(SlotRange, usize); 13] = [
    // A native area has at most 120x120 ordinary spawns.
    (SlotRange::Map, 0),
    (SlotRange::Packs, 1 << 20),
    (SlotRange::CagedCats, (1 << 21) - 16_384),
    (SlotRange::Hordes, 1 << 21),
    // A legal snapshot has at most 2^22 squares with one spawn on each.
    (SlotRange::Visitors, 1 << 22),
    (SlotRange::Births, 1 << 23),
    (SlotRange::Spores, 1 << 27),
    // A dose of fungicide releases at most eight spores.
    (SlotRange::Robots, (1 << 27) + 8),
    (SlotRange::Offspring, (1 << 27) + (1 << 26)),
    (SlotRange::Gifts, 1 << 28),
    (SlotRange::Guards, 1 << 29),
    (SlotRange::Summons, 1 << 30),
    (SlotRange::Bodies, 1 << 31),
];

const _: () = {
    let mut i = 0;
    while i < RANGES.len() {
        assert!(RANGES[i].0 as usize == i, "ranges out of order");
        assert!(i == 0 || RANGES[i - 1].1 < RANGES[i].1, "empty range");
        i += 1;
    }
};

impl SlotRange {
    pub(in crate::world) const fn start(self) -> usize {
        RANGES[self as usize].1
    }

    /// How many numbers a range before the last one holds.
    pub(in crate::world) const fn size(self) -> usize {
        RANGES[self as usize + 1].1 - self.start()
    }

    pub(in crate::world) fn of(slot: usize) -> Self {
        let next = RANGES.partition_point(|&(_, first)| first <= slot);
        RANGES[next - 1].0
    }

    /// Whether a rebuilt creature has the marks of its range. A cause that
    /// used the numbers of another one would change after the next load.
    /// Mission monsters have no mark, so the mission checks their numbers
    /// when it builds them, for play and for a load alike.
    pub(super) fn check(slot: usize, actor: &Monster<'_>) -> Result<()> {
        let range = Self::of(slot);
        ensure!(
            !matches!(range, Self::Summons | Self::Bodies)
                && actor.offspring.is_some() == matches!(range, Self::Births | Self::Offspring)
                && actor.deployed.is_some() == (range == Self::Robots)
                && actor.mission_pet.is_some() == (range == Self::Gifts),
            "creature {slot} has the number of another origin"
        );
        Ok(())
    }
}

/// One reason for a new permanent creature.
pub(in crate::world) struct BirthCause {
    /// Written to saves, so it may never change.
    pub(in crate::world) name: &'static str,
    /// The rule wave that brought it.
    pub(in crate::world) wave: u16,
    /// The creature was never alive here: only its body is laid, on any map
    /// that was visited, also one that is closed.
    pub(in crate::world) body_only: bool,
    /// Whether this cause can produce the creature, its side and its maker.
    pub(in crate::world) allows: fn(&Catalog, &Birth) -> bool,
    /// What sets the newborn apart from its species, such as missing loot.
    pub(in crate::world) shape: fn(&mut Monster<'_>, &Birth),
}

/// A basic zombie spawned by the tutorial's weapon or firearm lessons.
static TUTORIAL_ZOMBIE: BirthCause = BirthCause {
    name: "tutorial_zombie",
    wave: crate::world::gates::MISC_TUTORIAL,
    body_only: false,
    allows: |_, birth| {
        birth.maker.is_none() && birth.side == Side::Wild && birth.kind == "mon_zombie"
    },
    shape: |_, _| {},
};

/// Permanent birth cause for creatures spawned aboard multi-deck ships.
static SHIP_CREW: BirthCause = BirthCause {
    name: "ship_crew",
    wave: crate::world::gates::W_FLOATING_CARGO_SHIP,
    body_only: false,
    allows: |data, birth| {
        birth.maker.is_none()
            && birth.side == Side::Wild
            && data.monster_definition(&birth.kind).is_some()
    },
    shape: |_, _| {},
};

/// Every cause of a permanent birth without a record of its own.
static BIRTHS: &[&BirthCause] = &[
    &super::spores::AGAIN,
    &crate::world::timed_events::robots::ROBOT_RESPONSE,
    &crate::world::timed_events::temple::TEMPLE_SPAWN_CAUSE,
    &crate::world::worksite::alien::GUARD,
    &crate::world::worksite::dig::EXHUMED,
    &crate::world::worksite::machines::HATCHED,
    &crate::world::console::CONSOLE_FAILURE,
    &crate::world::console::AMIGARA_HORROR,
    &crate::world::console::CASCADE_BIRTH,
    &imported::RISEN[0],
    &imported::RISEN[1],
    &imported::RISEN[2],
    &imported::RISEN[3],
    &super::breeding::LITTER,
    &crate::world::consumption::marloss::MARLOSS_SPORE,
    &crate::world::fishing::CATCH,
    &crate::world::tactics::DEPLOY_BIRTH,
    &crate::world::tactics::bosses::DARKMAN_SHADOW,
    &crate::world::tactics::bosses::BREATHE_SPAWN,
    &crate::world::traps::SHADOW,
    &crate::world::traps::SHADOW_SNAKE,
    &crate::world::tactics::uncanny::TINDALOS_AFTERIMAGE,
    &crate::world::tactics::uncanny::FLESH_TENDRIL_SPAWN,
    &crate::world::mutations::powers::SLIMESPRING,
    &crate::world::devices::CORRUPTED_FILE_SPAWN,
    &crate::world::items::uses::devices::DEVICE_PET,
    &crate::world::items::relics::ARTIFACT_SUMMON,
    &crate::world::items::relics::ARTIFACT_SHADOW,
    &crate::world::tactics::swarm::SWARM_SPAWN,
    &crate::world::tactics::spellcasting::SPELL_BROOD,
    &crate::world::tactics::plants::GROW_VINE_BIRTH,
    &crate::world::tactics::fungi::FUNGAL_SPORE,
    &crate::world::tactics::fungi::FUNGAL_WALL,
    &crate::world::tactics::fungi::FUNGAL_YOUNG,
    &crate::world::tactics::fungi::FUNGAL_HEDGEROW,
    &crate::world::tactics::fungi::FUNGAL_TENDRIL,
    &SHIP_CREW,
    &TUTORIAL_ZOMBIE,
    #[cfg(test)]
    &tests::NEST,
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Birth {
    pub(super) at: u64,
    pub(super) cause: Cow<'static, str>,
    pub(in crate::world) kind: String,
    /// Species of the creature that made this one. A species stays true
    /// when the maker has grown up, left the map or was only summoned.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(in crate::world) maker: Option<String>,
    pub(in crate::world) side: Side,
    pub(super) position: Point,
}

impl Birth {
    fn body_only(&self) -> bool {
        BIRTHS.iter().any(|c| c.name == self.cause && c.body_only)
    }

    /// Build the newborn. Position and time are those of the birth, not of
    /// a creature that has moved since.
    pub(super) fn template<'a>(
        &self,
        world: &World<'a>,
        zone: &str,
        slot: usize,
    ) -> Result<Monster<'a>> {
        let cause = BIRTHS
            .iter()
            .find(|c| c.name == self.cause)
            .context("unknown birth cause")?;
        ensure!(world.in_wave(cause.wave), "birth without its rules");
        let data = world.map.catalog();
        let def = data
            .monster_definition(&self.kind)
            .context("unknown newborn")?;
        ensure!(
            def.hp > 0
                && def.attack_cost > 0
                && data.spawn_enabled(SpawnKind::Monster, &def.id)
                && !matches!(self.side, Side::Truce(until) if until <= self.at)
                && (cause.allows)(data, self),
            "impossible birth"
        );
        let seed = world.lifecycle.as_ref().context("missing lifecycle")?.seed;
        let mut hash = Fingerprint::new();
        hash.record(&("birth", seed, zone, slot, self))?;
        let source = hash.finish();
        let mut actor = Monster::spawned(slot, self.position, def, data, source)?;
        let origin = Offspring {
            side: self.side,
            born_at: self.at,
            source,
            pet: false,
        };
        actor.offspring = Some(origin);
        actor.timers.friendly_until = origin.truce();
        (cause.shape)(&mut actor, self);
        Ok(actor)
    }
}

/// The creature to add. The caller has chosen the square.
pub(in crate::world) struct Newborn<'b> {
    pub(in crate::world) kind: &'b str,
    pub(in crate::world) maker: Option<&'b str>,
    pub(in crate::world) side: Side,
    pub(in crate::world) position: Point,
}

impl Population {
    /// Births happen on the active map only. `closed` is the last move
    /// that this one was active.
    pub(super) fn check_births(&self, closed: u64) -> Result<()> {
        ensure!(
            self.births
                .iter()
                .all(|birth| birth.at <= closed || birth.body_only()),
            "birth after zone closed"
        );
        Ok(())
    }

    /// Whether the creature of this slot is one of which only a body exists.
    pub(super) fn body_only(&self, slot: usize) -> bool {
        slot.checked_sub(SlotRange::Births.start())
            .and_then(|index| self.births.get(index))
            .is_some_and(Birth::body_only)
    }

    pub(super) fn recorded_birth(&self, slot: usize) -> Option<u64> {
        let index = slot.checked_sub(SlotRange::Births.start())?;
        self.births.get(index).map(|birth| birth.at)
    }
}

impl<'a> World<'a> {
    /// A wild creature released by work on a square. Campaigns rebuild it
    /// from its birth. Standalone encounters can run without a lifecycle.
    pub(in crate::world) fn release_wild(
        &mut self,
        cause: &BirthCause,
        position: Point,
        kind: &str,
    ) -> Result<()> {
        if !self.lifecycle_enabled() {
            return self.spawn_monster(position, kind);
        }
        let young = Newborn {
            kind,
            maker: None,
            side: Side::Wild,
            position,
        };
        // These jobs used map spawns. Keep their death drops and the next
        // draw in that stream, including when a square is already occupied.
        let mut rolls = self.drop_rolls;
        self.record_birth(cause, young, Some(rolls.next()))?;
        self.drop_rolls = rolls;
        Ok(())
    }

    /// Add a permanent creature and its record. An error leaves both out.
    /// The new creature shifts later ones in the list, so look actors up by
    /// their number afterwards. It earns no moves for the time before now.
    pub(in crate::world) fn give_birth(
        &mut self,
        cause: &BirthCause,
        young: Newborn<'_>,
    ) -> Result<usize> {
        self.record_birth(cause, young, None)
    }

    fn record_birth(
        &mut self,
        cause: &BirthCause,
        young: Newborn<'_>,
        drop_seed: Option<u64>,
    ) -> Result<usize> {
        let zone = self.active_zone().to_owned();
        let count = self
            .lifecycle
            .as_ref()
            .and_then(|life| life.zones.get(&zone))
            .context("births need a population record")?
            .births
            .len();
        let slot = SlotRange::Births.start() + count;
        ensure!(SlotRange::of(slot) == SlotRange::Births, "too many births");
        let birth = Birth {
            at: self.elapsed_moves,
            cause: cause.name.into(),
            kind: young.kind.to_owned(),
            maker: young.maker.map(str::to_owned),
            side: young.side,
            position: young.position,
        };
        let actor = birth.template(self, &zone, slot)?;
        let def = actor.definition.context("unknown newborn")?;
        ensure!(
            self.map
                .at(birth.position)
                .is_some_and(|cell| def.allows_water_depth(cell)),
            "invalid habitat for a newborn"
        );
        if let Some(seed) = drop_seed {
            self.record_drop_state(slot, def, seed)?;
        }
        if let Err(error) = self.insert_monster(actor, false) {
            if drop_seed.is_some() {
                self.remove_drop_state(&zone, slot);
            }
            return Err(error);
        }
        std::sync::Arc::make_mut(
            self.lifecycle
                .as_mut()
                .and_then(|life| life.zones.get_mut(&zone))
                .expect("checked population"),
        )
        .births
        .push(birth);
        Ok(slot)
    }

    /// Place a basic zombie for the tutorial's weapon or firearm lesson as a
    /// recorded permanent birth so checkpoints rebuild it faithfully.
    pub fn spawn_tutorial_zombie(&mut self, position: Point) -> Result<usize> {
        self.give_birth(
            &TUTORIAL_ZOMBIE,
            Newborn {
                kind: "mon_zombie",
                maker: None,
                side: Side::Wild,
                position,
            },
        )
    }

    /// Place a shipboard creature declared on a multi-deck vehicle prototype
    /// as a permanent birth so checkpoints rebuild it across all decks.
    pub(in crate::world) fn spawn_ship_crew(
        &mut self,
        position: Point,
        kind: &str,
    ) -> Result<usize> {
        let zone = self.active_zone().to_owned();
        let count = self
            .lifecycle
            .as_ref()
            .and_then(|life| life.zones.get(&zone))
            .context("births need a population record")?
            .births
            .len();
        let slot = SlotRange::Births.start() + count;
        ensure!(SlotRange::of(slot) == SlotRange::Births, "too many births");
        ensure!(
            self.map.catalog().spawn_enabled(SpawnKind::Monster, kind),
            "excluded monster {kind}"
        );
        ensure!(
            self.map.at(position).is_some()
                && self.player != position
                && self.npc_at(position).is_none()
                && self.zombies.iter().all(|z| z.position != position),
            "occupied zombie position {position:?}"
        );
        let birth = Birth {
            at: self.elapsed_moves,
            cause: SHIP_CREW.name.into(),
            kind: kind.to_owned(),
            maker: None,
            side: Side::Wild,
            position,
        };
        let actor = birth.template(self, &zone, slot)?;
        let def = actor.definition.context("unknown newborn")?;
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Monster(kind, false))?;
        let mut rolls = self.drop_rolls;
        let drop_seed = rolls.next();
        self.record_drop_state(slot, def, drop_seed)?;
        self.drop_rolls = rolls;
        let index = self
            .zombies
            .partition_point(|m| m.spawn_index < actor.spawn_index);
        self.zombies.insert(index, actor);
        std::sync::Arc::make_mut(
            self.lifecycle
                .as_mut()
                .and_then(|life| life.zones.get_mut(&zone))
                .expect("checked population"),
        )
        .births
        .push(birth);
        Ok(slot)
    }

    /// Rebuild every recorded birth on the map where it happened, dead and
    /// departed ones included, before anyone is sent to another map.
    pub(super) fn restore_births(&self, maps: &mut BTreeMap<&str, World<'a>>) -> Result<usize> {
        let mut count = 0;
        for (id, population) in self.lifecycle.iter().flat_map(|life| &life.zones) {
            let mut earliest = population.arrived;
            for (slot, birth) in (SlotRange::Births.start()..).zip(&population.births) {
                let zone = maps.get_mut(id.as_str()).context("missing birthplace")?;
                ensure!(
                    (earliest..=self.elapsed_moves).contains(&birth.at)
                        && zone.map.at(birth.position).is_some()
                        && SlotRange::of(slot) == SlotRange::Births,
                    "invalid time or place of birth"
                );
                earliest = birth.at;
                let actor = birth.template(self, id, slot)?;
                let row = zone
                    .zombies
                    .binary_search_by_key(&slot, |m| m.spawn_index)
                    .err()
                    .context("duplicate newborn")?;
                zone.zombies.insert(row, actor);
                count += 1;
            }
        }
        Ok(count)
    }

    pub(in crate::world) fn room_to_rise(&self, at: Point, def: &MonsterDefinition) -> bool {
        self.player != at
            && self.zombies.iter().all(|m| m.position != at)
            && self.npc_at(at).is_none()
            && self.vehicle_at(at).is_none()
            && self
                .map
                .at(at)
                .is_some_and(|c| c.move_cost().is_some() && def.allows_water_depth(c))
            // From wave 2 on the floor below a body can be gone.
            && (!self.in_wave(2) || self.map.standing_cost(at).is_some())
    }

    /// Apply a cause to a whole body on this map. A pulped body, a species
    /// the cause does not cover, a call before its time and an occupied
    /// square are errors that change nothing.
    #[cfg_attr(not(test), allow(dead_code))] // Until a feature registers a cause.
    pub(in crate::world) fn change_body(&mut self, slot: usize, cause: &BodyCause) -> Result<()> {
        let zone = self.active_zone().to_owned();
        let BodyEffect::Raises { who, after } = cause.effect else {
            return self.turn_body(&zone, slot, cause);
        };
        ensure!(self.in_wave(cause.wave), "body change without its rules");
        let body = self
            .corpses()
            .find(|c| c.slot == slot && c.can_rise())
            .filter(|c| SlotRange::of(c.slot) != SlotRange::Bodies)
            .context("no whole body")?;
        let (at, died_at) = (body.position, body.died_at);
        let def = self
            .map
            .catalog()
            .monster_definition(&body.monster)
            .context("unknown body")?;
        ensure!(who(def), "this species cannot rise");
        ensure!(self.room_to_rise(at, def), "no room to rise");
        // The record is out of the world while the list grows.
        let mut life = self.lifecycle.take().expect("body record");
        let fate = life
            .zones
            .get_mut(&zone)
            .and_then(|z| std::sync::Arc::make_mut(z).changed.get_mut(&slot))
            .expect("body record");
        let ready = self.elapsed_moves - fate.waits_from(died_at) >= after(self.revival_wait());
        if ready {
            fate.raise(self, slot, at, def, cause);
        }
        self.lifecycle = Some(life);
        ensure!(ready, "too early to rise");
        Ok(())
    }

    /// Turn a whole body on any visited map into that of another species.
    /// One that would have rotted away as the new species is gone at once
    /// and leaves its remains. An error changes nothing.
    #[cfg_attr(not(test), allow(dead_code))] // Until a feature registers a cause.
    pub(in crate::world) fn turn_body(
        &mut self,
        zone: &str,
        slot: usize,
        cause: &BodyCause,
    ) -> Result<()> {
        ensure!(self.in_wave(cause.wave), "body change without its rules");
        let (data, now) = (self.map.catalog(), self.elapsed_moves);
        let rot_rate = self.world_options().rot_rate(3600);
        let revival = self.revival_wait();
        let mut life = self.lifecycle.take().context("no whole body")?;
        let rules = (life.corpse_rules(), life.decay_rules.is_some());
        let turned = life
            .zones
            .get_mut(zone)
            .and_then(|z| {
                let z = std::sync::Arc::make_mut(z);
                let fate = z.changed.get_mut(&slot)?;
                let res = fate.turn(data, rules, now, rot_rate, revival, cause);
                if res.is_ok() {
                    self.clear_rotted(life.seed, zone, &mut fate.remains);
                    z.sync_rotting_fate(slot);
                }
                Some(res)
            })
            .unwrap_or_else(|| Err(anyhow::anyhow!("no whole body")));
        self.lifecycle = Some(life);
        turned
    }
}

/// The first wave whose games record every change of a body.
const RECORDED: u16 = 1;

/// One reason why a body changes or rises.
pub(in crate::world) struct BodyCause {
    /// Written to saves, so it may never change.
    pub(in crate::world) name: &'static str,
    /// The rule wave that brought it.
    pub(in crate::world) wave: u16,
    pub(in crate::world) effect: BodyEffect,
}

#[derive(Clone, Copy)]
pub(in crate::world) enum BodyEffect {
    /// The body becomes that of another species, which the catalog names.
    #[cfg_attr(not(test), allow(dead_code))] // Until a feature registers a cause.
    Turns {
        into: for<'a> fn(&'a Catalog, &MonsterDefinition) -> Option<&'a MonsterDefinition>,
        /// The wait for an ordinary revival starts over.
        restarts: bool,
    },
    /// The body stands up as a fresh creature of its species.
    Raises {
        who: fn(&MonsterDefinition) -> bool,
        /// Least time in moves since the death or the last restart. The
        /// history does not name earlier deaths, so a load can only check it
        /// against the birth, revival or restart before the call. It takes the
        /// wait for an ordinary revival in this world.
        after: fn(u64) -> u64,
    },
}

#[cfg(test)]
pub(in crate::world) use tests::CHAR;

impl BodyCause {
    fn next_species<'a>(
        &self,
        data: &'a Catalog,
        def: &MonsterDefinition,
    ) -> Result<&'a MonsterDefinition> {
        let BodyEffect::Turns { into, .. } = self.effect else {
            anyhow::bail!("this cause changes no species");
        };
        into(data, def)
            .filter(|next| {
                next.hp > 0
                    && next.attack_cost > 0
                    && data.spawn_enabled(SpawnKind::Monster, &next.id)
            })
            .context("this species does not change")
    }
}

/// The dead rise on their own, by default after six hours.
pub(super) static REANIMATION: BodyCause = BodyCause {
    name: "reanimation",
    wave: RECORDED,
    effect: BodyEffect::Raises {
        who: |def| def.flags.contains("REVIVES"),
        after: |revival| revival,
    },
};

/// A necromancer raises a whole zombie corpse in sight without duplicating
/// kills or loot.
pub(in crate::world) static NECROMANCY: BodyCause = BodyCause {
    name: "necromancy",
    wave: crate::world::gates::COMBAT_SUPPORT_ATTACKS,
    effect: BodyEffect::Raises {
        who: |def| {
            def.flags.contains("REVIVES")
                && def.species.contains("ZOMBIE")
                && !def.flags.contains("NO_NECRO")
        },
        after: |_| 0,
    },
};

/// Every cause that changes or raises a body.
static BODIES: &[&BodyCause] = &[
    &REANIMATION,
    &super::zombify::ZOMBIFY,
    &super::zombify::SCORCHED,
    &NECROMANCY,
    #[cfg(test)]
    &tests::ROT,
    #[cfg(test)]
    &tests::SCORCH,
    #[cfg(test)]
    &tests::CALL,
    #[cfg(test)]
    &tests::MEND,
    #[cfg(test)]
    &tests::CHAR,
];

/// One entry in the history of a body.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BodyEvent {
    at: u64,
    cause: Cow<'static, str>,
    /// Ordinary upgrades before this entry. They depend on the species.
    #[serde(default, skip_serializing_if = "first")]
    stage: u8,
    /// The creature had already been converted by fungus.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    fungal: bool,
}

impl BodyEvent {
    fn cause(&self) -> Result<&'static BodyCause> {
        BODIES
            .iter()
            .copied()
            .find(|c| c.name == self.cause)
            .context("unknown body change")
    }
}

fn first(stage: &u8) -> bool {
    *stage == 0
}

impl Fate {
    /// Upgrades so far. The first saves only noted that there was one.
    pub(super) fn upgrades(&self) -> usize {
        self.stages.len().max(usize::from(self.evolved))
    }

    fn log(&mut self, at: u64, cause: &BodyCause) {
        self.body.push(BodyEvent {
            at,
            cause: cause.name.into(),
            stage: self.upgrades() as u8,
            fungal: self.fungus.is_some(),
        });
    }

    /// When the wait for an ordinary revival of the present body began.
    pub(super) fn waits_from(&self, died_at: u64) -> u64 {
        self.body
            .iter()
            .rev()
            .filter_map(|event| Some((event.at, event.cause().ok()?.effect)))
            .take_while(|(_, effect)| matches!(effect, BodyEffect::Turns { .. }))
            .find(|(_, effect)| matches!(effect, BodyEffect::Turns { restarts: true, .. }))
            .map_or(died_at, |(at, _)| at)
    }

    /// Whether the present body can have been that of `kind` at `seen`. The
    /// catalog decides again what each later change did. A change in the
    /// same move can have come before or after.
    pub(super) fn body_was(&self, data: &Catalog, kind: &str, seen: u64) -> bool {
        let (Some(body), Some(then)) = (&self.remains, data.monster_definition(kind)) else {
            return false;
        };
        let turns = |e: &BodyEvent| {
            e.cause()
                .is_ok_and(|c| matches!(c.effect, BodyEffect::Turns { .. }))
        };
        let first = self.body.iter().rposition(|e| !turns(e));
        let turns = &self.body[first.map_or(0, |i| i + 1)..];
        (0..=turns.len())
            .filter(|&n| {
                turns[..n].iter().all(|e| e.at <= seen) && turns[n..].iter().all(|e| e.at >= seen)
            })
            .any(|n| {
                turns[n..]
                    .iter()
                    .try_fold(then, |def, e| e.cause().ok()?.next_species(data, def).ok())
                    .is_some_and(|def| def.id == body.monster)
            })
    }

    /// The record of [`World::turn_body`]. `rules` are the corpse rules and
    /// whether bodies decay. Rot goes on from the old body, and a species
    /// that starts to rot only now gets the age that it would have had since
    /// its death.
    pub(super) fn turn(
        &mut self,
        data: &Catalog,
        (rules, decays): (CorpseRules, bool),
        now: u64,
        rot_rate: u32,
        revival: u64,
        cause: &BodyCause,
    ) -> Result<()> {
        let allow_pulped = cause.name == super::zombify::SCORCHED.name;
        let body = self.remains.as_ref().filter(|c| allow_pulped || !c.pulped);
        let died_at = body.context("no whole body")?.died_at;
        let def = body
            .and_then(|c| data.monster_definition(&c.monster))
            .context("unknown body")?;
        let next = cause.next_species(data, def)?;
        ensure!(
            next.can_leave_corpse(rules),
            "the new species leaves no body"
        );
        self.log(now, cause);
        let waits_from = self.waits_from(died_at);
        let body = self.remains.as_mut().expect("checked body");
        body.monster.clone_from(&next.id);
        body.revive_at =
            (next.flags.contains("REVIVES") && body.can_rise()).then_some(waits_from + revival);
        if !decays || data.corpse_shelf_seconds(next) == 0 {
            body.age_seconds = None;
            body.rot_remainder = 0;
        } else if body.age_seconds.is_none() {
            body.start_rot(now, rot_rate);
            self.rots_from = now;
        }
        Ok(())
    }

    /// The one way back to life. The creature returns without the loot that
    /// its first death already left behind.
    pub(super) fn raise<'a>(
        &mut self,
        world: &mut World<'a>,
        slot: usize,
        at: Point,
        def: &'a MonsterDefinition,
        cause: &BodyCause,
    ) {
        let row = world.zombies.partition_point(|m| m.spawn_index < slot);
        let mut risen = Monster::from_definition(slot, at, def);
        risen.hp = def.hp.div_ceil(2);
        let bound = |c: &super::Corpse| c.zlave == Some(super::Zlave::Bound);
        risen.timers.thrall = self.remains.as_ref().is_some_and(bound);
        world.zombies.insert(row, risen);
        self.remains = None;
        self.dead = false;
        self.revivals += 1;
        if world.in_wave(RECORDED) {
            self.log(world.elapsed_moves, cause);
        }
    }
}

/// Follows a creature through its recorded deaths while a save is loaded.
/// The catalog decides again what each entry did.
pub(super) struct BodyReplay<'f> {
    events: Peekable<Iter<'f, BodyEvent>>,
    born: u64,
    now: u64,
    last: u64,
    /// The latest birth, revival or restarted wait.
    waits_from: u64,
    risen_at: u64,
    turned_at: Option<u64>,
    converted: bool,
    revivals: u32,
    bursts_on_death: u64,
}

impl<'f> BodyReplay<'f> {
    pub(super) fn new(fate: &'f Fate, born: u64, now: u64) -> Result<Self> {
        // A native creature loses its own clock when it dies.
        ensure!(
            fate.body
                .first()
                .zip(fate.native_checks.last())
                .map_or(true, |(event, &check)| check <= event.at),
            "native evolution after death"
        );
        Ok(Self {
            events: fate.body.iter().peekable(),
            born,
            now,
            last: born,
            waits_from: born,
            risen_at: born,
            turned_at: None,
            converted: false,
            revivals: 0,
            bursts_on_death: 0,
        })
    }

    /// Apply the entries made after `stage` upgrades, the last of which was
    /// due `days` after birth.
    pub(super) fn advance<'a>(
        &mut self,
        world: &World<'_>,
        actor: &mut Monster<'a>,
        data: &'a Catalog,
        stage: usize,
        days: u64,
    ) -> Result<()> {
        while let Some(event) = self
            .events
            .next_if(|e| usize::from(e.stage) == stage && e.fungal == self.converted)
        {
            let cause = event.cause()?;
            ensure!(world.in_wave(cause.wave), "body change without its rules");
            // Bodies change on parked maps too, but nobody rises there.
            let latest = match cause.effect {
                BodyEffect::Turns { .. } => world.elapsed_moves,
                BodyEffect::Raises { .. } => self.now,
            };
            ensure!(
                (self.last..=latest).contains(&event.at) && (event.at - self.born) / DAY >= days,
                "invalid time of a body change"
            );
            self.last = event.at;
            let def = data
                .monster_definition(actor.kind.id())
                .context("unknown body")?;
            match cause.effect {
                BodyEffect::Turns { restarts, .. } => {
                    if self.turned_at.is_none() {
                        self.bursts_on_death =
                            self.bursts_on_death.saturating_add(def.bile_bursts());
                    }
                    actor.transform(cause.next_species(data, def)?);
                    self.turned_at.get_or_insert(event.at);
                    if restarts {
                        self.waits_from = event.at;
                    }
                }
                BodyEffect::Raises { who, after } => {
                    ensure!(
                        who(def) && event.at - self.waits_from >= after(world.revival_wait()),
                        "invalid cause of a revival"
                    );
                    if self.turned_at.is_none() {
                        self.bursts_on_death =
                            self.bursts_on_death.saturating_add(def.bile_bursts());
                    }
                    *actor = Monster::from_definition(actor.spawn_index, actor.position, def);
                    self.revivals += 1;
                    self.waits_from = event.at;
                    self.risen_at = event.at;
                    self.turned_at = None;
                }
            }
        }
        Ok(())
    }

    /// Only a living creature upgrades or turns fungal.
    pub(super) fn alive(&self) -> Result<()> {
        ensure!(self.turned_at.is_none(), "a dead creature cannot upgrade");
        Ok(())
    }

    pub(super) fn convert(&mut self, at: u64) -> Result<()> {
        self.alive()?;
        ensure!(at >= self.last, "invalid time of a fungal conversion");
        self.last = at;
        self.converted = true;
        Ok(())
    }

    /// Compare the end of the history with the creature or body in the save
    /// and return how many bile bursts its ended lives could have produced.
    pub(super) fn finish(
        mut self,
        world: &World<'_>,
        fate: &Fate,
        actor: &Monster<'_>,
    ) -> Result<u64> {
        ensure!(
            self.events.next().is_none(),
            "invalid order of body changes"
        );
        ensure!(
            !world.in_wave(RECORDED) || self.revivals == fate.revivals,
            "revival without a cause"
        );
        ensure!(
            fate.dead || self.turned_at.is_none(),
            "a changed body is alive"
        );
        ensure!(
            fate.remains.as_ref().map_or(true, |body| {
                body.died_at >= self.risen_at
                    && self.turned_at.map_or(true, |at| at >= body.died_at)
            }),
            "a body changed before its death"
        );
        let extra = if fate.dead && self.turned_at.is_none() {
            actor.definition.map_or(0, MonsterDefinition::bile_bursts)
        } else {
            0
        };
        Ok(self.bursts_on_death.saturating_add(extra))
    }
}

#[cfg(test)]
mod tests {
    use super::super::REVIVAL;
    use super::*;
    use crate::{MapSpec, Wave, WorldSnapshot};
    use serde_json::{json, Value};
    use std::sync::OnceLock;

    const HOUR: u32 = 360_000;

    /// A nest makes kits. A kit made by a nest has nothing to drop.
    pub(super) static NEST: BirthCause = BirthCause {
        name: "test_nest",
        wave: 1,
        body_only: false,
        allows: |_, birth| birth.kind == "kit" && birth.maker.as_deref() == Some("nest"),
        shape: |young, _| young.loot.clear(),
    };
    /// Flesh turns into a ghoul without delaying a revival.
    pub(super) static ROT: BodyCause = BodyCause {
        name: "test_rot",
        wave: 1,
        effect: BodyEffect::Turns {
            into: |data, def| {
                (def.id == "man")
                    .then(|| data.monster_definition("ghoul"))
                    .flatten()
            },
            restarts: false,
        },
    };
    /// Fire turns a ghoul into bones, and the wait starts over.
    pub(super) static SCORCH: BodyCause = BodyCause {
        name: "test_scorch",
        wave: 1,
        effect: BodyEffect::Turns {
            into: |data, def| {
                (def.id == "ghoul")
                    .then(|| data.monster_definition("bones"))
                    .flatten()
            },
            restarts: true,
        },
    };
    /// Calls even a species that never rises by itself.
    pub(super) static CALL: BodyCause = BodyCause {
        name: "test_call",
        wave: 1,
        effect: BodyEffect::Raises {
            who: |def| def.id != "bones",
            after: |_| 0,
        },
    };

    /// Flesh grows back on any body, and it never rises again.
    pub(super) static MEND: BodyCause = BodyCause {
        name: "test_mend",
        wave: 1,
        effect: BodyEffect::Turns {
            into: |data, _| data.monster_definition("man"),
            restarts: false,
        },
    };
    /// Fire chars a zombie of the real game data.
    pub(in crate::world) static CHAR: BodyCause = BodyCause {
        name: "test_char",
        wave: 1,
        effect: BodyEffect::Turns {
            into: |data, def| {
                (def.species.contains("ZOMBIE") && def.id != "mon_zombie_scorched")
                    .then(|| data.monster_definition("mon_zombie_scorched"))
                    .flatten()
            },
            restarts: true,
        },
    };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                    {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
                    {"type":"material","id":"bone","chip_resist":1},
                    {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
                    {"type":"GENERIC","id":"rib","weight":"100 g","volume":"20 ml"},
                    {"type":"harvest","id":"frame","entries":[{"type":"bone","drop":"rib","mass_ratio":0.25}]},
                    {"type":"item_group","id":"stash","subtype":"collection","entries":[{"item":"coin","count":2}]},
                    {"type":"MONSTER","id":"man","material":"flesh","weight":"2 kg","harvest":"frame","hp":8,"speed":0,"death_drops":"stash","flags":["IMMOBILE"]},
                    {"type":"MONSTER","id":"nest","copy-from":"man"},
                    {"type":"MONSTER","id":"cat","copy-from":"man","hp":20},
                    {"type":"MONSTER","id":"kit","copy-from":"man","hp":10,"upgrades":{"age_grow":1,"into":"cat"}},
                    {"type":"MONSTER","id":"ghoul","copy-from":"man","hp":30,"flags":["IMMOBILE","REVIVES"]},
                    {"type":"MONSTER","id":"bones","copy-from":"ghoul","material":"bone","hp":12}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn at(x: u16) -> Point {
        Point { x, y: 0 }
    }

    fn empty() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_dirt"})).unwrap();
        World::new(spec.build(data()).unwrap(), at(0)).unwrap()
    }

    fn yard(id: &str, wave: Option<Wave>) -> World<'static> {
        let mut w = empty();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.enable_lifecycle(51).unwrap();
        w.enable_corpse_decay().unwrap();
        w.spawn_monster(at(4), id).unwrap();
        w
    }

    fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
        let saved: WorldSnapshot = serde_json::from_value(saved)?;
        fresh.restore_snapshot(&saved, |_| Ok(empty()))?;
        Ok(fresh)
    }

    /// Load the save into a new game and check that it saves the same again.
    fn resume(id: &str, w: &World<'_>) -> World<'static> {
        let next = load(yard(id, w.wave()), save(w)).unwrap();
        assert_eq!(save(&next), save(w));
        next
    }

    fn litter(w: &mut World<'_>, x: u16, side: Side) -> Result<usize> {
        w.give_birth(
            &NEST,
            Newborn {
                kind: "kit",
                maker: Some("nest"),
                side,
                position: at(x),
            },
        )
    }

    fn kinds(w: &World<'static>) -> Vec<&'static str> {
        w.monsters().iter().map(|m| m.kind.id()).collect()
    }

    fn fate(w: &mut Value) -> &mut Value {
        &mut w["lifecycle"]["zones"]["valley"]["changed"]["0"]
    }

    /// Spawn numbers are part of every save. Pin the ranges of earlier
    /// releases and check that a creature with a number of another range is
    /// noticed, because it would become someone else after a load.
    #[test]
    fn ranges_keep_their_numbers_and_their_owners() {
        for (range, first) in [
            (SlotRange::Map, 0),
            (SlotRange::Packs, 1_048_576),
            (SlotRange::CagedCats, 2_080_768),
            (SlotRange::Hordes, 2_097_152),
            (SlotRange::Visitors, 4_194_304),
            (SlotRange::Births, 8_388_608),
            (SlotRange::Spores, 134_217_728),
            (SlotRange::Robots, 134_217_736),
            (SlotRange::Offspring, 201_326_592),
            (SlotRange::Gifts, 268_435_456),
            (SlotRange::Guards, 536_870_912),
            (SlotRange::Summons, 1_073_741_824),
            (SlotRange::Bodies, 2_147_483_648),
        ] {
            assert_eq!(range.start(), first);
            assert_eq!(SlotRange::of(first), range);
            assert!(first == 0 || SlotRange::of(first - 1) != range);
        }
        let mut w = yard("nest", Some(Wave::CURRENT));
        let slot = litter(&mut w, 2, Side::Wild).unwrap();
        let [native, kit] = w.monsters() else {
            panic!("two creatures");
        };
        for (range, own, other) in [
            (SlotRange::Map, native, kit),
            (SlotRange::Packs, native, kit),
            (SlotRange::Spores, native, kit),
            (SlotRange::Births, kit, native),
            (SlotRange::Offspring, kit, native),
        ] {
            assert!(SlotRange::check(range.start(), own).is_ok(), "{range:?}");
            assert!(SlotRange::check(range.start(), other).is_err(), "{range:?}");
        }
        for range in [
            SlotRange::Robots,
            SlotRange::Gifts,
            SlotRange::Summons,
            SlotRange::Bodies,
        ] {
            assert!(SlotRange::check(range.start(), kit).is_err(), "{range:?}");
        }
        assert_eq!(slot, SlotRange::Births.start());
    }

    /// Two kits are born during play, an hour apart. Save between the two
    /// births, go on in both games, let the kits grow up on their own
    /// birthdays and kill them. The games must stay the same all the way.
    #[test]
    fn a_birth_is_rebuilt_from_its_record() {
        let mut w = yard("nest", Some(Wave::CURRENT));
        w.advance_time(HOUR).unwrap();
        let first = litter(&mut w, 2, Side::Friendly).unwrap();
        let mut copy = resume("nest", &w);
        for w in [&mut w, &mut copy] {
            w.advance_time(HOUR).unwrap();
            assert_eq!(litter(w, 6, Side::Wild).unwrap(), first + 1);
            let kits = &w.monsters()[1..];
            assert_eq!(kits.len(), 2);
            assert!(kits.iter().all(|m| m.death_loot().is_empty() && m.hp == 10));
            assert!(kits[0].bn_friendly() && !kits[1].bn_friendly());
            w.advance_time(23 * HOUR).unwrap();
        }
        assert_eq!(copy.monsters(), w.monsters());
        assert_eq!(kinds(&w), ["nest", "cat", "kit"]);
        let mut w = resume("nest", &w);
        w.advance_time(HOUR).unwrap();
        assert_eq!(kinds(&w), ["nest", "cat", "cat"]);
        for left in [2, 1] {
            let index = w.monster_index(first + left - 1).unwrap();
            assert!(w.kill_monster(index));
            assert_eq!(w.monsters().len(), left);
            w = resume("nest", &w);
        }
        assert_eq!((w.kills(), w.corpses().count()), (2, 2));
    }

    /// A late ordinary spawn must not take a number from the range of the
    /// births, or the next load would look for its record and refuse it.
    #[test]
    fn an_ordinary_spawn_after_a_birth_keeps_a_map_number() {
        let mut w = yard("nest", Some(Wave::CURRENT));
        litter(&mut w, 2, Side::Wild).unwrap();
        w.spawn_monster(at(6), "man").unwrap();
        assert_eq!(w.monsters()[1].spawn_index, 1);
        assert_eq!(w.monsters()[1].kind.id(), "man");
        let mut start = yard("nest", w.wave());
        start.spawn_monster(at(6), "man").unwrap();
        let next = load(start, save(&w)).unwrap();
        assert_eq!(save(&next), save(&w));
    }

    /// Move a newborn to another map and save there. It has a visitor number
    /// now, but its birth record stays where it was born.
    #[test]
    fn a_newborn_can_move_to_another_map() {
        let fresh = || {
            let mut w = yard("nest", Some(Wave::CURRENT));
            w.set_survivor(crate::Survivor::new(data())).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w
        };
        let mut w = fresh();
        let slot = litter(&mut w, 2, Side::Wild).unwrap();
        let index = w.monster_index(slot).unwrap();
        let mut kit = w.zombies.remove(index);
        w.enter_zone("far", Some(empty())).unwrap();
        w.lifecycle
            .as_mut()
            .unwrap()
            .migrate("valley", "far", &mut kit);
        assert_eq!(kit.spawn_index, SlotRange::Visitors.start());
        w.zombies.push(kit);
        let next = load(fresh(), save(&w)).unwrap();
        assert_eq!(save(&next), save(&w));
        assert_eq!(next.monster_origin(&next.monsters()[0]), ("valley", slot));
        // Once it is dead, no creature is left whose data depends on the
        // birth. The date is still wrong if the birthplace was closed then.
        w.advance_time(100).unwrap();
        assert!(w.kill_monster(0));
        let good = save(&w);
        assert_eq!(save(&load(fresh(), good.clone()).unwrap()), good);
        for (born, valid) in [(0, true), (1, false)] {
            let mut edited = good.clone();
            let zones = &mut edited["lifecycle"]["zones"];
            zones["valley"]["births"][0]["at"] = json!(born);
            let visitor = SlotRange::Visitors.start().to_string();
            zones["far"]["visitors"][visitor]["born"] = json!(born);
            let error = load(fresh(), edited).err();
            assert_eq!(
                error.map(|e| e.root_cause().to_string()).as_deref(),
                (!valid).then_some("birth after zone closed")
            );
        }
    }

    /// Bad requests leave no trace. Edited records are refused on load, and
    /// a game from before the rule wave accepts neither.
    #[test]
    fn impossible_births_are_refused() {
        let mut w = yard("nest", Some(Wave::CURRENT));
        let before = save(&w);
        assert!(litter(&mut w, 4, Side::Wild).is_err());
        assert!(litter(&mut w, 9, Side::Wild).is_err());
        assert!(litter(&mut w, 2, Side::Truce(0)).is_err());
        assert_eq!(save(&w), before);
        w.advance_time(100).unwrap();
        litter(&mut w, 2, Side::Wild).unwrap();
        let good = save(&w);
        for (key, value, error) in [
            ("cause", json!("omen"), "unknown birth cause"),
            ("kind", json!("dragon"), "unknown newborn"),
            ("kind", json!("cat"), "impossible birth"),
            ("maker", json!("man"), "impossible birth"),
            ("at", json!(101), "invalid time or place of birth"),
            (
                "position",
                json!({"x":9,"y":0}),
                "invalid time or place of birth",
            ),
            ("side", json!("Friendly"), "monster rules changed"),
        ] {
            let mut bad = good.clone();
            bad["lifecycle"]["zones"]["valley"]["births"][0][key] = value;
            let e = load(yard("nest", w.wave()), bad).unwrap_err();
            assert_eq!(e.root_cause().to_string(), error, "{key}");
        }
        let mut old = yard("nest", None);
        let before = save(&old);
        let e = litter(&mut old, 2, Side::Wild).unwrap_err();
        assert_eq!(e.to_string(), "birth without its rules");
        assert_eq!(save(&old), before);
        let mut bad = good;
        bad.as_object_mut().unwrap().remove("wave");
        assert!(load(old, bad).is_err());
    }

    /// A wait with no monster on the map takes hours in one stretch. From
    /// wave 2 on it ends in the second in which a body rises in sight.
    /// Earlier rules let all of the time pass.
    #[test]
    fn a_wait_ends_when_a_body_rises() {
        let earlier = Wave::of_release("0.208.0").unwrap();
        for (wave, waited) in [(Wave::CURRENT, REVIVAL), (earlier, u64::from(10 * HOUR))] {
            let mut w = yard("man", Some(wave));
            w.spawn_monster(at(6), "ghoul").unwrap();
            assert!(w.kill_monster(1));
            assert!(w.kill_monster(0));
            w.advance_wait(10 * HOUR).unwrap();
            assert_eq!(w.elapsed_moves(), waited, "{wave:?}");
            assert_eq!(w.monsters().len(), 1);
            let seen = (wave == Wave::CURRENT).then_some(super::super::Rising::Corpse);
            assert_eq!(w.rising(), seen);
        }
    }

    /// REVIVIFICATION_FREQUENCY changes how long a body stays down. A save
    /// repeats every revival of the game, so both must know the option: let a
    /// body rise after two hours and open the save in the same world.
    #[test]
    fn the_dead_rise_at_the_pace_of_their_world() {
        let mut setup = crate::setup::WorldSetup::default();
        setup.set_option("REVIVIFICATION_FREQUENCY", "2").unwrap();
        let quick: &'static Catalog = Box::leak(Box::new(data().for_world(&setup).unwrap()));
        let empty = || {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_dirt"})).unwrap();
            World::new(spec.build(quick).unwrap(), at(0)).unwrap()
        };
        let fresh = || {
            let mut w = empty();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_lifecycle(51).unwrap();
            w.enable_corpse_decay().unwrap();
            w.spawn_monster(at(4), "ghoul").unwrap();
            w
        };
        let mut w = fresh();
        assert!(w.kill_monster(0));
        w.advance_time(2 * HOUR - 1).unwrap();
        assert_eq!(w.monsters().len(), 0);
        w.advance_time(1).unwrap();
        assert_eq!(w.monsters().len(), 1);
        assert!(w.kill_monster(0));
        let saved: WorldSnapshot = serde_json::from_value(save(&w)).unwrap();
        let mut next = fresh();
        next.restore_snapshot(&saved, |_| Ok(empty())).unwrap();
        assert_eq!(save(&next), save(&w));
        next.advance_time(2 * HOUR).unwrap();
        assert_eq!(next.monsters().len(), 1);
    }

    /// Take one body through a change of species, a second one that restarts
    /// the wait, an ordinary revival and a call. Save after every step. The
    /// record must name each cause, and going on from a save must not differ.
    #[test]
    fn a_body_keeps_one_history_of_changes_and_revivals() {
        let mut w = yard("man", Some(Wave::CURRENT));
        w.advance_time(150).unwrap();
        assert!(w.kill_monster(0));
        assert_eq!(w.corpses().next().unwrap().revive_at, None);
        w.advance_time(HOUR).unwrap();
        w.change_body(0, &ROT).unwrap();
        let body = w.corpses().next().unwrap();
        assert_eq!(body.monster, "ghoul");
        assert_eq!(body.revive_at, Some(150 + REVIVAL));
        assert_eq!(body.age_seconds, Some(3600));
        let mut w = resume("man", &w);
        w.advance_time(HOUR).unwrap();
        w.change_body(0, &SCORCH).unwrap();
        let burnt = w.elapsed_moves();
        let body = w.corpses().next().unwrap();
        assert_eq!((body.monster.as_str(), body.age_seconds), ("bones", None));
        assert_eq!(body.revive_at, Some(burnt + REVIVAL));
        let mut copy = resume("man", &w);
        for w in [&mut w, &mut copy] {
            w.advance_time(6 * HOUR - 1).unwrap();
            assert!(w.monsters().is_empty());
            w.advance_time(1).unwrap();
        }
        assert_eq!(save(&copy), save(&w));
        let risen = &w.monsters()[0];
        assert_eq!((risen.kind.id(), risen.hp), ("bones", 6));
        assert!(risen.death_loot().is_empty());
        let mut w = resume("man", &w);
        assert!(w.kill_monster(0));
        assert_eq!(
            fate(&mut save(&w))["body"],
            json!([
                {"at":360_150,"cause":"test_rot"},
                {"at":720_150,"cause":"test_scorch"},
                {"at":2_880_150,"cause":"reanimation"}
            ])
        );
        let mut w = resume("man", &w);
        assert!(w.change_body(0, &CALL).is_err());
        let mut called = yard("man", Some(Wave::CURRENT));
        assert!(called.kill_monster(0));
        called.change_body(0, &CALL).unwrap();
        assert_eq!((called.monsters()[0].hp, called.kills()), (4, 1));
        resume("man", &called);
        w.advance_time(6 * HOUR).unwrap();
        assert_eq!(fate(&mut save(&w))["revivals"], 2);
    }

    /// A cause that raises the dead has to wait as long as its rule says, or
    /// the save would hold a revival that no load accepts. Try the ordinary
    /// revival one move early and in time, counted from the death and then
    /// from fire that restarts the wait.
    #[test]
    fn nobody_rises_before_the_wait_is_over() {
        for burnt in [false, true] {
            let mut w = yard("ghoul", Some(Wave::CURRENT));
            w.advance_time(100).unwrap();
            assert!(w.kill_monster(0));
            w.advance_time(HOUR).unwrap();
            if burnt {
                w.change_body(0, &SCORCH).unwrap();
            }
            let since = if burnt { w.elapsed_moves() } else { 100 };
            // Keep the body from rising by itself.
            w.player = at(4);
            w.advance_time((since + REVIVAL - 1 - w.elapsed_moves()) as u32)
                .unwrap();
            w.player = at(0);
            let before = save(&w);
            let e = w.change_body(0, &REANIMATION).unwrap_err();
            assert_eq!(e.to_string(), "too early to rise");
            assert_eq!(save(&w), before);
            w.elapsed_moves += 1;
            w.change_body(0, &REANIMATION).unwrap();
            assert_eq!(w.monsters().len(), 1);
            resume("ghoul", &w);
        }
    }

    /// Missions remember the species of a body that they used. Turn a body
    /// twice and ask for its species at each time. Only the true answer may
    /// hold, before and after a load, and until the creature has risen.
    #[test]
    fn a_body_remembers_its_earlier_species() {
        let mut w = yard("man", Some(Wave::CURRENT));
        w.advance_time(100).unwrap();
        assert!(w.kill_monster(0));
        for cause in [&ROT, &SCORCH] {
            w.advance_time(100).unwrap();
            w.change_body(0, cause).unwrap();
        }
        w.advance_time(100).unwrap();
        for w in [&w, &resume("man", &w)] {
            let was = |died, seen, kind| w.corpse_history("valley", 0, (died, seen), kind);
            for (seen, kinds) in [
                (100, &["man"][..]),
                (199, &["man"]),
                (200, &["man", "ghoul"]),
                (299, &["ghoul"]),
                (300, &["ghoul", "bones"]),
                (400, &["bones"]),
            ] {
                for kind in ["man", "ghoul", "bones", "nest", "dragon"] {
                    assert_eq!(was(100, seen, kind), kinds.contains(&kind), "{seen} {kind}");
                    assert!(!was(99, seen, kind));
                }
            }
        }
    }

    /// An old body that cannot rise any more as its new species has rotted
    /// for too long. It must leave its remains at once, on the active map
    /// and on one that the survivor has left, and the save must load.
    #[test]
    fn an_old_body_falls_apart_when_it_turns() {
        for (id, away) in [("bones", false), ("ghoul", false), ("bones", true)] {
            let mut w = yard(id, Some(Wave::CURRENT));
            assert!(w.kill_monster(0));
            w.player = at(4);
            w.advance_time(11 * 24 * HOUR).unwrap();
            if away {
                w.enter_zone("far", Some(empty())).unwrap();
                w.turn_body("valley", 0, &MEND).unwrap();
                w = resume(id, &w);
                w.enter_zone("valley", None).unwrap();
            } else {
                w.change_body(0, &MEND).unwrap();
            }
            assert_eq!(w.corpses().count(), 0);
            let rib = data().item_kind("rib").unwrap();
            assert!(w.items_at(at(4)).iter().any(|&(kind, _)| kind == rib));
            assert!(w.change_body(0, &CALL).is_err());
            let mut w = resume(id, &w);
            w.advance_time(HOUR).unwrap();
            assert!(w.monsters().is_empty());
            resume(id, &w);
        }
    }

    /// Monsters act after the clock has moved on. A body that starts to rot
    /// then already has its full age, so the same action must not add the
    /// time again. Play the steps of such an action by hand.
    #[test]
    fn rot_that_starts_during_an_action_counts_once() {
        let mut w = yard("bones", Some(Wave::CURRENT));
        assert!(w.kill_monster(0));
        w.advance_time(1000).unwrap();
        w.elapsed_moves += 500;
        w.change_body(0, &MEND).unwrap();
        w.elapsed_moves += 300;
        w.advance_corpse_decay(1000);
        assert_eq!(w.corpses().next().unwrap().age_seconds, Some(18));
        let mut w = resume("bones", &w);
        w.advance_time(200).unwrap();
        assert_eq!(w.corpses().next().unwrap().age_seconds, Some(20));
        resume("bones", &w);
    }

    /// A creature born in play can die and rise like any other. It comes
    /// back as a wild one of its species, also after a load.
    #[test]
    fn a_newborn_rises_as_an_ordinary_creature() {
        let mut w = yard("nest", Some(Wave::CURRENT));
        let slot = litter(&mut w, 2, Side::Friendly).unwrap();
        w.advance_time(25 * HOUR).unwrap();
        assert_eq!(w.monsters()[1].kind.id(), "cat");
        assert!(w.kill_monster(1));
        w.change_body(slot, &CALL).unwrap();
        let mut w = resume("nest", &w);
        assert!(!w.monsters()[1].bn_friendly());
        assert_eq!(
            save(&w)["lifecycle"]["zones"]["valley"]["changed"][slot.to_string()]["body"],
            json!([{"at":9_000_000,"cause":"test_call","stage":1}])
        );
        w.advance_time(HOUR).unwrap();
        resume("nest", &w);
    }

    /// Pulped bodies, blocked squares and species outside the rule stay as
    /// they are. The save must not change either.
    #[test]
    fn a_refused_body_change_leaves_no_trace() {
        let mut w = yard("man", Some(Wave::CURRENT));
        assert!(w.change_body(0, &ROT).is_err());
        assert!(w.kill_monster(0));
        w.spawn_monster(at(4), "man").unwrap();
        let before = save(&w);
        assert!(w.change_body(0, &SCORCH).is_err());
        assert!(w.change_body(0, &CALL).is_err());
        assert!(w.change_body(7, &ROT).is_err());
        assert_eq!(save(&w), before);
        w.body_mut(0).unwrap().as_mut().unwrap().pulped = true;
        assert!(w.change_body(0, &ROT).is_err());
    }

    /// Each edit describes something that cannot have happened: a revival
    /// that nothing caused, too early or out of order, or a body that
    /// changed while the creature still lived.
    #[test]
    fn impossible_body_histories_are_refused() {
        let mut w = yard("man", Some(Wave::CURRENT));
        w.advance_time(100).unwrap();
        assert!(w.kill_monster(0));
        w.change_body(0, &ROT).unwrap();
        w.advance_time(6 * HOUR).unwrap();
        assert_eq!(w.monsters()[0].kind.id(), "ghoul");
        let good = save(&w);
        resume("man", &w);
        let rot = |t: u64| json!({"at":t,"cause":"test_rot"});
        let rise = |t: u64| json!({"at":t,"cause":"reanimation"});
        let end = w.elapsed_moves();
        for (body, error) in [
            (json!([]), "revival without a cause"),
            (json!([rise(end)]), "invalid cause of a revival"),
            (json!([rise(end), rot(end)]), "invalid cause of a revival"),
            (
                json!([rot(100), rise(REVIVAL - 1)]),
                "invalid cause of a revival",
            ),
            (
                json!([rot(100), rise(end + 1)]),
                "invalid time of a body change",
            ),
            (json!([rot(100)]), "revival without a cause"),
            (json!([{"at":100,"cause":"omen"}]), "unknown body change"),
            (
                json!([rot(100), {"at":end,"cause":"reanimation","stage":1}]),
                "invalid order of body changes",
            ),
            (
                json!([rot(100), {"at":end,"cause":"reanimation","fungal":true}]),
                "invalid order of body changes",
            ),
        ] {
            let mut bad = good.clone();
            fate(&mut bad)["body"] = body;
            let e = load(yard("man", w.wave()), bad).unwrap_err();
            assert_eq!(e.root_cause().to_string(), error);
        }
        let mut w = yard("man", Some(Wave::CURRENT));
        w.advance_time(100).unwrap();
        assert!(w.kill_monster(0));
        w.change_body(0, &ROT).unwrap();
        let mut early = save(&w);
        fate(&mut early)["body"][0]["at"] = json!(99);
        let e = load(yard("man", w.wave()), early).unwrap_err();
        assert_eq!(
            e.root_cause().to_string(),
            "a body changed before its death"
        );
    }

    /// A game from before the rule wave plays a death and a revival exactly
    /// as it did. The text below is what release 0.207.0 wrote for them.
    #[test]
    fn older_games_only_count_revivals() {
        for wave in [None, Wave::of_release("0.207.0")] {
            let mut w = yard("ghoul", wave);
            assert!(w.kill_monster(0));
            assert!(w.change_body(0, &CALL).is_err());
            let mut w = resume("ghoul", &w);
            w.advance_time(6 * HOUR).unwrap();
            assert_eq!(w.monsters()[0].hp, 15);
            let snapshot = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
            assert!(snapshot.contains(
                r#""zones":{"valley":{"arrived":0,"changed":{"0":{"evolved":false,"revivals":1,"dead":false,"remains":null}}}}"#
            ));
            assert!(!snapshot.contains("timers"));
            let mut w = resume("ghoul", &w);
            let mut edited = save(&w);
            fate(&mut edited)["body"] = json!([{"at":REVIVAL,"cause":"reanimation"}]);
            assert!(load(yard("ghoul", wave), edited).is_err());
            assert!(w.kill_monster(0));
            resume("ghoul", &w);
        }
    }
}
