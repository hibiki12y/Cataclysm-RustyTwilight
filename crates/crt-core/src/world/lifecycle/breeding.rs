//! monster::try_reproduce and monster::reproduce on the active map. BN calls
//! it at each midnight for loaded creatures and when a map loads again, and
//! one call walks every date since the last. The dates of each creature are
//! kept here; the young are [`LITTER`] births or eggs on the ground.
use super::{
    births::{Birth, BirthCause, Newborn},
    migration, Side, World,
};
use crate::{
    catalog::Breeding, fingerprint::Fingerprint, random::Random, Catalog, Point, SpawnKind,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::world::{features::subsystem::Subsystem, gates};

const SECOND: u64 = MOVES_PER_TURN as u64;
const DAY_SECONDS: u64 = 86_400;
/// reproduce takes a square at most this far from the parent for each baby.
const REACH: i32 = 3;

/// The young of a living parent. Its maker is the parent species.
pub(in crate::world) static LITTER: BirthCause = BirthCause {
    name: "litter",
    wave: gates::ANIMAL_BREEDING,
    allows: |data, birth| litter_of(data, birth),
    shape: |_, _| {},
};

fn litter_of(data: &Catalog, birth: &Birth) -> bool {
    let parent = birth
        .maker
        .as_deref()
        .and_then(|id| data.monster_definition(id));
    matches!(birth.side, Side::Wild | Side::Friendly)
        && parent.is_some_and(|p| {
            p.life.breeding.bears()
                && !p.flags.contains("NO_BREED")
                && p.life.breeding.monster.as_deref() == Some(birth.kind.as_str())
        })
}

/// What the rules of wave of this package remember.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct State {
    /// The reproduction data and option when the first date was set.
    rules: u64,
    /// The next date in moves of every breeding creature that was seen, by
    /// home map and original number.
    next: BTreeMap<String, BTreeMap<usize, u64>>,
    /// Item ids of eggs that a pet laid: BN's SPAWN_FRIENDLY item flag.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    friendly_eggs: BTreeSet<u64>,
}

/// One living creature with a date.
struct Parent {
    slot: usize,
    home: String,
    original: usize,
    /// Where its date starts when none is stored.
    born: u64,
    /// It grew into this species, so it is dated from now.
    grown: bool,
}

impl World<'_> {
    /// ANIMAL_LIFE_CYCLE_SCALING of the imported world or of the data.
    fn breeding_scaling(&self) -> i64 {
        self.lifecycle
            .as_ref()
            .and_then(|l| l.native_evolution)
            .map(|clock| i64::from(clock.animal_scaling))
            .or_else(|| {
                self.map
                    .catalog()
                    .options()
                    .int("ANIMAL_LIFE_CYCLE_SCALING")
            })
            .unwrap_or(0)
    }

    fn breeding_rules(&self) -> u64 {
        let mut hash = Fingerprint::new();
        let rows: Vec<_> = self
            .map
            .catalog()
            .monster_definitions()
            .filter(|def| def.life.breeding.dated())
            .map(|def| {
                let flag = |name| def.flags.contains(name);
                (
                    &def.id,
                    &def.life.breeding,
                    flag("ANIMAL"),
                    flag("NO_BREED"),
                )
            })
            .collect();
        hash.record(&("breeding", self.breeding_scaling(), rows))
            .expect("serializable rules");
        hash.finish()
    }

    /// Whether the eggs that a pet laid include this item.
    #[cfg_attr(not(test), allow(dead_code))] // Until eggs hatch.
    pub(in crate::world) fn friendly_egg(&self, id: u64) -> bool {
        self.features
            .breeding
            .as_ref()
            .is_some_and(|s| s.friendly_eggs.contains(&id))
    }

    fn breeding_parents(&self) -> Vec<Parent> {
        let Some(population) = self
            .lifecycle
            .as_ref()
            .and_then(|l| l.zones.get(self.active_zone()))
        else {
            return Vec::new();
        };
        self.zombies
            .iter()
            .filter(|m| {
                m.hp > 0
                    && m.summon.is_none()
                    && m.definition.is_some_and(|d| d.life.breeding.dated())
            })
            .map(|m| {
                let slot = m.spawn_index;
                let (home, original, born) = migration::origin(
                    &population.visitors,
                    self.active_zone(),
                    slot,
                    population.born(slot),
                );
                Parent {
                    slot,
                    home: home.to_owned(),
                    original,
                    born: m.mission_pet.as_ref().map_or(born, |p| p.at),
                    grown: population.changed.get(&slot).is_some_and(|f| f.evolved),
                }
            })
            .collect()
    }

    /// Put the young of one date of `slot` into the world.
    fn bear(&mut self, state: &mut State, slot: usize, due: u64, rolls: &mut Random) {
        let Some(parent) = self.zombies.iter().find(|m| m.spawn_index == slot) else {
            return;
        };
        let Some(def) = parent.definition else {
            return;
        };
        let rule: &Breeding = &def.life.breeding;
        if !rule.bears() || parent.has_monster_flag("NO_BREED") {
            return;
        }
        let pet = parent.bn_friendly() && parent.bn_pet_effect();
        let count = rule.litter_size(parent.well_fed_until() > self.elapsed_moves, rolls);
        let at = parent.position;
        if let Some(young) = &rule.monster {
            let side = if pet { Side::Friendly } else { Side::Wild };
            for _ in 0..count {
                let squares = self.litter_squares(at, young);
                if squares.is_empty() {
                    return;
                }
                let position = squares[rolls.below(squares.len() as u64) as usize];
                // A refused birth, such as that of an excluded species, is lost.
                let _ = self.give_birth(
                    &LITTER,
                    Newborn {
                        kind: young,
                        maker: Some(&def.id),
                        side,
                        position,
                    },
                );
            }
        } else if let Some(egg) = &rule.egg {
            self.lay(state, at, egg, count, due, pet);
        }
    }

    fn litter_squares(&self, center: Point, young: &str) -> Vec<Point> {
        let Some(def) = self.map.catalog().monster_definition(young) else {
            return Vec::new();
        };
        let mut squares = Vec::new();
        for dy in -REACH..=REACH {
            for dx in -REACH..=REACH {
                let step = |from: u16, by: i32| u16::try_from(i32::from(from) + by).ok();
                let (Some(x), Some(y)) = (step(center.x, dx), step(center.y, dy)) else {
                    continue;
                };
                let square = Point { x, y };
                if square != center && self.room_to_rise(square, def) {
                    squares.push(square);
                }
            }
        }
        squares
    }

    /// The eggs are as old as their date. One that BN would already find
    /// rotted away, at twice its shelf life, is not laid.
    fn lay(
        &mut self,
        state: &mut State,
        at: Point,
        egg: &str,
        count: u32,
        due: u64,
        friendly: bool,
    ) {
        let data = self.map.catalog();
        let Some(kind) = data.item_kind(egg) else {
            return;
        };
        let age = self.elapsed_moves.saturating_sub(due) / SECOND;
        let shelf = data.food_stats(kind).map_or(0, |f| f.spoils_seconds);
        if !data.spawn_enabled(SpawnKind::Item, egg) || shelf > 0 && age > shelf.saturating_mul(2) {
            return;
        }
        let first = self.items.last_id + 1;
        let zone = self.active_zone().to_owned();
        let count = u16::try_from(count).unwrap_or(u16::MAX);
        self.place_remains(&zone, at, kind, count, age);
        if friendly {
            state.friendly_eggs.extend(first..=self.items.last_id);
        }
    }
}

impl Subsystem for State {
    fn wave() -> u16 {
        gates::ANIMAL_BREEDING
    }

    fn pass(world: &mut World<'_>, _start: u64) {
        if world.hp == 0 {
            return;
        }
        let parents = world.breeding_parents();
        if parents.is_empty() {
            return;
        }
        let calendar = world.companion_calendar();
        let now = world.elapsed_moves;
        let midnight = calendar.seconds(now) / DAY_SECONDS * DAY_SECONDS;
        let scaling = world.breeding_scaling();
        let seed = world.lifecycle.as_ref().map_or(0, |l| l.seed);
        let mut state = world.features.breeding.take().unwrap_or_else(|| {
            Box::new(State {
                rules: world.breeding_rules(),
                ..State::default()
            })
        });
        for parent in parents {
            let Some(def) = world
                .zombies
                .iter()
                .find(|m| m.spawn_index == parent.slot)
                .and_then(|m| m.definition)
            else {
                continue;
            };
            let Some(interval) = def.life.breeding.interval(
                def.flags.contains("ANIMAL"),
                scaling,
                calendar.season_days(),
            ) else {
                continue;
            };
            let interval = interval.saturating_mul(SECOND);
            let dates = state.next.entry(parent.home.clone()).or_default();
            let next = *dates.entry(parent.original).or_insert_with(|| {
                let from = if parent.grown { now } else { parent.born };
                from.saturating_add(interval)
            });
            if calendar.seconds(next) > midnight {
                continue;
            }
            let mut hash = Fingerprint::new();
            hash.record(&("breeding", seed, &parent.home, parent.original, next))
                .expect("serializable key");
            let mut rolls = Random(hash.finish());
            let (later, born) = def.life.breeding.litters(
                next,
                now,
                interval,
                calendar.season_days(),
                |moves| calendar.seconds(moves),
                &mut rolls,
            );
            dates.insert(parent.original, later);
            for due in born {
                world.bear(&mut state, parent.slot, due, &mut rolls);
            }
        }
        world.features.breeding = Some(state);
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        let life = world
            .lifecycle
            .as_ref()
            .context("dates without creatures")?;
        ensure!(
            self.rules == world.breeding_rules(),
            "reproduction rules changed"
        );
        let data = world.map.catalog();
        let scaling = world.breeding_scaling();
        let season = world.companion_calendar().season_days();
        let longest = data
            .monster_definitions()
            .filter_map(|d| {
                d.life
                    .breeding
                    .interval(d.flags.contains("ANIMAL"), scaling, season)
            })
            .max()
            .unwrap_or(0)
            .saturating_mul(SECOND);
        let latest = world.elapsed_moves.saturating_add(longest);
        for (home, dates) in &self.next {
            ensure!(life.zones.contains_key(home), "date on a map never visited");
            ensure!(
                dates.iter().all(
                    |(&slot, &next)| slot < super::SlotRange::Summons.start() && next <= latest
                ),
                "impossible date of offspring"
            );
        }
        ensure!(
            self.friendly_eggs
                .iter()
                .all(|&id| id > 0 && id <= world.items.last_id),
            "unknown friendly egg"
        );
        Ok(())
    }

    fn validate_missing(world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(
            !world.lifecycle.as_ref().is_some_and(|life| life
                .zones
                .values()
                .flat_map(|z| &z.births)
                .any(|b| b.cause == LITTER.name)),
            "offspring without their dates"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
