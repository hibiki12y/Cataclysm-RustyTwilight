//! BN's work helpers (`get_crafting_helpers`, `activity_speed::calc_assistants_factor`)
//! and construction experience / assistant time multipliers (`src/construction.cpp`).
//!
//! No new saved state is introduced: `BuildActivity` already tracks `worked`,
//! `bonus`, and `total`, and residents are queried live from `community`.

use super::World;
use crate::{
    world::{community::Duty, gates},
    Construction,
};

/// BN `PICKUP_RANGE`: helpers must satisfy `rl_dist(npc, who) < PICKUP_RANGE`.
const PICKUP_RANGE: i32 = 6;

/// BN `10_minutes` in moves (`10 * 60 * 100`).
const TEN_MINUTES_MOVES: f32 = 60_000.0;

/// BN `activity_speed::calc_assistants_factor` (`src/activity_speed.cpp:293-307`).
pub(super) fn assistants_factor(count: u32, speech: i32) -> f32 {
    if count == 0 {
        return 1.0;
    }
    let n = count as f32;
    let mut f = 0.5 * n.powi(3) - 7.0 * n.powi(2) + 45.0 * n;
    // range [0.8:1.2] based on speech
    f *= 0.8 + 0.04 * speech as f32;
    1.0 + f.clamp(0.0, 200.0) / 100.0
}

/// BN `construction_assistant_time_multiplier` (`src/construction.cpp:153-168`).
pub(in crate::world) fn construction_assistant_multiplier(helpers: usize) -> f32 {
    if helpers >= 2 {
        0.4
    } else if helpers == 1 {
        0.75
    } else {
        1.0
    }
}

/// BN `complete_construction` XP formula (`src/construction.cpp:1686-1693`).
/// Returns `(skill_id, amount, level_cap)` triples for every required skill.
pub(in crate::world) fn construction_xp_entries(plan: &Construction) -> Vec<(&str, u32, u8)> {
    let built_time = plan.duration_moves as f32;
    plan.skills
        .iter()
        .map(|(skill, &level)| {
            let amt =
                ((10.0 + 15.0 * f32::from(level)) * (1.0 + built_time / TEN_MINUTES_MOVES)) as u32;
            let cap = (f32::from(level) * 1.25) as u8;
            (skill.as_str(), amt, cap)
        })
        .collect()
}

impl<'a> World<'a> {
    /// IDs of living, awake, friendly following/settled residents in the
    /// active zone within `PICKUP_RANGE` with clear line of sight, capped at
    /// `max` (deterministic order by `npc.id`).
    pub(in crate::world) fn work_helpers(&self, max: u32) -> Vec<u32> {
        if max == 0 || !self.in_wave(gates::ITEMS_WORK_HELPERS) {
            return Vec::new();
        }
        let zone = self.active_zone();
        let mut ids = Vec::new();
        for npc in self.npcs() {
            if ids.len() >= max as usize {
                break;
            }
            if !npc.alive()
                || npc.hostile
                || npc.zone != zone
                || npc.needs.sleeping
                || !matches!(npc.duty, Duty::Follow | Duty::Settled)
            {
                continue;
            }
            let dx = (i32::from(npc.position.x) - i32::from(self.player.x)).abs();
            let dy = (i32::from(npc.position.y) - i32::from(self.player.y)).abs();
            if dx.max(dy) >= PICKUP_RANGE {
                continue;
            }
            if !self.sees(self.player, npc.position) {
                continue;
            }
            ids.push(npc.id);
        }
        ids
    }

    /// Award BN `complete_construction` skill experience to the survivor for
    /// all required skills of `plan`. Residents in CRT have no per-skill XP
    /// map (and `saved_state: "none"` keeps snapshots unchanged).
    pub(in crate::world) fn award_construction_xp(&mut self, plan: &Construction) {
        if !self.in_wave(gates::ITEMS_WORK_HELPERS) {
            return;
        }
        for (skill, amt, cap) in construction_xp_entries(plan) {
            self.practice(skill, amt, cap);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::{
        character::CharacterProfile,
        work::{Pace, Worker},
        world::Wave,
        Calendar, Catalog, MapSpec, Point, Survivor,
    };

    fn catalog() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_maps(&root).unwrap().0
        })
    }

    fn setup(wave: Wave, rows: &[&str]) -> World<'static> {
        let data = catalog();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        let profile = CharacterProfile::valley(Survivor::new(data), 0);
        w.set_survivor(profile.survivor(data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        w
    }

    fn fixed(pace: Pace) -> u32 {
        match pace {
            Pace::Fixed(n) | Pace::Worker(n) => n,
        }
    }

    /// Why: BN's `calc_assistants_factor` (`src/activity_speed.cpp:293-307`)
    /// scales helper bonuses by worker speech and caps at +200%.
    /// How: compare 0/1/2/8 helpers at speech 0, 5, and 10.
    #[test]
    fn assistants_factor_matches_bn_formula() {
        assert_eq!(assistants_factor(0, 0), 1.0);
        // 1 helper: f = 0.5 - 7 + 45 = 38.5
        // speech 0 -> 0.8 * 38.5 = 30.8 -> 1.308
        assert!((assistants_factor(1, 0) - 1.308).abs() < 1e-4);
        // speech 5 -> 1.0 * 38.5 = 38.5 -> 1.385
        assert!((assistants_factor(1, 5) - 1.385).abs() < 1e-4);
        // speech 10 -> 1.2 * 38.5 = 46.2 -> 1.462
        assert!((assistants_factor(1, 10) - 1.462).abs() < 1e-4);
        // Capped at +200% -> 3.0
        assert_eq!(assistants_factor(8, 10), 3.0);
    }

    /// Why: `work_helpers` must only count awake, nearby, visible obeying
    /// residents up to `max_assistants`, and must leave uncapped activities
    /// and earlier waves unchanged.
    /// How: spawn following NPCs near/sleeping/behind a wall/far, compare
    /// `ACT_CLEAR_RUBBLE` (`max_assistants: 8`), `ACT_CHOP_TREE` (no
    /// `max_assistants`), `ACT_READ` (`max_assistants: 0`), and wave `0.209.0`.
    #[test]
    fn nearby_awake_helpers_speed_up_capped_activities_only_in_wave() {
        let mut w = setup(
            Wave::CURRENT,
            &["............", "....#.......", "............"],
        );
        let solo_rubble = fixed(w.activity_pace("ACT_CLEAR_RUBBLE", Worker::Survivor));
        let solo_chop = fixed(w.activity_pace("ACT_CHOP_TREE", Worker::Survivor));
        let solo_read = fixed(w.activity_pace("ACT_READ", Worker::Survivor));

        // 1 awake visible helper within PICKUP_RANGE (dx=1, dy=0).
        let h1 = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        w.npc_mut(h1).duty = Duty::Follow;
        let one_rubble = fixed(w.activity_pace("ACT_CLEAR_RUBBLE", Worker::Survivor));
        let one_chop = fixed(w.activity_pace("ACT_CHOP_TREE", Worker::Survivor));
        let one_read = fixed(w.activity_pace("ACT_READ", Worker::Survivor));
        assert!(
            one_rubble > solo_rubble,
            "expected helper to speed up clearing rubble"
        );
        assert_eq!(one_chop, solo_chop, "ACT_CHOP_TREE has no max_assistants");
        assert_eq!(one_read, solo_read, "ACT_READ has max_assistants 0");

        // Sleeping helper does not count.
        let sleeper = w
            .spawn_npc("survivor_camper", Point { x: 1, y: 0 })
            .unwrap();
        w.npc_mut(sleeper).duty = Duty::Follow;
        w.npc_mut(sleeper).needs.sleeping = true;
        assert_eq!(w.work_helpers(4), vec![h1]);

        // Far helper (dx=7 >= PICKUP_RANGE 6) does not count.
        let far = w
            .spawn_npc("survivor_camper", Point { x: 8, y: 1 })
            .unwrap();
        w.npc_mut(far).duty = Duty::Follow;
        assert_eq!(w.work_helpers(4), vec![h1]);

        // Higher speech increases the helper bonus.
        w.training
            .as_mut()
            .unwrap()
            .skills
            .insert("speech".into(), 10);
        let speech_rubble = fixed(w.activity_pace("ACT_CLEAR_RUBBLE", Worker::Survivor));
        assert!(
            speech_rubble > one_rubble,
            "speech 10 ({speech_rubble}) should exceed speech 0 ({one_rubble})"
        );

        // Additional awake helpers cap at max_assistants.
        let h2 = w
            .spawn_npc("survivor_camper", Point { x: 1, y: 2 })
            .unwrap();
        w.npc_mut(h2).duty = Duty::Follow;
        let h3 = w
            .spawn_npc("survivor_camper", Point { x: 0, y: 1 })
            .unwrap();
        w.npc_mut(h3).duty = Duty::Follow;
        let max_assist = catalog()
            .activity_rule("ACT_CLEAR_RUBBLE")
            .unwrap()
            .pace
            .as_ref()
            .unwrap()
            .max_assistants;
        assert_eq!(max_assist, 8);
        assert_eq!(w.work_helpers(max_assist).len(), 3);
        assert_eq!(w.work_helpers(2).len(), 2);

        // Earlier wave ignores helpers completely.
        let mut old = setup(
            Wave::of_release("0.209.0").unwrap(),
            &["......", "......", "......"],
        );
        let old_solo = fixed(old.activity_pace("ACT_CLEAR_RUBBLE", Worker::Survivor));
        let oh = old
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        old.npc_mut(oh).duty = Duty::Follow;
        assert_eq!(
            fixed(old.activity_pace("ACT_CLEAR_RUBBLE", Worker::Survivor)),
            old_solo
        );
        assert!(old.work_helpers(8).is_empty());
    }

    /// Why: BN `construction_assistant_time_multiplier` gives 1.0/0.75/0.4 for
    /// 0/1/2+ helpers and `complete_construction` awards skill XP using
    /// `(10 + 15 * level) * (1 + time / 60000)` capped at `level * 1.25`.
    /// How: check helper count timing on real `construction_time`, award XP
    /// for a shipped skilled construction, and verify `0.209.0` leaves both off.
    #[test]
    fn construction_time_and_xp_follow_bn_and_gate_on_wave() {
        assert_eq!(construction_assistant_multiplier(0), 1.0);
        assert_eq!(construction_assistant_multiplier(1), 0.75);
        assert_eq!(construction_assistant_multiplier(2), 0.4);
        assert_eq!(construction_assistant_multiplier(5), 0.4);

        let mut w = setup(Wave::CURRENT, &["......", "......", "......"]);
        let base_time = w.construction_time(60_000);
        assert_eq!(base_time, 60_000);

        let h1 = w
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        w.npc_mut(h1).duty = Duty::Follow;
        let one_time = w.construction_time(60_000);
        assert!(
            one_time < base_time,
            "1 helper should reduce time ({one_time})"
        );
        assert_eq!(one_time, 45_113); // ceil(60000 * 100 / 133)

        let h2 = w
            .spawn_npc("survivor_camper", Point { x: 0, y: 1 })
            .unwrap();
        w.npc_mut(h2).duty = Duty::Follow;
        let two_time = w.construction_time(60_000);
        assert!(
            two_time < one_time,
            "2 helpers should reduce time further ({two_time})"
        );
        assert_eq!(two_time, 24_000); // ceil(60000 * 100 / 250)

        // XP award for a real shipped construction with a required skill > 0.
        let plan = catalog()
            .constructions()
            .find(|c| c.skills.values().any(|&lvl| lvl > 0))
            .expect("shipped skilled construction");
        let (skill, &lvl) = plan.skills.iter().find(|(_, &l)| l > 0).unwrap();
        w.training
            .as_mut()
            .unwrap()
            .skills
            .insert(skill.clone(), lvl.saturating_sub(1));
        let before = w.training().map_or((0, 0), |t| {
            (t.level(skill), t.practice.get(skill).copied().unwrap_or(0))
        });
        w.award_construction_xp(plan);
        let after = w.training().map_or((0, 0), |t| {
            (t.level(skill), t.practice.get(skill).copied().unwrap_or(0))
        });
        assert!(
            after > before,
            "expected XP gain for {skill} (before={before:?}, after={after:?})"
        );

        // Earlier wave: time unchanged, no XP granted.
        let mut old = setup(
            Wave::of_release("0.209.0").unwrap(),
            &["......", "......", "......"],
        );
        let oh = old
            .spawn_npc("survivor_camper", Point { x: 2, y: 1 })
            .unwrap();
        old.npc_mut(oh).duty = Duty::Follow;
        assert_eq!(old.construction_time(60_000), 60_000);
        old.training
            .as_mut()
            .unwrap()
            .skills
            .insert(skill.clone(), lvl.saturating_sub(1));
        let obefore = old.training().map_or((0, 0), |t| {
            (t.level(skill), t.practice.get(skill).copied().unwrap_or(0))
        });
        old.award_construction_xp(plan);
        let oafter = old.training().map_or((0, 0), |t| {
            (t.level(skill), t.practice.get(skill).copied().unwrap_or(0))
        });
        assert_eq!(obefore, oafter);
    }
}
