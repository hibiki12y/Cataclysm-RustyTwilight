//! Epoch-validated speculative read-phase planning for monster turns (`[SAFE-PARALLEL-6]`).
//!
//! Runs pure `&World` sensing (`sees_survivor`, `perceived_target`) and route
//! planning (`plan_route`) concurrently across up to `DEFAULT_TURN_CAP` threads
//! when at least `MONSTER_THRESHOLD` monsters are eligible in a slice. The
//! sequential `spawn_index` commit loop consumes cached values only when every
//! epoch and actor precondition still matches, falling back live on any mismatch.

use super::{
    gait::{adjacent, offset},
    range, World, MEMORY,
};
use crate::{
    parallel::{fnv1a_64, par_map_indexed, Options},
    MonsterAttitude, Point,
};

/// Minimum eligible monsters required before entering the parallel read phase in tests
/// or when active monsters warrant parallel work.
pub(super) const MONSTER_THRESHOLD: usize = 8;

/// Production monster-count threshold before paying `std::thread::scope` spawn/join
/// overhead on per-second turns. Below this count serial live evaluation is faster
/// than spawning worker threads every second.
#[cfg(not(test))]
const PAR_MONSTER_THRESHOLD: usize = 64;

/// Production chunk grain for parallel speculative monster planning.
#[cfg(not(test))]
const PAR_GRAIN: usize = 8;

/// Sensing/pursuit proximity radius (tiles) used to gauge active monster workload.
const ACTIVE_WORK_RANGE: u16 = 40;

/// Precondition key guarding a cached `sees_survivor` + `perceived_target` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SightKey {
    topology: (u64, u64),
    sight_epoch: u64,
    sound_epoch: u64,
    scent_at: u64,
    light_hash: u64,
    player: Point,
    hp: u16,
    damage_taken: u16,
    visibility: u32,
    invis_flags: u8,
    now: u64,
    actor_kind: u64,
    actor_pos: Point,
    actor_hp: u16,
    actor_vision_night: u16,
    actor_sight_flags: u8,
}

/// Precondition key guarding a cached `plan_route` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RouteKey {
    topology: (u64, u64),
    actor_kind: u64,
    actor_pos: Point,
    actor_hp: u16,
    actor_speed: u16,
    attitude: MonsterAttitude,
    buried: bool,
    actor_flags: u8,
    goal: Point,
}

/// Cached `plan_route` output for one monster slot.
#[derive(Clone, Debug)]
pub(super) struct RoutePlan {
    key: RouteKey,
    pub(super) route: Option<Vec<Point>>,
}

/// Cached sensing and routing output for one eligible monster slot.
#[derive(Clone, Debug)]
pub(super) struct SpeculativePlan {
    pub(super) slot: usize,
    sight_key: SightKey,
    sees_player: bool,
    perceived: Option<Point>,
    route: Option<RoutePlan>,
}

fn invis_flags(world: &World<'_>, now: u64) -> u8 {
    u8::from(world.native_invisible_at(now) != 0)
        | (u8::from(world.has_spell_effect("invisibility")) << 1)
        | (u8::from(world.artifact_invisible()) << 2)
        | (u8::from(world.bionic_active("bio_cloak")) << 3)
        | (u8::from(world.effect_invisible()) << 4)
}

fn actor_sight_flags(world: &World<'_>, index: usize, now: u64) -> u8 {
    let actor = &world.zombies[index];
    u8::from(actor.blinded(world.map.catalog()))
        | (u8::from(actor.native_blind_moves(now) > 0) << 1)
        | (u8::from(actor.sightless(now)) << 2)
        | (u8::from(actor.deafened(now)) << 3)
}

fn actor_route_flags(world: &World<'_>, index: usize) -> u8 {
    let actor = &world.zombies[index];
    u8::from(world.gait_flag(actor, "FLIES"))
        | (u8::from(world.gait_flag(actor, "CLIMBS")) << 1)
        | (u8::from(world.gait_flag(actor, "PATH_AVOID_DANGER_1")) << 2)
        | (u8::from(world.gait_flag(actor, "PATH_AVOID_DANGER_2")) << 3)
        | (u8::from(world.gait_flag(actor, "SEES")) << 4)
        | (u8::from(world.gait_flag(actor, "STATIONARY")) << 5)
}

fn sight_key(world: &World<'_>, index: usize, now: u64, light_hash: u64) -> SightKey {
    let actor = &world.zombies[index];
    SightKey {
        topology: world.topology_epoch_pair(),
        sight_epoch: world.sight_epoch(),
        sound_epoch: world.sound_epoch(),
        scent_at: world.scent_timestamp(),
        light_hash,
        player: world.player,
        hp: world.hp,
        damage_taken: world.damage_taken,
        visibility: world.survivor_visibility(),
        invis_flags: invis_flags(world, now),
        now,
        actor_kind: fnv1a_64(actor.kind.id().as_bytes()),
        actor_pos: actor.position,
        actor_hp: actor.hp,
        actor_vision_night: actor.stats.vision_night,
        actor_sight_flags: actor_sight_flags(world, index, now),
    }
}

fn route_key(world: &World<'_>, index: usize, goal: Point) -> RouteKey {
    let actor = &world.zombies[index];
    RouteKey {
        topology: world.topology_epoch_pair(),
        actor_kind: fnv1a_64(actor.kind.id().as_bytes()),
        actor_pos: actor.position,
        actor_hp: actor.hp,
        actor_speed: actor.stats.speed,
        attitude: world.monster_attitude(actor),
        buried: actor.timers.state.buried.is_some(),
        actor_flags: actor_route_flags(world, index),
        goal,
    }
}

impl RoutePlan {
    /// Return the cached route iff every epoch and actor field still matches.
    pub(super) fn matches(&self, world: &World<'_>, index: usize, goal: Point) -> bool {
        self.key == route_key(world, index, goal)
    }
}

impl SpeculativePlan {
    /// Return cached `(sees_player, perceived_target)` iff all preconditions match.
    pub(super) fn sight_for(
        &self,
        world: &World<'_>,
        index: usize,
        now: u64,
    ) -> Option<(bool, Option<Point>)> {
        let light_hash = world.dynamic_light_hash();
        (self.sight_key == sight_key(world, index, now, light_hash))
            .then_some((self.sees_player, self.perceived))
    }

    /// Borrow the cached `RoutePlan` if one was computed during the read phase.
    pub(super) fn route_plan(&self) -> Option<&RoutePlan> {
        self.route.as_ref()
    }
}

impl World<'_> {
    /// True when the speculative parallel read phase is worthwhile for this tick.
    ///
    /// Never runs when `threads <= 1` (single-threaded live execution avoids
    /// duplicate key hashing and binary searches). In production builds, also
    /// requires enough total monsters and active sensing/routing work so
    /// per-second `std::thread::scope` overhead never exceeds serial execution.
    pub(super) fn should_speculate_monsters(&self) -> bool {
        let opts = self.parallel_options();
        if opts.threads <= 1 {
            return false;
        }
        #[cfg(not(test))]
        if self.zombies.len() < PAR_MONSTER_THRESHOLD {
            return false;
        }
        // Proximity alone includes whole flocks with no route to plan.
        // Live sensing and movement still run in spawn order for every actor.
        self.zombies
            .iter()
            .filter(|actor| {
                actor.last_seen.is_some()
                    || actor.timers.state.route.is_some()
                    || range(actor.position, self.player) <= ACTIVE_WORK_RANGE
                        && self.combat_attitude(actor) == MonsterAttitude::Attack
            })
            .nth(MONSTER_THRESHOLD - 1)
            .is_some()
    }

    /// Precompute speculative sensing and route plans for eligible monsters in
    /// sorted `spawn_index` order. Returns an empty `Vec` below `MONSTER_THRESHOLD`.
    pub(super) fn speculative_monster_plans(&self, start: u64, now: u64) -> Vec<SpeculativePlan> {
        let ridden = self.ridden_slot();
        let eligible: Vec<usize> = self
            .zombies
            .iter()
            .filter(|actor| {
                let eligible_at = actor
                    .offspring
                    .map_or(start, |birth| start.max(birth.born_at));
                ridden != Some(actor.spawn_index)
                    && !actor.is_hallucination()
                    && eligible_at < now
                    && actor.disabled_until() < now
            })
            .map(|actor| actor.spawn_index)
            .collect();
        if eligible.len() < MONSTER_THRESHOLD {
            return Vec::new();
        }
        let pass = self.sight_pass();
        let light_hash = self.dynamic_light_hash();
        let gait = self.in_wave(super::gates::COMBAT_MONSTER_GAIT);
        #[cfg(test)]
        let grain = 2;
        #[cfg(not(test))]
        let grain = PAR_GRAIN;
        let opts: Options = self.parallel_options().with_grain(grain);
        par_map_indexed(&eligible, opts, |_, &slot| {
            let index = self.monster_index(slot).expect("eligible monster");
            let actor = &self.zombies[index];
            let sees_player = self.sees_survivor_with_pass(actor, self.player, &pass, now);
            let perceived = self.perceived_target_with_seen(actor, now, sees_player);
            let sk = sight_key(self, index, now, light_hash);
            let route = self.speculate_route(index, now, gait, sees_player, perceived);
            SpeculativePlan {
                slot,
                sight_key: sk,
                sees_player,
                perceived,
                route,
            }
        })
    }

    fn speculate_route(
        &self,
        index: usize,
        now: u64,
        gait: bool,
        sees_player: bool,
        perceived: Option<Point>,
    ) -> Option<RoutePlan> {
        if !gait || !self.plans(index) {
            return None;
        }
        let actor = &self.zombies[index];
        if actor.timers.thrall
            || actor.timers.friendly_until.is_some()
            || actor.webbed() > 0
            || ["IMMOBILE", "RIDEABLE_MECH"]
                .iter()
                .any(|flag| self.gait_flag(actor, flag))
        {
            return None;
        }
        let aim_mount = self.targets_mount(index, now);
        let attitude = if aim_mount {
            MonsterAttitude::Attack
        } else {
            self.combat_attitude(actor)
        };
        if matches!(attitude, MonsterAttitude::Ignore | MonsterAttitude::Friend) {
            return None;
        }
        let pos = actor.position;
        if range(pos, self.player) <= 1 && attitude == MonsterAttitude::Attack {
            return None;
        }
        let clue = perceived.or_else(|| self.pack_target(index, now));
        let flee = attitude == MonsterAttitude::Flee;
        let clue = if flee && !aim_mount {
            self.flight_source_with(index, clue, now, Some(sees_player))
        } else {
            clue
        };
        let last_seen = clue
            .map(|t| (t, now.saturating_add(MEMORY)))
            .or(actor.last_seen);
        let rally = actor.rally_destination(now);
        let wander = self.wander_goal(index);
        let (target, _) = last_seen
            .filter(|&(p, until)| p != pos && now <= until)
            .or_else(|| rally.map(|p| (p, now)))
            .or_else(|| wander.map(|p| (p, now)))?;
        let at = (i32::from(target.x), i32::from(target.y));
        let goal = if flee {
            (2 * i32::from(pos.x) - at.0, 2 * i32::from(pos.y) - at.1)
        } else {
            at
        };
        let goal_square =
            offset(Point { x: 0, y: 0 }, goal).filter(|&p| self.map.at(p).is_some())?;
        if goal_square == pos {
            return None;
        }
        let seen = clue == Some(self.player) && !flee;
        let saved = actor.timers.state.route.as_ref();
        let stale =
            saved.is_some_and(|r| r.squares.first().is_some_and(|&next| !adjacent(pos, next)));
        let asked = saved.is_some_and(|r| r.asked);
        let goal_changed = !seen && saved.map_or(true, |r| r.goal != Some(goal_square));
        // Skip Dijkstra when the monster already has a valid adjacent route and no replan is due.
        if !stale && !asked && !goal_changed {
            return None;
        }
        // Only spend a speculative route when the actor could actually move this slice.
        if actor.stats.speed == 0 {
            return None;
        }
        let key = route_key(self, index, goal_square);
        let route = self.plan_route(index, goal_square);
        Some(RoutePlan { key, route })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        community::CommunityCatalog, parallel::DispatchOrder, Action, Calendar, Catalog, MapSpec,
        Survivor, Wave,
    };
    use serde_json::json;
    use std::path::Path;
    use std::sync::OnceLock;

    fn test_catalogs() -> (
        &'static Catalog,
        &'static CommunityCatalog,
        &'static crate::vehicles::VehicleCatalog,
    ) {
        static CATS: OnceLock<(Catalog, CommunityCatalog, crate::vehicles::VehicleCatalog)> =
            OnceLock::new();
        let (data, people, cars) = CATS.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let data = Catalog::load(&root).unwrap();
            let people = CommunityCatalog::load(&root).unwrap();
            let cars = data.vehicle_catalog().unwrap().clone();
            (data, people, cars)
        });
        (data, people, cars)
    }

    fn siege_world(opts: Options) -> World<'static> {
        let (data, people, cars) = test_catalogs();
        let mut rows: Vec<String> = Vec::with_capacity(28);
        for y in 0..28 {
            let mut row = String::with_capacity(28);
            for x in 0..28 {
                let border = x == 0 || y == 0 || x == 27 || y == 27;
                let inner_wall =
                    (x == 14 && (6..=20).contains(&y)) || (y == 14 && (6..=20).contains(&x));
                let door = (x == 14 && (y == 9 || y == 18)) || (y == 14 && (x == 9 || x == 18));
                row.push(if border {
                    '#'
                } else if door {
                    '+'
                } else if inner_wall {
                    '#'
                } else {
                    '.'
                });
            }
            rows.push(row);
        }
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "terrain": { ".": "t_floor", "#": "t_wall", "+": "t_door_c" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_traps(77).unwrap();
        w.enable_lifecycle(19).unwrap();
        w.enable_community(people).unwrap();
        w.enable_vehicles(cars, Calendar::default()).unwrap();
        w.spawn_vehicle("bicycle", Point { x: 16, y: 10 }, crate::Direction::East, 0)
            .unwrap();
        w.put_trap(Point { x: 13, y: 9 }, "tr_pit");
        w.put_trap(Point { x: 18, y: 13 }, "tr_pit");
        // Keep the player durable enough to survive the full 1,000-turn siege.
        w.hp = 10_000;
        // 16 monsters (>= 8) split across rooms so they sense, open/bash doors, and replan.
        let spots = [
            (20, 4, "mon_zombie"),
            (22, 5, "mon_dog"),
            (24, 6, "mon_zombie"),
            (20, 8, "mon_zombie"),
            (22, 9, "mon_dog"),
            (24, 10, "mon_zombie"),
            (20, 12, "mon_zombie"),
            (22, 16, "mon_dog"),
            (24, 18, "mon_zombie"),
            (20, 20, "mon_zombie"),
            (18, 22, "mon_dog"),
            (16, 24, "mon_zombie"),
            (10, 22, "mon_zombie"),
            (6, 20, "mon_dog"),
            (4, 16, "mon_zombie"),
            (4, 8, "mon_zombie"),
        ];
        for (x, y, kind) in spots {
            w.spawn_monster(Point { x, y }, kind).unwrap();
        }
        // 4 active NPCs (>= 3) plus ground items so combat and survival `way_to` both run.
        for (x, y) in [(11, 10), (10, 11), (12, 10), (10, 12)] {
            w.spawn_npc("survivor_camper", Point { x, y }).unwrap();
        }
        w.place_single_by_id(Point { x: 8, y: 8 }, "stick").unwrap();
        w.place_single_by_id(Point { x: 12, y: 12 }, "stick")
            .unwrap();
        w.set_parallel_options(opts);
        w
    }

    /// What: speculative monster and NPC read-phase planning runs across
    /// `T in [1, 2, 7, 32]` and `DispatchOrder::{Forward, Reverse}` over a
    /// 1,000-turn siege while producing byte-identical `WorldSnapshot` JSON.
    /// Why: guards `[SAFE-PARALLEL-6]` epoch invalidation, RNG streams, and
    /// sequential commit parity. How: step 1,000 turns per `(T, order)` config
    /// and compare full snapshots every 100 turns against `(T=1, Forward)`.
    #[test]
    fn lockstep_siege_determinism_1000_turns() {
        let mut baseline_snaps: Vec<Vec<u8>> = Vec::new();
        for threads in [1_usize, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let opts = Options::new(crate::parallel::PoolKind::Turn)
                    .with_threads(threads)
                    .with_order(order);
                let mut w = siege_world(opts);
                let mut snaps = Vec::with_capacity(10);
                for turn in 1..=1_000_u32 {
                    if turn == 50 {
                        // Emit a loud noise mid-siege so monsters across closed doors sense and replan.
                        w.emit_sound(Point { x: 10, y: 10 }, 80).unwrap();
                    }
                    w.apply(Action::Wait);
                    w.hp = 10_000;
                    if turn % 100 == 0 {
                        snaps.push(serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
                    }
                }
                assert!(w.map_topology_epoch() > 0, "doors/traps must bump epoch");
                assert!(w.sound_epoch() > 0, "siege must emit sound");
                if threads == 1 && order == DispatchOrder::Forward {
                    baseline_snaps = snaps;
                } else {
                    assert_eq!(
                        snaps, baseline_snaps,
                        "snapshot mismatch T={threads} order={order:?}"
                    );
                }
            }
        }
    }

    /// What: epoch bumps invalidate cached `SpeculativePlan` sight and route entries.
    /// Why: ensures mid-turn map, trap, sound, and field edits fall back live.
    /// How: build plans above `MONSTER_THRESHOLD`, verify hits before mutation,
    /// bump each epoch, and assert `sight_for` / `matches` return invalidated.
    #[test]
    fn speculative_epochs_invalidate_cached_plans() {
        let opts = Options::new(crate::parallel::PoolKind::Turn).with_threads(2);
        let mut w = siege_world(opts);
        let now = 100;
        let plans = w.speculative_monster_plans(0, now);
        assert!(plans.len() >= MONSTER_THRESHOLD);
        let first = &plans[0];
        let idx = w.monster_index(first.slot).unwrap();
        assert!(first.sight_for(&w, idx, now).is_some());
        if let Some(rp) = first.route_plan() {
            assert!(rp.matches(&w, idx, rp.key.goal));
        }

        w.bump_sound_epoch();
        assert!(first.sight_for(&w, idx, now).is_none());
        if let Some(rp) = first.route_plan() {
            assert!(rp.matches(&w, idx, rp.key.goal));
        }

        w.bump_topology_epoch();
        if let Some(rp) = first.route_plan() {
            assert!(!rp.matches(&w, idx, rp.key.goal));
        }

        let plans = w.speculative_monster_plans(0, now);
        let first = &plans[0];
        let idx = w.monster_index(first.slot).unwrap();
        assert!(first.sight_for(&w, idx, now).is_some());
        w.bump_sight_epoch();
        assert!(first.sight_for(&w, idx, now).is_none());

        // Mid-turn transformation (`actor.kind` change) invalidates both sight and route keys.
        let plans = w.speculative_monster_plans(0, now);
        let first = &plans[0];
        let idx = w.monster_index(first.slot).unwrap();
        assert!(first.sight_for(&w, idx, now).is_some());
        let saved_kind = w.zombies[idx].kind;
        w.zombies[idx].kind = w
            .zombies
            .iter()
            .find(|m| m.kind.id() == "mon_dog")
            .unwrap()
            .kind;
        assert!(first.sight_for(&w, idx, now).is_none());
        if let Some(rp) = first.route_plan() {
            assert!(!rp.matches(&w, idx, rp.key.goal));
        }
        w.zombies[idx].kind = saved_kind;
    }

    /// What: nighttime speculative sensing and routing with moving glowing
    /// monsters (`mon_zombie_electric`) stay bit-identical across
    /// `T in [1, 2, 7, 32]` and `DispatchOrder::{Forward, Reverse}` with no
    /// `debug_assert_eq!` panic, and moving a glowing monster invalidates
    /// cached `SightKey`. Why: guards `[SAFE-PARALLEL-6]` against stale
    /// `creature_lights()` snapshots. How: run 120 turns at midnight in a
    /// dark room containing `mon_zombie_electric` plus 9 other monsters.
    #[test]
    fn nighttime_glowing_monster_invalidates_and_matches_across_threads() {
        let (data, _, _) = test_catalogs();
        let midnight = Calendar::new(1, 0, 91).unwrap();
        let mut baseline_snap: Vec<u8> = Vec::new();
        for threads in [1_usize, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let spec: MapSpec = serde_json::from_value(json!({
                    "rows": vec![".".repeat(24); 24],
                    "fill_ter": "t_floor"
                }))
                .unwrap();
                let mut w = World::new(spec.build(data).unwrap(), Point { x: 12, y: 12 }).unwrap();
                w.enable_wave(Wave::CURRENT).unwrap();
                w.set_survivor(Survivor::new(data)).unwrap();
                w.enable_injuries().unwrap();
                w.enable_combat().unwrap();
                w.enable_ranged().unwrap();
                w.enable_senses(midnight).unwrap();
                w.enable_environment(midnight, 9).unwrap();
                w.enable_lifecycle(23).unwrap();
                w.hp = 10_000;
                w.spawn_monster(Point { x: 6, y: 12 }, "mon_zombie_electric")
                    .unwrap();
                for (x, y) in [
                    (4, 4),
                    (20, 4),
                    (4, 20),
                    (20, 20),
                    (12, 4),
                    (12, 20),
                    (19, 12),
                    (5, 16),
                    (18, 8),
                ] {
                    w.spawn_monster(Point { x, y }, "mon_zombie").unwrap();
                }
                if threads == 1 && order == DispatchOrder::Forward {
                    let plans = w.speculative_monster_plans(0, 100);
                    let watcher = plans
                        .iter()
                        .find(|p| p.slot != 0)
                        .expect("non-glowing watcher");
                    let w_idx = w.monster_index(watcher.slot).unwrap();
                    assert!(watcher.sight_for(&w, w_idx, 100).is_some());
                    let old_pos = w.zombies[0].position;
                    w.zombies[0].position = Point { x: 7, y: 12 };
                    assert!(
                        watcher.sight_for(&w, w_idx, 100).is_none(),
                        "moving glowing monster must invalidate sight_for"
                    );
                    w.zombies[0].position = old_pos;
                }
                w.set_parallel_options(
                    Options::new(crate::parallel::PoolKind::Turn)
                        .with_threads(threads)
                        .with_order(order),
                );
                for _ in 0..120 {
                    w.apply(Action::Wait);
                    w.hp = 10_000;
                }
                let snap = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
                if threads == 1 && order == DispatchOrder::Forward {
                    baseline_snap = snap;
                } else {
                    assert_eq!(
                        snap, baseline_snap,
                        "night glowing snapshot mismatch T={threads} order={order:?}"
                    );
                }
            }
        }
    }

    /// A nearby flock with no pursuit must not launch workers every second
    /// during sleep. Use as many quiet birds as a full-size siege.
    #[test]
    fn idle_flock_skips_speculative_workers() {
        let (data, _, _) = test_catalogs();
        let map: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(24); 24], "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(map.build(data).unwrap(), Point { x: 4, y: 4 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.set_parallel_options(Options::new(crate::parallel::PoolKind::Turn).with_threads(8));
        for i in 0..80 {
            w.spawn_monster(
                Point {
                    x: 23 - i % 20,
                    y: 23 - i / 20,
                },
                "mon_turkey",
            )
            .unwrap();
        }
        assert!(!w.should_speculate_monsters());
    }

    /// What: `should_speculate_monsters()` stays false at `threads == 1` and on
    /// small worlds, while a 64-monster siege (above `PAR_MONSTER_THRESHOLD`)
    /// produces byte-identical snapshots across `T in [1, 2, 7, 32]` and
    /// `DispatchOrder::{Forward, Reverse}`.
    /// Why: avoids per-1s thread-pool slowdown on small/sparse worlds while
    /// preserving 100% lockstep determinism on large crowds.
    /// How: verify gating on 1-thread and 4-monster arenas, then spawn 64
    /// monsters and step 40 turns across thread counts and dispatch orders.
    #[test]
    fn speculative_threshold_gates_small_worlds_and_64_monster_siege_is_lockstep_deterministic() {
        let (data, _, _) = test_catalogs();
        let make_arena = |count: usize, opts: Options| {
            let mut rows = Vec::with_capacity(30);
            for y in 0..30 {
                let mut row = String::with_capacity(30);
                for x in 0..30 {
                    let border = x == 0 || y == 0 || x == 29 || y == 29;
                    row.push(if border { '#' } else { '.' });
                }
                rows.push(row);
            }
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": rows,
                "terrain": { ".": "t_floor", "#": "t_wall" }
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 15, y: 15 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            w.enable_environment(Calendar::default(), 77).unwrap();
            w.hp = 10_000;
            let mut placed = 0usize;
            'outer: for y in 2..28_u16 {
                for x in 2..28_u16 {
                    if x.abs_diff(15) <= 2 && y.abs_diff(15) <= 2 {
                        continue;
                    }
                    if (x + y) % 2 == 0 {
                        w.spawn_monster(Point { x, y }, "mon_zombie").unwrap();
                        placed += 1;
                        if placed >= count {
                            break 'outer;
                        }
                    }
                }
            }
            assert_eq!(placed, count);
            w.set_parallel_options(opts);
            w
        };

        let small = make_arena(
            4,
            Options::new(crate::parallel::PoolKind::Turn).with_threads(8),
        );
        assert!(!small.should_speculate_monsters());
        let single = make_arena(
            64,
            Options::new(crate::parallel::PoolKind::Turn).with_threads(1),
        );
        assert!(!single.should_speculate_monsters());
        let wide = make_arena(
            64,
            Options::new(crate::parallel::PoolKind::Turn).with_threads(8),
        );
        assert!(wide.should_speculate_monsters());

        let mut baseline = Vec::new();
        for threads in [1, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let mut w = make_arena(
                    64,
                    Options::new(crate::parallel::PoolKind::Turn)
                        .with_threads(threads)
                        .with_order(order),
                );
                for _ in 0..40 {
                    w.apply(Action::Wait);
                    w.hp = 10_000;
                }
                let snap = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
                if threads == 1 && order == DispatchOrder::Forward {
                    baseline = snap;
                } else {
                    assert_eq!(snap, baseline, "64-monster mismatch T={threads} {order:?}");
                }
            }
        }
    }
}
