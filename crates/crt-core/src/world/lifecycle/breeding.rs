//! monster::try_reproduce and monster::reproduce on the active map. BN calls
//! it at each midnight for loaded creatures and when a map loads again, and
//! one call walks every date since the last. The dates of each creature are
//! kept here; the young are [`LITTER`] births or eggs on the ground.
use super::{
    births::{Birth, BirthCause, Newborn},
    migration, Side, World,
};
use crate::{
    catalog::Breeding, fingerprint::Fingerprint, random::Random, Catalog, FieldKind,
    MonsterDefinition, Point, SpawnKind, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::world::{
    features::subsystem::Subsystem,
    gates,
    items::{has_flag, ItemDrop},
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const DAY_SECONDS: u64 = 86_400;
/// reproduce takes a square at most this far from the parent for each baby.
const REACH: i32 = 3;

/// The young of a living parent. Its maker is the parent species. A friendly
/// one is the young of a pet and is a pet itself (SpawnDisp_Pet).
pub(in crate::world) static LITTER: BirthCause = BirthCause {
    name: "litter",
    wave: gates::ANIMAL_BREEDING,
    body_only: false,
    allows: litter_of,
    shape: |young, birth| {
        if let Some(origin) = &mut young.offspring {
            origin.pet = birth.side == Side::Friendly;
        }
    },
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
    /// The map that was entered again after time away. Its next step acts on
    /// every date that has passed, as monster::on_load does.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    returned: Option<String>,
}

impl State {
    /// Games up to 0.212.0 also kept dates for hallucinations, and then
    /// refused to open their own save.
    pub(in crate::world) fn forget_hallucinations(&mut self) {
        for dates in self.next.values_mut() {
            dates.retain(|&slot, _| super::SlotRange::of(slot) != super::SlotRange::Summons);
        }
    }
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

    /// SEASON_LENGTH of an imported BN world, else of the calendar.
    fn breeding_season(&self) -> u8 {
        self.lifecycle
            .as_ref()
            .and_then(|l| l.native_evolution)
            .map_or_else(
                || self.companion_calendar().season_days(),
                |clock| clock.season_days,
            )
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

    /// The survivor came back to a map that was left at `paused_at`.
    pub(in crate::world) fn breed_on_return(&mut self, paused_at: u64) {
        if paused_at < self.elapsed_moves {
            let zone = self.active_zone().to_owned();
            if let Some(state) = &mut self.features.breeding {
                state.returned = Some(zone);
            }
        }
    }

    /// Drop any pending breeding date for a creature removed by the debug menu.
    pub(in crate::world) fn forget_breeding_slot(&mut self, zone: &str, slot: usize) {
        if let (Some(state), Some(life)) = (&mut self.features.breeding, &self.lifecycle) {
            let (home, original, _) = life.zones.get(zone).map_or((zone, slot, 0), |pop| {
                migration::origin(&pop.visitors, zone, slot, 0)
            });
            if let Some(dates) = state.next.get_mut(home) {
                dates.remove(&original);
            }
        }
    }

    /// Drop the dates of the creatures that died on this map.
    fn forget_dead_parents(&mut self) {
        let zone = self.zones.active.as_deref().unwrap_or("valley");
        let (Some(state), Some(population)) = (
            self.features.breeding.as_mut(),
            self.lifecycle.as_ref().and_then(|l| l.zones.get(zone)),
        ) else {
            return;
        };
        for (&slot, _) in population.changed.iter().filter(|(_, fate)| fate.dead) {
            let (home, original, _) = migration::origin(&population.visitors, zone, slot, 0);
            if let Some(dates) = state.next.get_mut(home) {
                dates.remove(&original);
            }
        }
    }

    /// The shortest and the longest time between two dates, in moves.
    fn breeding_intervals(&self) -> (u64, u64) {
        let scaling = self.breeding_scaling();
        let season = self.breeding_season();
        let all = self.map.catalog().monster_definitions().filter_map(|d| {
            d.life
                .breeding
                .interval(d.flags.contains("ANIMAL"), scaling, season)
        });
        let (short, long) = all.fold((u64::MAX, 0), |(a, b), n| (a.min(n), b.max(n)));
        (short.saturating_mul(SECOND), long.saturating_mul(SECOND))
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
                m.hp > 0 && !m.is_passing() && m.definition.is_some_and(|d| d.life.breeding.dated())
            })
            .filter_map(|m| {
                let slot = m.spawn_index;
                let (home, original, born) = migration::origin(
                    &population.visitors,
                    self.active_zone(),
                    slot,
                    population.born(slot),
                );
                if home == migration::hordes::ORIGIN {
                    return None;
                }
                Some(Parent {
                    slot,
                    home: home.to_owned(),
                    original,
                    born: m.mission_pet.as_ref().map_or(born, |p| p.at),
                    grown: m.matured,
                })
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
        // BN's is_pet. Food and mission gifts make a pet without a record
        // of its allegiance.
        let pet = parent.tamed_by_feeding()
            || parent.mission_pet.is_some()
            || parent.bn_friendly() && parent.bn_pet_effect();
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
                if square != center
                    && self.room_to_rise(square, def)
                    && self.young_moves_to(square, def)
                {
                    squares.push(square);
                }
            }
        }
        squares
    }

    /// The part of monster::will_move_to that room_to_rise does not ask:
    /// BN places a newborn only where it could walk.
    fn young_moves_to(&self, at: Point, def: &MonsterDefinition) -> bool {
        let Some(cell) = self.map.at(at) else {
            return false;
        };
        let flag = |id| def.flags.contains(id);
        let tile = |id| has_flag(cell, id);
        let fly = flag("FLIES");
        let tiny = def.combat.size_penalty == 30;
        let complex = flag("PATH_AVOID_DANGER_2");
        let simple = complex || flag("PATH_AVOID_DANGER_1");
        let fire = simple || flag("PATH_AVOID_FIRE");
        let pit = matches!(
            cell.terrain.id.as_str(),
            "t_pit" | "t_pit_spiked" | "t_pit_glass"
        );
        !(flag("DIGS") && !cell.terrain.diggable && !tile("BURROWABLE")
            || flag("SUNDEATH") && self.map.outdoors(at) && self.ambient_light() >= 40
            || def.combat.size_penalty < 0 && cell.terrain.flags.contains("SMALL_PASSAGE")
            || fire && cell.terrain.id == "t_lava"
            || (simple || flag("PATH_AVOID_FALL"))
                && !fly
                && (tile("NO_FLOOR") || !tiny && !flag("CLIMBS") && pit)
            || simple && !fly && !tiny && tile("SHARP")
            || complex
                && flag("SEES")
                && !tile("NO_FLOOR")
                && self.unsafe_stair_trap(self.active_zone(), &self.map, at)
            || self.fields_at(at).any(|(kind, _)| {
                fire && kind == FieldKind::Fire || simple && kind == FieldKind::Electricity
            }))
    }

    /// Eggs that are food are as old as their date. Other items have no age,
    /// and a save cannot hold one for them. One that BN would already find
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
        let Some(first) = self.items.last_id.checked_add(1) else {
            return;
        };
        let zone = self.active_zone().to_owned();
        let count = u16::try_from(count).unwrap_or(u16::MAX);
        let age = if data.food_stats(kind).is_some() {
            age
        } else {
            0
        };
        self.place_remains(&zone, at, kind, count, age);
        // map::add_item_or_charges: a full or unfit square passes them on.
        let ids: Vec<_> = (first..=self.items.last_id).collect();
        if let ItemDrop::Placed { ids, .. } = self.settle_overflowing(at, &ids, true) {
            if friendly {
                state.friendly_eggs.extend(ids);
            }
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
        world.forget_dead_parents();
        let zone = world.active_zone().to_owned();
        let returned = world
            .features
            .breeding
            .as_mut()
            .filter(|s| s.returned.as_deref() == Some(zone.as_str()))
            .and_then(|s| s.returned.take())
            .is_some();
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
                world.breeding_season(),
            ) else {
                continue;
            };
            let interval = interval.saturating_mul(SECOND);
            let imported_due = if !parent.grown && world.in_wave(gates::B_MONSTER_ECOLOGY) {
                world.imported_baby_due(parent.slot)
            } else {
                None
            };
            let dates = state.next.entry(parent.home.clone()).or_default();
            let next = *dates.entry(parent.original).or_insert_with(|| {
                if let Some(due) = imported_due {
                    // This reads every species, so not in each turn.
                    let (_, longest) = world.breeding_intervals();
                    return due.min(now.saturating_add(longest));
                }
                let from = if parent.grown { now } else { parent.born };
                from.saturating_add(interval)
            });
            // A loaded creature waits for midnight; one that the survivor
            // comes back to does not.
            let waits = if returned {
                next > now
            } else {
                calendar.seconds(next) > midnight
            };
            if waits {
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
        let (shortest, longest) = world.breeding_intervals();
        let latest = world.elapsed_moves.saturating_add(longest);
        // BN dated the creatures of an imported map long before the import.
        let parked = world.zones.parked.values().flat_map(|z| &z.monsters);
        let dated = world.in_wave(gates::B_MONSTER_ECOLOGY)
            && world.zombies.iter().chain(parked).any(|m| {
                let native = m.native.as_ref();
                native
                    .and_then(|n| n.ecology.as_ref()?.baby_due_moves())
                    .is_some()
            });
        let first = |slot: usize| {
            if dated && slot < super::SlotRange::Births.start() {
                0
            } else {
                shortest
            }
        };
        for (home, dates) in &self.next {
            let population = life
                .zones
                .get(home)
                .context("date on a map never visited")?;
            let births = super::SlotRange::Births.start();
            ensure!(
                dates.iter().all(|(&slot, &next)| {
                    let debug_slot = world.debug_spawned_slot(home, slot).is_some();
                    (slot < super::SlotRange::Summons.start() || debug_slot)
                        && (super::SlotRange::of(slot) != super::SlotRange::Births
                            || slot - births < population.births.len())
                        && (first(slot)..=latest).contains(&next)
                }),
                "impossible date of offspring"
            );
        }
        // A first date is one interval after its creature appeared.
        let maps = std::iter::once((world.active_zone(), &world.zombies)).chain(
            world
                .zones
                .parked
                .iter()
                .map(|(id, zone)| (id.as_str(), &zone.monsters)),
        );
        for (zone, monsters) in maps {
            let Some(population) = life.zones.get(zone) else {
                continue;
            };
            for m in monsters {
                let slot = m.spawn_index;
                let (home, original, born) =
                    migration::origin(&population.visitors, zone, slot, population.born(slot));
                let born = m.mission_pet.as_ref().map_or(born, |p| p.at);
                ensure!(
                    self.next
                        .get(home)
                        .and_then(|dates| dates.get(&original))
                        .map_or(true, |&next| next >= born.saturating_add(first(original))),
                    "offspring due before its parent"
                );
            }
        }
        ensure!(
            self.returned
                .as_ref()
                .map_or(true, |zone| life.zones.contains_key(zone)),
            "return to a map never visited"
        );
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
