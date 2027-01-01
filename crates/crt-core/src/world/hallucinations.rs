//! Hallucination monsters spawned by `hallu` (BN `game::spawn_hallucination`
//! and `eff_fun_hallu` in `src/player_hardcoded_effects.cpp`).
//!
//! Hallucinations disappear on death without leaving a corpse, loot, death
//! burst or kill credit. They are persisted with their birth record only under
//! `gates::COMBAT_HALLUCINATIONS`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    gates,
    news::{HalluNews, WorldNews},
    suffer::{stream, Suffering},
    Monster, World,
};
use crate::{random::Random, Point, MOVES_PER_TURN};

/// BN `eff_fun_hallu`, once for each second that the effect runs.
pub(in crate::world) const TRIP: Suffering = Suffering {
    name: "hallu",
    wave: gates::COMBAT_HALLUCINATIONS,
    applies: |w| w.has_modifier_span("hallu"),
    act: |w, second, rolls| w.trip_second(second, rolls),
};

/// Birth record of a hallucination monster, omitted from snapshots when absent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Hallucination {
    /// Monster id of the phantasm.
    pub kind: String,
    /// Elapsed world moves when the phantasm appeared.
    pub born_at: u64,
}

/// Exact BN `eff_fun_hallu` spawn rule: spawns with 1/50 probability per turn
/// during the peak window `0.3 * total < remaining < 0.8 * total`.
pub(in crate::world) fn hallu_spawn_due(remaining_s: u64, total_s: u64, rng: &mut Random) -> bool {
    if total_s == 0 {
        return false;
    }
    let comedown = total_s.saturating_mul(3) / 10;
    let peak = total_s.saturating_mul(8) / 10;
    remaining_s > comedown && remaining_s < peak && rng.below(50) == 0
}

impl Monster<'_> {
    /// Whether this creature is a hallucination (BN `monster::is_hallucination`).
    pub fn is_hallucination(&self) -> bool {
        self.hallucination.is_some()
    }

    /// A summon or a hallucination. It is no part of the population of its
    /// area, so no record may name it after it is gone.
    pub(in crate::world) fn is_passing(&self) -> bool {
        self.summon.is_some() || self.is_hallucination()
    }
}

/// Dedicated non-overlapping slot range above `Summons` (`128` slots) and below `Bodies`.
const FIRST: usize = super::lifecycle::SlotRange::Summons.start() + 0x10_0000;
const MAX: usize = 4096;

impl<'a> World<'a> {
    /// Next free hallucination slot in `[FIRST, FIRST + MAX)`.
    fn next_hallucination_slot(&self) -> Result<usize> {
        (FIRST..FIRST + MAX)
            .find(|&slot| !self.zombies.iter().any(|m| m.spawn_index == slot))
            .context("too many hallucinations")
    }

    /// Spawn a hallucination monster at `at` (no loot, no corpse, no kill
    /// credit). Returns the index in `self.zombies`.
    pub fn spawn_hallucination(&mut self, kind: &str, at: Point) -> Result<usize> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucinations require a newer rule wave"
        );
        ensure!(
            self.map.at(at).is_some()
                && self.map.standing_cost(at).is_some()
                && at != self.player
                && self.npc_at(at).is_none()
                && self.vehicle_at(at).is_none(),
            "invalid hallucination position"
        );
        ensure!(
            !self.zombies.iter().any(|m| m.position == at),
            "hallucination position is occupied"
        );
        let def = self
            .map
            .catalog()
            .monster_definition(kind)
            .with_context(|| format!("unknown hallucination monster {kind}"))?;
        let slot = self.next_hallucination_slot()?;
        let mut actor = Monster::from_definition(slot, at, def);
        actor.hallucination = Some(Hallucination {
            kind: def.id.clone(),
            born_at: self.elapsed_moves,
        });
        let index = self.zombies.partition_point(|m| m.spawn_index < slot);
        self.zombies.insert(index, actor);
        Ok(index)
    }

    /// Reconstruct a saved hallucination monster during snapshot restore.
    pub(super) fn restore_hallucination(
        &self,
        hallu: &Hallucination,
        position: Point,
        slot: usize,
        paused_at: u64,
    ) -> Result<Monster<'a>> {
        ensure!(
            self.in_wave(gates::COMBAT_HALLUCINATIONS),
            "hallucinations require a newer rule wave"
        );
        ensure!(
            (FIRST..FIRST + MAX).contains(&slot),
            "invalid hallucination slot"
        );
        ensure!(hallu.born_at <= paused_at, "invalid hallucination birth");
        let def = self
            .map
            .catalog()
            .monster_definition(&hallu.kind)
            .with_context(|| format!("unknown hallucination monster {}", hallu.kind))?;
        let mut actor = Monster::from_definition(slot, position, def);
        actor.hallucination = Some(hallu.clone());
        Ok(actor)
    }

    /// Whether a hallucination stands at `p`.
    pub fn is_hallucination_at(&self, p: Point) -> bool {
        self.zombies
            .iter()
            .any(|m| m.position == p && m.is_hallucination())
    }

    /// Remove a hallucination immediately without corpse, loot or kill credit.
    pub(super) fn vanish_hallucination(&mut self, index: usize) -> bool {
        if self
            .zombies
            .get(index)
            .is_some_and(Monster::is_hallucination)
        {
            self.zombies.remove(index);
            return true;
        }
        false
    }

    /// One second of the trip: the lines of BN's phases, and during the peak a
    /// new hallucination now and then.
    fn trip_second(&mut self, second: u64, mut rolls: Random) {
        let Some((remaining, total)) = self.effect_window("hallu", second) else {
            return;
        };
        let comeup = total * 9 / 10;
        let line = if remaining == comeup + (total - comeup) / 2 {
            HalluNews::Strange
        } else if remaining == comeup {
            if rolls.below(2) == 0 {
                HalluNews::Dreamlike
            } else if rolls.below(3) == 0 {
                HalluNews::Nostalgic
            } else if rolls.below(5) == 0 {
                HalluNews::Breathing
            } else {
                HalluNews::Wrong
            }
        } else if remaining == total * 8 / 10 {
            // BN `visuals` lasts until the comedown.
            let visuals = total * 8 / 10 - total * 3 / 10;
            self.dose_effect("visuals", visuals.try_into().unwrap_or(u32::MAX), None);
            HalluNews::Fractals
        } else if remaining == total * 3 / 10 {
            if rolls.below(42) == 0 {
                HalluNews::Boring
            } else {
                HalluNews::Normal
            }
        } else {
            if remaining > total * 8 / 10 && remaining < comeup {
                self.trip_stomach(second, &mut rolls);
            }
            self.tick_hallucinations(remaining, total, &mut rolls);
            return;
        };
        self.tell_news_at(second * u64::from(MOVES_PER_TURN), WorldNews::Hallu(line));
    }

    /// BN's upset stomach on the way up: only with food in it, and one time
    /// in six it comes up.
    fn trip_stomach(&mut self, second: u64, rolls: &mut Random) {
        if !self.needs.as_ref().is_some_and(|n| n.stomach_kcal > 0) {
            return;
        }
        if rolls.below(1200) != 0 && rolls.below(300) != 0 {
            return;
        }
        self.tell_news_at(
            second * u64::from(MOVES_PER_TURN),
            WorldNews::Hallu(HalluNews::Sick),
        );
        let up = rolls.below(6) == 0;
        if let Some(needs) = &mut self.needs {
            needs.charge_needs(-20, 0, 0);
            if up {
                needs.vomit();
            }
        }
    }

    /// Tick BN `eff_fun_hallu` spawning for the current second: with 1/100
    /// chance an `NC_HALLU` NPC (`game.cpp:7813-7831`), otherwise any species
    /// without `NOT_HALLUCINATION`, within ten squares of the survivor.
    fn tick_hallucinations(&mut self, remaining_s: u64, total_s: u64, rng: &mut Random) {
        if !hallu_spawn_due(remaining_s, total_s, rng) {
            return;
        }
        let dx = rng.below(21) as i32 - 10;
        let dy = rng.below(21) as i32 - 10;
        let (Ok(x), Ok(y)) = (
            u16::try_from(i32::from(self.player.x) + dx),
            u16::try_from(i32::from(self.player.y) + dy),
        ) else {
            return;
        };
        let at = Point { x, y };
        if rng.below(100) == 0 && self.spawn_hallucination_npc(at).is_ok() {
            return;
        }
        let catalog = self.map.catalog();
        let possible = || {
            catalog
                .monster_definitions()
                .filter(|def| !def.flags.contains("NOT_HALLUCINATION"))
        };
        let count = possible().count() as u64;
        if count == 0 {
            return;
        }
        let Some(kind) = possible().nth(rng.below(count) as usize) else {
            return;
        };
        let _ = self.spawn_hallucination(&kind.id, at);
    }

    /// Whether the survivor is in the peak window of `hallu` (`0.3 * total <
    /// rem < 0.8 * total`).
    pub fn hallu_peak(&self) -> bool {
        self.hallu_peak_modifier_at(self.elapsed_moves).is_some()
    }

    /// Whether BN's `visuals` screen effect is active on the survivor.
    pub fn visuals_active(&self) -> bool {
        self.native_modifier_active("visuals")
    }

    /// BN `eff_fun_hallu` peak stat penalties (`player_hardcoded_effects.cpp:290-303`):
    /// `per -2, int -1, dex -2, str -1`.
    pub(in crate::world) fn hallu_peak_modifier_at(
        &self,
        moves: u64,
    ) -> Option<super::ailments::NativeModifier<'static>> {
        if !self.in_wave(gates::COMBAT_HALLUCINATIONS) {
            return None;
        }
        let (remaining, total) = self.effect_window("hallu", moves / u64::from(MOVES_PER_TURN))?;
        (remaining > total * 3 / 10 && remaining < total * 8 / 10).then_some(
            super::ailments::NativeModifier {
                id: "hallu",
                part: "num_bp",
                remaining_moves: 0,
                intensity: 1,
                resisted: false,
                strength: -1,
                dexterity: -2,
                perception: -2,
                intelligence: -1,
                speed: 0,
            },
        )
    }

    /// The turn of a hallucination: it walks up to the survivor and strikes
    /// without harm. As BN, it can fade away at each action, and more often
    /// after a blow.
    pub(super) fn phantom_act(&mut self, slot: usize, now: u64) {
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rolls = stream(seed ^ slot as u64, "phantom", now);
        while let Some(index) = self.monster_index(slot).filter(|_| self.hp > 0) {
            let actor = &self.zombies[index];
            let at = actor.position;
            let fleeing = self.in_wave(gates::ITEMS_COOKER_VISIONS)
                && actor.retreat_until().is_some_and(|until| now <= until);
            let near = !fleeing && reach(at, self.player) <= 1;
            let cost = if near {
                u32::from(actor.melee_stats().attack_cost).max(1)
            } else {
                MOVES_PER_TURN
            };
            if !self.zombies[index].spend(cost) {
                return;
            }
            if rolls.below(25) == 0 {
                self.vanish_hallucination(index);
                return;
            }
            if near {
                let id = self.zombies[index].kind.id().to_owned();
                self.tell_news_at(now, WorldNews::PhantomHit(id));
                if rolls.below(7) == 0 {
                    self.vanish_hallucination(index);
                    return;
                }
            } else if let Some(next) = self.phantom_step(at, fleeing) {
                self.zombies[index].position = next;
            }
        }
    }

    /// A retreating phantom gains distance instead of closing for a blow.
    fn phantom_step(&self, at: Point, fleeing: bool) -> Option<Point> {
        let score = |p| {
            let distance = reach(p, self.player);
            if fleeing {
                u16::MAX - distance
            } else {
                distance
            }
        };
        let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)));
        around
            .filter_map(|(dx, dy)| {
                Some(Point {
                    x: u16::try_from(i32::from(at.x) + dx).ok()?,
                    y: u16::try_from(i32::from(at.y) + dy).ok()?,
                })
            })
            .filter(|&p| {
                score(p) < score(at)
                    && p != self.player
                    && self.map.standing_cost(p).is_some()
                    && self.npc_at(p).is_none()
                    && self.vehicle_at(p).is_none()
                    && !self.zombies.iter().any(|m| m.position == p)
            })
            .min_by_key(|&p| score(p))
    }
}

/// Squares between two places, with diagonals as one.
fn reach(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exact BN `eff_fun_hallu` window: only spawns when `0.3 * total < remaining < 0.8 * total`.
    #[test]
    fn hallu_spawn_window_matches_bn() {
        let total = 21_600;
        let mut rng = Random(42);
        let hits = |rem: u64, rng: &mut Random| {
            (0..200)
                .filter(|_| hallu_spawn_due(rem, total, rng))
                .count()
        };
        assert_eq!(hits(total * 9 / 10, &mut rng), 0);
        assert_eq!(hits(total * 8 / 10, &mut rng), 0);
        assert_eq!(hits(total * 3 / 10, &mut rng), 0);
        assert!(hits(total / 2, &mut rng) > 0);
    }

    /// Killing a hallucination through `kill_monster` (`remove_slain_monster`)
    /// leaves zero corpse, zero loot, and zero kill count, and a hallucination
    /// spawned after killing the highest-slot initial monster gets a slot in
    /// `[FIRST, FIRST + MAX)` without colliding.
    #[test]
    fn killing_hallucination_via_death_path_leaves_no_trace_or_slot_collision() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["....."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_settlement(crate::Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();

        w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie").unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
        let highest = w.zombies[1].spawn_index;
        w.kill_monster(1);
        assert_eq!(w.zombies.len(), 1);

        let idx = w
            .spawn_hallucination("mon_zombie", Point { x: 3, y: 0 })
            .unwrap();
        let slot = w.zombies[idx].spawn_index;
        assert!((FIRST..FIRST + MAX).contains(&slot));
        assert_ne!(slot, highest);

        let items_before = w.instances().count();
        let kills_before = w.kills();
        let mut blasts = crate::world::ranged::BlastQueue::default();
        assert_eq!(
            w.hit_in(
                idx,
                u32::from(w.zombies[idx].hp),
                crate::world::death::KillCredit::Survivor,
                &mut blasts
            ),
            crate::Outcome::Killed
        );
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.instances().count(), items_before);
        assert_eq!(w.kills(), kills_before);
    }

    /// A hallucination spawned with `spawn_hallucination` uses `[FIRST, FIRST + MAX)`
    /// and rejects slots outside that range on `restore_hallucination`.
    #[test]
    fn restore_hallucination_rejects_physical_slot() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let hallu = Hallucination {
            kind: "mon_zombie".to_owned(),
            born_at: 0,
        };
        assert!(w
            .restore_hallucination(&hallu, Point { x: 1, y: 0 }, 0, 0)
            .is_err());
        assert!(w
            .restore_hallucination(&hallu, Point { x: 1, y: 0 }, FIRST, 0)
            .is_ok());
    }
    /// What: the commands on animals pass over a hallucination. Why: BN
    /// `critter_at` finds none, and a leash or bag on it would be gone with it.
    /// How: compare a tame dog with an imagined one.
    #[test]
    fn commands_on_animals_pass_over_a_hallucination() {
        let data = crate::catalog::checkout::data();
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_dog").unwrap();
        w.spawn_hallucination("mon_dog", Point { x: 2, y: 0 })
            .unwrap();
        for m in &mut w.zombies {
            let real = !m.is_hallucination();
            m.timers.care = Some(crate::world::mounts::Care {
                fed_until: 1,
                ..Default::default()
            });
            assert_eq!(m.leash_pet(), real);
            assert!(m.leash_pet_in_save());
        }
    }
}
