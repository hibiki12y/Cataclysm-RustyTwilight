//! Picking, foraging underbrush and the two flowers with rules of their own.

use anyhow::{Context, Result};
use serde_json::Value;

use super::{action, examined, line, square_of, tally, words, Found};
use crate::{
    catalog::forage::{Yield, PICKING},
    world::{
        gates,
        work::{
            Activity, Answer, Finish, Interruption, Job, Order, Plan, Resumed, SavedActivity,
            Target, Words, Work, Worker,
        },
        World,
    },
    BodyPart, Cell, InjuryKind, SpawnKind, MOVES_PER_TURN,
};

const BRUSH: [&str; 1] = ["shrub_wildveggies"];
const DAHLIAS: [&str; 1] = ["flower_dahlia"];
const POPPIES: [&str; 1] = ["flower_poppy"];
const SEASONS: [&str; 4] = ["spring", "summer", "autumn", "winter"];
const WINTER: usize = 3;
/// BN `fall_asleep( 2_hours )` of a poppy, in moves.
const POPPY_SLEEP: u32 = 2 * 60 * 60 * MOVES_PER_TURN;
/// Damage of each leg by the roots of a poppy.
const ROOT_DAMAGE: u16 = 4;

pub(in crate::world::worksite) const PICK: Job = Job {
    id: "forage_pick",
    wave: gates::W_FORAGE,
    name: ("채집", "Pick"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let picks = world.flora_target(worker, target).is_some_and(|(_, cell)| {
            let source = examined(cell).0;
            PICKING.contains(&action(cell))
                && !source.flags.contains("HARVESTED")
                && !source.site.harvest.is_empty()
        });
        if picks {
            line()
        } else {
            Vec::new()
        }
    },
    plan: |world, order| {
        world.pickable(order)?;
        Ok(Plan {
            moves: 10 * MOVES_PER_TURN,
            note: Some(words("5-15초", "5-15 s")),
        })
    },
    start: |_, work| {
        work.total = (5 + work.rolls.below(11) as u32) * MOVES_PER_TURN;
        Ok(())
    },
    ready: |world, work| world.pickable(&work.order).map(drop),
    finish: |world, work| world.pick_plant_clean(work),
    ..Job::PLAIN
};

pub(in crate::world::worksite) const SEARCH: Job = Job {
    id: "forage_search",
    wave: gates::W_FORAGE,
    name: ("덤불 뒤지기", "Forage"),
    activities: &[Activity {
        id: "ACT_FORAGE",
        read: resume_search,
    }],
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if BRUSH.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.searchable(order)?;
        let [low, high] = world.search_divisors();
        let base = world.search_base();
        let seconds = |d: u32| (base / d).div_ceil(MOVES_PER_TURN);
        let span = format!("{}-{}", seconds(high), seconds(low));
        Ok(Plan {
            moves: base / ((low + high) / 2),
            note: Some(Words::new(format!("{span}초"), format!("{span} s"))),
        })
    },
    start: |world, work| {
        let [low, high] = world.search_divisors();
        let divisor = low + work.rolls.below(u64::from(high - low) + 1) as u32;
        work.total = world.search_base() / divisor;
        Ok(())
    },
    ready: |world, work| world.searchable(&work.order),
    pace: |world, work| world.activity_pace("ACT_FORAGE", work.order.worker),
    finish: |world, work| world.search_brush(work),
    ..Job::PLAIN
};

pub(in crate::world::worksite) const DAHLIA: Job = Job {
    id: "forage_dahlia",
    wave: gates::W_FORAGE,
    name: ("달리아 채집", "Pick the dahlia"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if DAHLIAS.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.living_flower(order, &DAHLIAS)?;
        let note = (!world.can_dig_dahlia()).then(|| {
            words(
                "파는 도구가 없어 뿌리는 얻지 못합니다.",
                "Without a digging tool you get no root.",
            )
        });
        Ok(Plan { moves: 0, note })
    },
    ready: |world, work| world.living_flower(&work.order, &DAHLIAS).map(drop),
    finish: |world, work| world.pick_dahlia(work),
    ..Job::PLAIN
};

pub(in crate::world::worksite) const POPPY: Job = Job {
    id: "forage_poppy",
    wave: gates::W_FORAGE,
    name: ("양귀비 꺾기", "Pick the poppy"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| match world.flora_target(worker, target) {
        Some((_, cell)) if POPPIES.contains(&action(cell)) => line(),
        _ => Vec::new(),
    },
    plan: |world, order| {
        world.living_flower(order, &POPPIES)?;
        let note = (world.mouth_resistance() < 5).then(|| {
            words(
                "향에 취해 잠들 수 있습니다.",
                "Its aroma can put you to sleep.",
            )
        });
        Ok(Plan { moves: 0, note })
    },
    ready: |world, work| world.living_flower(&work.order, &POPPIES).map(drop),
    finish: |world, work| world.pick_poppy(work),
    ..Job::PLAIN
};

/// BN keeps the bush of `ACT_FORAGE` in `placement`.
fn resume_search(_: &World<'_>, worker: Worker, saved: &SavedActivity<'_>) -> Result<Resumed> {
    let bush = (saved.absolute)(&saved.row["placement"]).context("foraging outside the floor")?;
    Ok(Resumed {
        order: Order {
            worker,
            target: Target::Square(bush),
            pick: String::new(),
            tool: None,
            answer: Answer::None,
        },
        notes: Value::Null,
    })
}

/// BN looks at the start of each of the ten minutes before `now`, and not at
/// the present moment.
fn rain_sampled(now: u64, rains_at: impl Fn(u64) -> bool) -> bool {
    (1..=10).any(|minute| rains_at(now.saturating_sub(minute * 60 * u64::from(MOVES_PER_TURN))))
}

/// The percentage chance of a find in underbrush: BN `rng(1, 100) <
/// survival * 3 + per - 2`.
fn find_chance(survival: u32, per: u32) -> u32 {
    (survival * 3 + per).saturating_sub(3).min(100)
}

/// The furniture or terrain that a picked plant leaves: `transforms_into`, or
/// for furniture without it nothing. BN makes a hole of a cactus, the one
/// terrain without it, so CRT leaves what smashing it leaves.
fn picked<'a>(world: &World<'a>, mut cell: Cell<'a>) -> Option<Cell<'a>> {
    let data = world.map.catalog();
    let (source, furniture) = examined(cell);
    let next = source.site.transforms_into.as_deref();
    if furniture {
        cell.furniture = next.and_then(|id| data.furniture(id));
    } else {
        let smashed = source.site.bash.as_ref().and_then(|b| b.terrain.as_deref());
        cell.terrain = data.terrain(next.or(smashed)?)?;
    }
    Some(cell)
}

impl<'a> World<'a> {
    /// The list of the present season, and the tile that picking leaves.
    fn pickable(&self, order: &Order) -> Result<(&'a [Yield], Cell<'a>), Words> {
        let (_, cell) = self.flora_square(order, &PICKING)?;
        let source = examined(cell).0;
        let list = &source.site.harvest.0[self.flora_season()];
        let nothing = || {
            words(
                "지금은 거둘 것이 없습니다.",
                "Nothing can be harvested from this now.",
            )
        };
        if source.flags.contains("HARVESTED") || list.is_empty() {
            return Err(nothing());
        }
        Ok((list, picked(self, cell).ok_or_else(nothing)?))
    }

    /// BN `harvest_common`.
    fn pick_plant_clean(&mut self, work: &mut Work) -> Result<Finish> {
        let (list, left) = self.pickable(&work.order)?;
        let at = square_of(&work.order).context("no square")?;
        let skill = self.skill("survival");
        let mut found = Found::default();
        for entry in list {
            for _ in 0..entry.amount(skill, work.rolls.uniform()) {
                self.gather(&entry.drop, entry.no_auto_pickup, &mut found)?;
            }
        }
        self.practice_foraging(work);
        self.edit_site(at, left);
        let mut said = found.said("거둠", "Harvested");
        if found.is_empty() {
            said.push(words(
                "수확할만한 것이 없습니다.",
                "You couldn't harvest anything.",
            ));
        }
        Ok(Finish { said, next: None })
    }

    /// `100000 / (2 * survival + 5)` moves, before the draw of perception.
    fn search_base(&self) -> u32 {
        100_000 / (2 * self.survival() + 5)
    }

    fn search_divisors(&self) -> [u32; 2] {
        let per = u32::from(self.perception());
        [per.max(4), (4 + 2 * per).max(per.max(4))]
    }

    fn searchable(&self, order: &Order) -> Result<(), Words> {
        self.flora_square(order, &BRUSH)?;
        let data = self.map.catalog();
        let season = SEASONS[self.flora_season()];
        data.terrain(&format!("t_underbrush_harvested_{season}"))
            .map(drop)
            .ok_or_else(|| words("뒤질 수 없는 덤불입니다.", "This brush cannot be searched."))
    }

    /// BN `forage_finish`. The season is that of the end of the work.
    fn search_brush(&mut self, work: &mut Work) -> Result<Finish> {
        let at = square_of(&work.order).context("no square")?;
        let mut cell = self.map.at(at).context("outside the map")?;
        let season = SEASONS[self.flora_season()];
        let data = self.map.catalog();
        let roll = 1 + work.rolls.below(100) as u32;
        cell.terrain = data
            .terrain(&format!("t_underbrush_harvested_{season}"))
            .context("missing harvested underbrush")?;
        self.edit_site(at, cell);
        let mut found = Found::default();
        if roll <= find_chance(self.survival(), u32::from(self.perception())) {
            self.drop_group(&format!("forage_{season}"), work, &mut found)?;
        }
        if work.rolls.below(10) == 0 {
            self.drop_group("trash_forest", work, &mut found)?;
        }
        self.practice_foraging(work);
        let mut said = found.said("찾음", "Found");
        if found.is_empty() {
            said.push(words(
                "아무것도 찾지 못했습니다.",
                "You didn't find anything.",
            ));
        }
        Ok(Finish { said, next: None })
    }

    /// One draw of an item group at the feet, as BN `put_items_from_loc`.
    fn drop_group(&mut self, group: &str, work: &mut Work, found: &mut Found) -> Result<()> {
        let data = self.map.catalog();
        for spawn in data.forage_loot(group, self.player, &mut work.rolls)? {
            let kind = data.item_kind(&spawn.id);
            let Some(kind) = kind.filter(|_| data.spawn_enabled(SpawnKind::Item, &spawn.id)) else {
                continue;
            };
            let count = u16::try_from(spawn.count).context("too many foraged items")?;
            if count == 0 {
                continue;
            }
            let first = self.items.last_id + 1;
            self.place_ground_stack(self.player, kind, count)?;
            self.apply_spawn_modifiers(first, &spawn)?;
            tally(&mut found.taken, &self.kind_name(&spawn.id), spawn.count);
        }
        Ok(())
    }

    fn living_flower(&self, order: &Order, actions: &[&str]) -> Result<Cell<'a>, Words> {
        let (_, cell) = self.flora_square(order, actions)?;
        if self.flora_season() == WINTER {
            return Err(words(
                "이 꽃은 죽었습니다. 가져갈 수 없습니다.",
                "This flower is dead.  You can't get it.",
            ));
        }
        Ok(cell)
    }

    fn can_dig_dahlia(&self) -> bool {
        self.carried_quality("DIG") || self.has_mutation("BURROW")
    }

    /// Take the flower away and pick what it gives.
    fn pull_flower(&mut self, work: &Work, drops: &[&str], found: &mut Found) -> Result<()> {
        let at = square_of(&work.order).context("no square")?;
        let mut cell = self.map.at(at).context("outside the map")?;
        cell.furniture = None;
        self.edit_site(at, cell);
        for id in drops {
            self.gather(id, false, found)?;
        }
        Ok(())
    }

    /// BN `flower_dahlia`.
    fn pick_dahlia(&mut self, work: &mut Work) -> Result<Finish> {
        let mut drops = vec!["dahlia_root", "seed_dahlia", "withered"];
        if !self.can_dig_dahlia() {
            drops.remove(0);
        }
        let mut found = Found::default();
        self.pull_flower(work, &drops, &mut found)?;
        Ok(Finish {
            said: found.said("거둠", "Harvested"),
            next: None,
        })
    }

    /// BN `get_env_resist` of the mouth: masks, sealed suits and implants. The
    /// filter of a mask counts only after it was prepared, as BN `gasmask`
    /// sets it. A campaign without that step counts every charged filter.
    fn mouth_resistance(&self) -> u32 {
        let prepared = self.fungal_infections_enabled();
        let clothes: u32 = self
            .worn_armor_ids()
            .filter_map(|id| {
                let kind = self.instance(id)?.kind;
                let damage = self.armor_damage(id).unwrap_or(0);
                Some(u32::from(match self.respirator(kind) {
                    Some((_, mask, filter))
                        if self.tool_charges(id).is_some_and(|n| n > 0)
                            && (!prepared || self.gas_mask(id).is_some_and(|m| m.active)) =>
                    {
                        mask.environmental_protection_with(damage, filter)
                    }
                    Some((_, mask, _)) => mask.environmental_protection(damage),
                    None if self.armor_stats(kind)?.covers_mouth() => {
                        self.armor_profile(kind)?.environmental_protection(damage)
                    }
                    None => 0,
                }))
            })
            .sum();
        let implants: u32 = self
            .installed_bionics()
            .filter(|(b, _)| !b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
            .flat_map(|(b, _)| &b.env_protec)
            .filter(|(part, _)| part == "mouth")
            .map(|&(_, n)| u32::from(n))
            .sum();
        clothes + implants
    }

    /// BN `sum_conditions` over the last ten minutes: any rain counts.
    fn rained_lately(&self) -> bool {
        let Some(sky) = &self.environment else {
            return false;
        };
        rain_sampled(self.elapsed_moves, |at| {
            let weather = self.map.catalog().weather_at(sky.calendar, sky.seed, at);
            weather.rain && !weather.acidic && weather.precipitation > 0
        })
    }

    /// BN `flower_poppy`. The roots hurt after the sleep has begun, and that
    /// wakes the sleeper at once unless a painkiller of at least the damage
    /// hides it.
    fn pick_poppy(&mut self, work: &mut Work) -> Result<Finish> {
        let resist = self.mouth_resistance();
        let odds = if self.rained_lately() { 6 } else { 3 };
        let caught = work.rolls.below(odds) == 0 && resist < 5;
        let mut found = Found::default();
        self.pull_flower(work, &["poppy_bud", "withered"], &mut found)?;
        let mut said = Vec::new();
        if resist < 10 {
            said.push(words(
                "이 꽃에선 황홀한 향기가 난다.",
                "This flower has a heady aroma.",
            ));
        }
        said.extend(found.said("거둠", "Harvested"));
        if caught {
            said.push(words("잠에 들어버렸습니다...", "You fall asleep…"));
            said.push(words(
                "다리가 양귀비 뿌리로 뒤덮였다!",
                "Your legs are covered in the poppy's roots!",
            ));
            self.poppy_roots()?;
        }
        Ok(Finish { said, next: None })
    }

    fn poppy_roots(&mut self) -> Result<()> {
        let painkiller = self
            .needs()
            .and_then(|n| n.effect_symptoms)
            .map_or(0, |s| s.painkiller);
        for leg in [BodyPart::LegL, BodyPart::LegR] {
            if self.injuries().is_some() {
                self.effect_hurt(leg, i32::from(ROOT_DAMAGE), false);
            } else {
                self.receive_damage(leg, ROOT_DAMAGE, InjuryKind::Bash);
            }
        }
        if self.hp == 0 {
            return Ok(());
        }
        // The clock clears the report of harm, so keep it.
        let harm = self.damage_taken;
        if painkiller >= ROOT_DAMAGE {
            self.poppy_sleep()?;
        }
        // BN also takes 50 moves. A sleeper who died has none left, and an
        // error here would take the whole picking back.
        if self.hp > 0 {
            self.advance_time(50)?;
        }
        self.damage_taken = self.damage_taken.saturating_add(harm);
        Ok(())
    }

    /// Where the sleep rules of `sm-sleep` connect: two hours that nobody chose.
    fn poppy_sleep(&mut self) -> Result<()> {
        // A rider never gets here: the job refuses them.
        if self.needs().is_some() {
            self.sleep(POPPY_SLEEP)
        } else {
            self.advance_time(POPPY_SLEEP)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the chance to find something in underbrush. Why: BN compares a die
    /// from 1 to 100 with a strict `<`. How: values counted by hand.
    #[test]
    fn find_chance_follows_bn() {
        for (survival, per, want) in [(0, 8, 5), (5, 10, 22), (0, 1, 0), (10, 8, 35), (34, 8, 100)]
        {
            assert_eq!(find_chance(survival, per), want, "{survival} {per}");
        }
    }

    /// What: which moments count as recent rain for the poppy. Why: BN's
    /// `sum_conditions` takes ten samples and leaves out the present one. How:
    /// rain at one moment only, some minutes before now.
    #[test]
    fn rain_of_this_very_moment_does_not_count() {
        let minute = 60 * u64::from(MOVES_PER_TURN);
        let now = 100 * minute;
        for (ago, want) in [(0, false), (1, true), (10, true), (11, false)] {
            let got = rain_sampled(now, |at| at == now - ago * minute);
            assert_eq!(got, want, "{ago}");
        }
    }
}
