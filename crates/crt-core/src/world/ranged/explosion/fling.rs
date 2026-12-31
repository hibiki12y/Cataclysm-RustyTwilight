//! Blast flinging of creatures and items (`ExplosionProcess::blast_tile`,
//! `generate_fling_angle`, `move_entity` in `src/explosion.cpp`) and forced
//! closing of gates (`game::forced_door_closing` in `src/game.cpp`).
//!
//! No new state is saved. Creatures go through the shared [`World::hurl`]
//! function from `combat/fling.rs`; ground item batches move via
//! [`World::move_blast_item`], preserving their exact id and nested contents.

use std::collections::BTreeSet;

use super::{BlastQueue, Source};
use crate::random::Random;
use crate::world::combat::{Course, Target, Throw};
use crate::world::death::KillCredit;
use crate::world::items::has_flag;
use crate::world::{gates, World};
use crate::{
    AttackSource, BodyPart, Combatant, DamageType, DamageUnit, Direction, InjuryKind, Outcome,
    Point,
};

const EXPLOSION_CALIBRATION_POWER: f64 = 100.0;
const MOB_FLING_FACTOR: f64 = 40_750.0;
const ITEM_FLING_FACTOR: f64 = 1_500.0;
const ITEM_FLING_RANDOM_FACTOR: f64 = 2.5;
const FLING_THRESHOLD: f64 = 30.0;
const FLING_MAX_RANGE: f64 = 50.0;
const DEFAULT_BODY_GRAMS: i64 = 60_000;

/// BN creature fling velocity in tiles (`src/explosion.cpp:811-821`).
pub(super) fn creature_velocity(
    radius: u16,
    dist: u16,
    power: u16,
    grams: i64,
    rng: &mut Random,
) -> f64 {
    if power == 0 || dist >= radius {
        return 0.0;
    }
    let push_strength = f64::from(radius - dist) * f64::from(power);
    let move_power = MOB_FLING_FACTOR * push_strength;
    let inertia = grams.max(1) as f64 * EXPLOSION_CALIBRATION_POWER;
    let real_velocity = move_power / inertia;
    if real_velocity > FLING_THRESHOLD {
        FLING_THRESHOLD + rng.uniform() * (FLING_MAX_RANGE - FLING_THRESHOLD)
    } else {
        real_velocity
    }
}

/// BN item fling velocity in tiles (`src/explosion.cpp:902-915`).
pub(super) fn item_velocity(
    radius: u16,
    dist: u16,
    power: u16,
    grams: i64,
    rng: &mut Random,
) -> f64 {
    if power == 0 {
        return 0.0;
    }
    let jitter = (rng.uniform() * 2.0 - 1.0) * ITEM_FLING_RANDOM_FACTOR;
    let push_strength = (f64::from(radius) - f64::from(dist) + jitter).max(0.0) * f64::from(power);
    let move_power = ITEM_FLING_FACTOR * push_strength;
    let inertia = grams.max(1) as f64 * EXPLOSION_CALIBRATION_POWER;
    let real_velocity = move_power / inertia;
    if real_velocity > FLING_THRESHOLD {
        FLING_THRESHOLD + rng.uniform() * (FLING_MAX_RANGE - FLING_THRESHOLD)
    } else {
        real_velocity
    }
}

/// Direction away from `center`. On the center tile itself, pick a random
/// direction from the eight compass steps.
fn fling_course(center: [i32; 2], from: Point, rng: &mut Random) -> Course {
    let (dx, dy) = (i32::from(from.x) - center[0], i32::from(from.y) - center[1]);
    if dx != 0 || dy != 0 {
        Course::toward(dx, dy)
    } else {
        let dir = Direction::ALL[rng.below(Direction::ALL.len() as u64) as usize];
        let next = from.neighbor(dir).unwrap_or(from);
        Course::toward(
            i32::from(next.x) - i32::from(from.x),
            i32::from(next.y) - i32::from(from.y),
        )
    }
}

fn source_thrower(source: &Source) -> (Combatant, KillCredit) {
    match source {
        Source::Survivor => (Combatant::Player, KillCredit::Survivor),
        Source::Nobody => (Combatant::Player, KillCredit::Other),
        Source::Item(credit) => (Combatant::Player, *credit),
        Source::Monster { id, .. } => (Combatant::Monster(id.clone()), KillCredit::Other),
    }
}

/// Epicenter and strength of the pressure wave driving blast flinging.
#[derive(Clone, Copy)]
pub(super) struct BlastWave {
    pub center: [i32; 2],
    pub radius: u16,
    pub power: u16,
}

impl World<'_> {
    pub(super) fn blast_fling_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_BLAST_FLING)
    }

    fn target_grams(&self, target: Target) -> i64 {
        match target {
            Target::Monster(slot) => self
                .monster_index(slot)
                .and_then(|i| self.zombies[i].definition)
                .map_or(DEFAULT_BODY_GRAMS, |d| (d.weight_mg.max(0) / 1000).max(1)),
            Target::Player | Target::Resident(_) => DEFAULT_BODY_GRAMS,
            Target::Vehicle { .. } => i64::MAX / 4,
        }
    }

    /// Fling surviving creatures caught in the blast pressure wave using the
    /// shared [`World::hurl`] path from `combat/fling.rs`.
    pub(super) fn fling_blast_creatures(
        &mut self,
        wave: BlastWave,
        source: &Source,
        candidates: Vec<(Target, Point, u16)>,
        now: u64,
        rng: &mut Random,
        queue: &mut BlastQueue,
    ) {
        if !self.blast_fling_enabled() || wave.power == 0 || !self.combat_enabled() {
            return;
        }
        let (by, credit) = source_thrower(source);
        for (target, from, dist) in candidates {
            let Some(current) = self.target_square(target) else {
                continue;
            };
            if current != from {
                continue;
            }
            let grams = self.target_grams(target);
            let velocity = creature_velocity(wave.radius, dist, wave.power, grams, rng);
            if velocity < 1.0 {
                continue;
            }
            let twice_velocity = (velocity * 20.0).round().clamp(20.0, 1000.0) as u32;
            let course = fling_course(wave.center, from, rng);
            let unseen = self.zones.edge.is_some() && !self.can_see(from);
            let backup = self.clone();
            let throw = Throw {
                course,
                twice_velocity,
                now,
                by: by.clone(),
                credit,
            };
            let flung = self.hurl(target, throw, queue);
            if flung.outcome == Outcome::Blocked {
                *self = backup;
            } else if unseen {
                // A hidden flight and its collisions are melee reports from
                // hurl. Keep the damage, earlier attacks and any secondary
                // blast or trap that the survivor can actually perceive.
                let prior = backup.combat_report();
                let log = &mut self.combat_state().report;
                if let Some(report) = log {
                    let first = prior.map_or(0, |r| r.attacks.len());
                    let flight = report.attacks.split_off(first);
                    report.attacks.extend(flight.into_iter().filter(|hit| {
                        hit.source != AttackSource::Melee || hit.defender == Combatant::Player
                    }));
                    if prior.is_none()
                        && report.attacks.is_empty()
                        && report.armor_damage.is_empty()
                    {
                        *log = None;
                    }
                }
            }
        }
    }

    /// Fling loose ground item batches away from `center`, stopping before any
    /// blocked tile and keeping each batch's id and nested contents intact.
    pub(super) fn fling_blast_items(
        &mut self,
        wave: BlastWave,
        from: Point,
        dist: u16,
        rng: &mut Random,
        propelled: &mut BTreeSet<u64>,
    ) {
        if !self.blast_fling_enabled() || wave.power == 0 {
            return;
        }
        let mut ids: Vec<u64> = self
            .instances()
            .filter(|it| it.position == Some(from) && !propelled.contains(&it.id))
            .map(|it| it.id)
            .collect();
        ids.sort_unstable();
        for id in ids {
            let Some(item) = self.instance(id) else {
                continue;
            };
            if item.position != Some(from) {
                continue;
            }
            let grams = (self.dimensions(item).0 / 1000).max(1) as i64;
            let velocity = item_velocity(wave.radius, dist, wave.power, grams, rng);
            if velocity < 1.0 {
                continue;
            }
            let steps = velocity.floor().min(FLING_MAX_RANGE) as usize;
            let mut course = fling_course(wave.center, from, rng);
            let mut landing = from;
            for _ in 0..steps {
                let Some(next) = course.step(landing) else {
                    break;
                };
                let Some(cell) = self.map.at(next) else {
                    break;
                };
                if !self.map.supported(cell)
                    || self.map.standing_cost(next).is_none()
                    || self.vehicle_obstacle(next)
                    || has_flag(cell, "NOITEM")
                {
                    break;
                }
                landing = next;
            }
            if landing != from && self.move_blast_item(id, landing) {
                propelled.insert(id);
            }
        }
    }

    /// BN `game::forced_door_closing` for a closing gate tile `p`.
    /// Damages and pushes back occupants; returns `false` if the tile could
    /// not be cleared (unpushable occupant, huge creature, or vehicle).
    pub(in crate::world) fn forced_close_gate_tile(
        &mut self,
        p: Point,
        control: Point,
        row: &[Point],
        damage: u16,
    ) -> bool {
        if damage == 0 {
            return self.player != p && self.work_site_clear(p);
        }
        let landing = Direction::ALL
            .into_iter()
            .filter_map(|d| p.neighbor(d))
            .filter(|q| !row.contains(q) && *q != control && self.npc_square_free(*q))
            .filter(|q| {
                self.map
                    .at(*q)
                    .is_some_and(|c| !has_flag(c, "NOITEM") && c.furniture.is_none())
            })
            .min_by_key(|q| {
                (
                    q.x.abs_diff(control.x).max(q.y.abs_diff(control.y)),
                    q.y,
                    q.x,
                )
            });
        let vehicle = self.gate_impact(p, damage);
        if self.player == p {
            if self.injuries.is_some() {
                for part in BodyPart::MAIN {
                    let mut hit = DamageUnit {
                        kind: DamageType::Bash,
                        amount: damage,
                        penetration: 0,
                    };
                    if self.combat_enabled() {
                        let worn = self.protect(part, &mut hit, None, 100);
                        if self.natural_body() {
                            let left =
                                self.passive_protect(part.into(), part, &hit, worn.left, 100);
                            hit.amount = left as u16;
                        }
                    }
                    self.receive_damage(part, hit.amount, InjuryKind::Bash);
                    if self.hp == 0 {
                        return false;
                    }
                }
            } else {
                self.receive_damage(BodyPart::Torso, damage, InjuryKind::Bash);
            }
            let Some(dest) = landing else {
                return false;
            };
            if self.hp == 0 || self.is_riding() || self.boarded_vehicle().is_some() {
                return false;
            }
            self.player = dest;
            self.enter_player_web();
            self.on_player_trap();
            self.refresh_senses();
        }
        if let Some(id) = self.npc_at(p).map(|npc| npc.id) {
            self.hurt_npc(id, damage);
            if self.npc_at(p).is_some() {
                let Some(dest) = landing else {
                    return false;
                };
                if self.is_vehicle_passenger(id) {
                    return false;
                }
                self.npc_mut(id).position = dest;
                self.enter_resident_web(id);
            }
        }
        if let Some(i) = self.zombies.iter().position(|m| m.position == p) {
            let size = self.zombies[i]
                .definition
                .map_or(0, |d| d.combat.size_penalty);
            let force = if size > 0 { self.zombies[i].hp } else { damage };
            let mut blasts = BlastQueue::default();
            self.hit_in(i, u32::from(force), KillCredit::Other, &mut blasts);
            blasts.resolve(self);
            if let Some(index) = self.zombies.iter().position(|m| m.position == p) {
                if size == -20 || !landing.is_some_and(|dest| self.shift_opponent(index, dest)) {
                    return false;
                }
            }
        }
        !vehicle && self.player != p && self.npc_at(p).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, DamageType, ExplosionStats, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let rows = json!([
                {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2,
                    "flags": ["TRANSPARENT"]},
                {"type": "terrain", "id": "t_wall", "name": "wall", "symbol": "#", "move_cost": 0},
                {"type": "MONSTER", "id": "light_mob", "name": "light mob", "hp": 300, "speed": 100,
                    "weight": "10 kg", "dodge": 0, "melee_dice": 0, "aggression": -5, "morale": 100,
                    "flags": ["SEES"]},
                {"type": "MONSTER", "id": "heavy_mob", "name": "heavy mob", "hp": 300, "speed": 100,
                    "weight": "500 kg", "dodge": 0, "melee_dice": 0, "aggression": -5, "morale": 100,
                    "flags": ["SEES"]},
                {"type": "GENERIC", "id": "bag", "name": "bag", "weight": "200 g", "volume": "1000 ml",
                    "container_data": {"contains": "500 ml"}, "rigid": true},
                {"type": "GENERIC", "id": "pebble", "name": "pebble", "weight": "50 g", "volume": "50 ml"},
            ]);
            Catalog::from_json(&rows.to_string()).unwrap()
        })
    }

    fn world(wave: Option<Wave>, row: &str) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [row], "fill_ter": "t_floor", "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data())).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_settlement(Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        w
    }

    fn blast(damage: u16, radius: u16) -> ExplosionStats {
        ExplosionStats {
            damage,
            radius,
            fuse: 0,
            fragment_damage: 0,
            fragment_range: 0,
            fragment_type: DamageType::Stab,
            fragment_armor_percent: 100,
        }
    }

    /// Blast pressure throws light creatures farther away from the epicenter than
    /// heavy ones, and earlier waves leave them in place.
    #[test]
    fn blast_flings_creatures_away_by_weight_and_distance() {
        let row = "..............................";
        let mut cur = world(Some(Wave::CURRENT), row);
        cur.spawn_monster(at(10, 0), "light_mob").unwrap();
        cur.spawn_monster(at(14, 0), "heavy_mob").unwrap();
        cur.blast_at(at(8, 0), blast(20, 6), 0);
        assert!(cur.monsters()[0].position.x > 10);
        assert!(cur.monsters()[1].position.x <= 14);

        let mut old = world(Some(Wave::of_release("0.209.0").unwrap()), row);
        old.spawn_monster(at(10, 0), "light_mob").unwrap();
        old.blast_at(at(8, 0), blast(20, 6), 0);
        assert_eq!(old.monsters()[0].position.x, 10);
    }

    /// The turn of a blast is a turn on which the game may save. Set off the
    /// charge of the survivor, one that nobody threw and a bursting monster
    /// beside the survivor and a monster, and open the save.
    #[test]
    fn a_save_opens_on_the_turn_of_a_blast() {
        let row = "..............................";
        let mut fresh = world(Some(Wave::CURRENT), row);
        fresh.spawn_monster(at(4, 0), "light_mob").unwrap();
        for source in 0..3 {
            let mut w = fresh.clone();
            let center = at(1, 0);
            match source {
                0 => w.blast_at(center, blast(20, 6), 0),
                1 => {
                    let frame = super::super::Frame::at(w.player);
                    w.blast_framed_fiery(center, blast(20, 6), 0, frame, false, Source::Nobody);
                }
                _ => {
                    let mut queue = BlastQueue::default();
                    queue.push("heavy_mob", center, blast(20, 6), Random(3));
                    queue.resolve(&mut w);
                }
            }
            let log = w.combat_report().unwrap();
            assert!(log.attacks.iter().any(|a| a.trajectory.is_some()));
            fresh
                .clone()
                .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap_or_else(|e| panic!("{source}: {e:#}"));
        }
    }

    /// Ground item batches thrown by a blast keep their exact batch id and
    /// nested contents, and stop before walls instead of landing on blocked tiles.
    #[test]
    fn blast_flings_items_keeping_id_contents_and_respecting_walls() {
        let row = ".............#...";
        let mut w = world(Some(Wave::CURRENT), row);
        let bag_kind = data().item_kind("bag").unwrap();
        let pebble_kind = data().item_kind("pebble").unwrap();
        w.place_item(at(8, 0), bag_kind, 1).unwrap();
        let bag_id = w
            .instances()
            .find(|it| it.position == Some(at(8, 0)) && it.kind == bag_kind)
            .unwrap()
            .id;
        let pebble_id = w.give_starting_item(pebble_kind).unwrap();
        w.player = at(8, 0);
        w.put_in(pebble_id, bag_id).unwrap();
        w.player = at(0, 0);

        w.blast_at(at(6, 0), blast(30, 5), 0);
        let moved_pos = w
            .instance(bag_id)
            .unwrap()
            .position
            .expect("bag still on ground");
        assert!(moved_pos.x > 8, "bag should move east, got {moved_pos:?}");
        assert!(
            moved_pos.x < 13,
            "bag must stop before wall at 13, got {moved_pos:?}"
        );
        assert_eq!(w.nested_parent(pebble_id), Some(bag_id));
    }

    /// A creature flung into a wall stops against it and records its flight
    /// trajectory through the shared `World::hurl` path.
    #[test]
    fn flung_creature_hits_wall_through_shared_hurl() {
        let row = "............#...";
        let mut w = world(Some(Wave::CURRENT), row);
        w.spawn_monster(at(10, 0), "light_mob").unwrap();
        w.blast_at(at(8, 0), blast(30, 6), 0);
        assert_eq!(w.monsters()[0].position, at(11, 0));
        assert!(w
            .combat_report()
            .is_some_and(|r| r.attacks.iter().any(|a| a.trajectory.is_some())));
    }
}
