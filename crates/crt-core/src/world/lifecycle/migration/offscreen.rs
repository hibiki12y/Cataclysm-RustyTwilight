//! Monsters on the floors and nearby places that the survivor has left keep
//! walking, and those of hostile factions fight each other. The work has hard
//! limits: [`OFFSCREEN_ZONES`] places, [`OFFSCREEN_MONSTERS`] actors in each,
//! and [`OFFSCREEN_TURNS`] turns for each absence.
//!
//! A turn is one second of absolute game time. It depends only on the parked
//! place and its second, and its rolls come from their own stream, so one long
//! wait and many short ones give the same result. BN simulates the other
//! floors without a limit while they are loaded.
use super::{ensure, Deserialize, Monster, Result, Serialize, World};
use crate::{
    attitude::{flees, Stance},
    overmap::LevelCoord,
    random::Random,
    world::{
        combat::{creature_damage, hit_roll, Impact},
        death::KillCredit,
        gates,
    },
    AttackReport, Combatant, Direction, HitResult, MonsterAttitude, Point, MOVES_PER_TURN,
};

/// Parked places that get turns, the nearest first.
pub const OFFSCREEN_ZONES: usize = 4;
/// Monsters that act in one place, the oldest slots first.
pub const OFFSCREEN_MONSTERS: usize = 16;
/// Turns of one place between the departure and the next visit.
pub const OFFSCREEN_TURNS: u32 = 120;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// Actions of one monster in one turn, for a creature with very cheap ones.
const ACTIONS: usize = 4;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::lifecycle) struct Offscreen {
    /// The last second that this place has seen, in moves.
    ticked: u64,
    /// Turns that are left of the budget.
    left: u32,
}

fn floor_second(moves: u64) -> u64 {
    moves / SECOND * SECOND
}

impl<'a> World<'a> {
    fn offscreen_runs(&self) -> bool {
        self.in_wave(gates::COMBAT_OFFSCREEN_FLOORS) && self.faction_fights()
    }

    /// The survivor leaves the active place for `to`.
    pub(in crate::world) fn park_offscreen(&mut self, to: &str) {
        self.wake_offscreen(to);
        self.begin_offscreen(self.active_zone().to_owned());
    }

    /// Clear any off-screen clock for `id` when it becomes the active floor.
    pub(in crate::world) fn wake_offscreen(&mut self, id: &str) {
        if let Some(state) = &mut self.lifecycle {
            state.offscreen.remove(id);
        }
    }

    /// Drop a stale off-screen clock on the active upper-deck floor written by
    /// earlier `leave_wheels` saves (`#427`), only if the clock values are valid.
    pub(in crate::world) fn clear_active_deck_offscreen(&mut self) {
        if !self.offscreen_runs() {
            return;
        }
        let on_deck = self
            .boarded_vehicle()
            .is_some_and(crate::world::vehicles::Vehicle::is_upper_deck)
            || self
                .vehicle_at(self.player)
                .is_some_and(crate::world::vehicles::Vehicle::is_upper_deck);
        if !on_deck {
            return;
        }
        let active = self.active_zone().to_owned();
        let now = self.elapsed_moves;
        if let Some(state) = &mut self.lifecycle {
            let valid_clock = state.offscreen.get(&active).is_some_and(|o| {
                o.ticked % SECOND == 0 && o.ticked <= now && (1..=OFFSCREEN_TURNS).contains(&o.left)
            });
            if valid_clock {
                state.offscreen.remove(&active);
            }
        }
    }

    /// A newly visible neighboring area starts its own clock. It does not
    /// inherit the time or the movement credit of any other parked area.
    pub(in crate::world) fn begin_offscreen(&mut self, id: String) {
        if !self.offscreen_runs() {
            return;
        }
        let start = Offscreen {
            ticked: floor_second(self.elapsed_moves),
            left: OFFSCREEN_TURNS,
        };
        if let Some(state) = &mut self.lifecycle {
            state.offscreen.insert(id, start);
        }
    }

    /// The floor below a running vehicle does not stop while the survivor is
    /// on one of its upper decks.
    fn follow_ride(&mut self) {
        let Some(ground) = self.ride_below().map(|v| v.zone.clone()) else {
            return;
        };
        if self.zones.parked.contains_key(&ground) {
            self.begin_missing_clock(ground);
        }
    }

    fn begin_missing_clock(&mut self, ground: String) {
        if !self.offscreen_runs() {
            return;
        }
        let ticked = floor_second(self.elapsed_moves);
        if let Some(state) = &mut self.lifecycle {
            let clock = state.offscreen.entry(ground).or_insert(Offscreen {
                ticked,
                left: OFFSCREEN_TURNS,
            });
            clock.left = OFFSCREEN_TURNS;
        }
    }

    /// Turns that a parked place may still run before the next visit.
    pub fn offscreen_turns_left(&self, zone: &str) -> Option<u32> {
        let state = self.lifecycle.as_ref()?;
        state.offscreen.get(zone).map(|o| o.left)
    }

    pub(in crate::world) fn validate_offscreen(&self) -> Result<()> {
        let Some(state) = &self.lifecycle else {
            return Ok(());
        };
        for (id, o) in &state.offscreen {
            ensure!(
                self.offscreen_runs()
                    && self.zones.parked.contains_key(id)
                    && o.ticked % SECOND == 0
                    && o.ticked <= self.elapsed_moves
                    && (1..=OFFSCREEN_TURNS).contains(&o.left),
                "invalid off-screen clock"
            );
        }
        Ok(())
    }

    /// The other floors of this place, then the places next to it.
    fn offscreen_zones(&self) -> Vec<String> {
        let Some(here) = LevelCoord::on_map(self.active_zone(), &self.map) else {
            return Vec::new();
        };
        let here_origin = self
            .in_wave(gates::W_OFFSCREEN_NATIVE_DIST)
            .then(|| self.map.native.as_ref().map(|n| n.origin))
            .flatten();
        let mut near: Vec<_> = self
            .zones
            .parked
            .iter()
            .filter_map(|(id, zone)| {
                let at = LevelCoord::on_map(id, &zone.map)?;
                let gap = match (here_origin, zone.map.native.as_ref().map(|n| n.origin)) {
                    (Some(b), Some(a)) => {
                        native_area_gap(a, b, self.map.width().max(zone.map.width()))
                    }
                    _ => at
                        .region
                        .x
                        .abs_diff(here.region.x)
                        .max(at.region.y.abs_diff(here.region.y)),
                };
                (gap <= 1).then(|| (gap, at.z.abs_diff(here.z), id))
            })
            .collect();
        near.sort_unstable();
        near.truncate(OFFSCREEN_ZONES);
        near.into_iter().map(|(_, _, id)| id.clone()).collect()
    }

    /// Run every second that has passed up to `until`.
    pub(in crate::world) fn advance_offscreen(&mut self, until: u64) {
        let until = floor_second(until);
        self.follow_ride();
        let due = self
            .lifecycle
            .as_ref()
            .is_some_and(|s| s.offscreen.values().any(|o| o.ticked < until));
        if !due || self.hp == 0 || !self.offscreen_runs() {
            return;
        }
        let near = self.offscreen_zones();
        loop {
            let Some(state) = self.lifecycle.as_mut() else {
                return;
            };
            // A place that is too far away only follows the clock.
            for (id, o) in &mut state.offscreen {
                if !near.contains(id) {
                    o.ticked = o.ticked.max(until);
                }
            }
            // The earliest second first, then the nearest place. The order
            // of drops and deaths must not depend on the length of a wait.
            let next = near
                .iter()
                .filter_map(|id| state.offscreen.get(id).map(|o| (o.ticked + SECOND, id)))
                .filter(|&(at, _)| at <= until)
                .min_by_key(|&(at, _)| at);
            let Some((at, id)) = next else {
                return;
            };
            let o = state.offscreen.get_mut(id).expect("found clock");
            o.ticked = at;
            o.left -= 1;
            if o.left == 0 {
                state.offscreen.remove(id);
            }
            self.offscreen_turn(id, at);
        }
    }

    /// One second of a parked place, seen as if it were the active map. The
    /// square where the survivor will come back stays reserved.
    fn offscreen_turn(&mut self, id: &str, at: u64) {
        // Pursuers belong to their passage until they give up.
        let mut pursuing: Vec<usize> = self
            .lifecycle
            .as_ref()
            .and_then(|s| s.pursuits.get(id))
            .map_or_else(Vec::new, |p| p.slots.clone());
        // Adjacent attackers earned their moves in the live turn loop.
        pursuing.extend(self.edge_attackers_in(id));
        if self.zones.parked.get(id).map_or(true, |z| {
            z.monsters
                .iter()
                .all(|m| !self.takes_part(m, &pursuing, at))
        }) {
            return;
        }
        self.with_parked_area(id, |world| {
            let now = std::mem::replace(&mut world.elapsed_moves, at);
            let actors: Vec<usize> = world
                .zombies
                .iter()
                .filter(|m| world.takes_part(m, &pursuing, at))
                .map(|m| m.spawn_index)
                .take(OFFSCREEN_MONSTERS)
                .collect();
            for slot in actors {
                world.offscreen_act(slot, &pursuing, at);
            }
            world.elapsed_moves = now;
        });
    }

    /// Whether a parked monster walks and fights on its own. Followers,
    /// summons, mission creatures and the bound stay as they were left.
    fn takes_part(&self, m: &Monster<'_>, pursuing: &[usize], at: u64) -> bool {
        #[cfg(feature = "lua")]
        if self
            .lua_session
            .as_ref()
            .is_some_and(|s| m.definition.is_some_and(|d| s.handles_ai(d)))
        {
            return false;
        }
        !m.is_passing()
            && !m.on_survivors_side()
            && m.mission_pet.is_none()
            && !m.rescue_dog
            && !m.hub_turret
            && !m.timers.thrall
            && m.stats.speed > 0
            && m.bound().is_none()
            && m.webbed() == 0
            && !m.cannot_act(at)
            && m.disabled_until() < at
            && !pursuing.contains(&m.spawn_index)
            && !m.has_monster_flag("RIDEABLE_MECH")
    }

    /// Only a death that drops things and leaves a body is played out. A
    /// creature that bursts, splits or calls others is left alone.
    fn dies_quietly(&self, m: &Monster<'_>) -> bool {
        let targeted = self
            .map
            .assignment
            .as_ref()
            .is_some_and(|a| a.targets.contains(&m.spawn_index) || a.scanner.is_some());
        !targeted
            && m.definition.is_some_and(|d| {
                d.life
                    .death_functions
                    .iter()
                    .all(|f| f == "NORMAL" || f == "SPLATTER")
            })
    }

    /// The nearest hostile monster in sight.
    fn offscreen_enemy(&self, index: usize, pursuing: &[usize], at: u64) -> Option<usize> {
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind)?;
        let sight = def.vision_day.max(def.vision_night);
        self.rivals(actor, sight)
            .into_iter()
            .map(|(_, _, other)| other)
            .find(|&other| {
                let m = &self.zombies[other];
                self.takes_part(m, pursuing, at)
                    && self.dies_quietly(m)
                    && self.attitude_to_monster(actor, m) == Stance::Hostile
                    && self.map.sees(actor.position, m.position)
                    && self.environment.as_ref().map_or(true, |e| {
                        e.unobscured(&self.map, actor.position, m.position)
                    })
            })
    }

    /// The nearest square of the running vehicle that carries the survivor
    /// upstairs, if this monster hunts them and sees that square.
    fn offscreen_ride(&self, index: usize) -> Option<Point> {
        let ride = self.ride_below().filter(|v| v.zone == self.active_zone())?;
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind)?;
        let sight = def.vision_day.max(def.vision_night);
        let away = |p: &Point| (gap(actor.position, *p), p.y, p.x);
        ride.parts
            .iter()
            .filter_map(|p| ride.position(p.offset))
            .min_by_key(away)
            .filter(|&p| {
                let far = gap(actor.position, p);
                (2..=sight).contains(&far)
                    && actor.attitude_at_distance(far, false) == MonsterAttitude::Attack
                    && self.map.sees(actor.position, p)
            })
    }

    fn offscreen_act(&mut self, slot: usize, pursuing: &[usize], at: u64) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        if !self.takes_part(actor, pursuing, at) {
            return;
        }
        let speed = self.travel_speed(actor, at - SECOND, actor.stats.speed);
        self.zombies[index].earn_moves(u64::from(speed) * SECOND);
        let mut rolls = self.lifecycle_rolls(slot, at, b"offscreen");
        for _ in 0..ACTIONS {
            let Some(index) = self.monster_index(slot) else {
                return;
            };
            if !self.offscreen_action(index, pursuing, at, &mut rolls) {
                return;
            }
        }
    }

    /// One paid action. False ends the turn of this monster.
    fn offscreen_action(
        &mut self,
        index: usize,
        pursuing: &[usize],
        at: u64,
        rolls: &mut Random,
    ) -> bool {
        let fixed = self.zombies[index].has_monster_flag("IMMOBILE")
            || self.zombies[index].has_monster_flag("STATIONARY");
        let Some(enemy) = self.offscreen_enemy(index, pursuing, at) else {
            // The survivor upstairs is out of reach, but not the vehicle.
            if let Some(ride) = self.offscreen_ride(index).filter(|_| !fixed) {
                let step = self
                    .pursuit_step(&self.zombies[index], ride)
                    .filter(|&(p, _)| self.offscreen_step(index, p).is_some());
                return self.offscreen_move(index, step);
            }
            // BN stumbles one turn in ten.
            if fixed || !self.zombies[index].spend(MOVES_PER_TURN) {
                return false;
            }
            if rolls.below(10) == 0 {
                self.offscreen_stumble(index, rolls);
            }
            return true;
        };
        let target = self.zombies[enemy].position;
        let actor = &self.zombies[index];
        let origin = actor.position;
        let (morale, anger) = self.temper(actor, None);
        if flees(morale, anger, actor.hp, actor.stats.hp) {
            let away = Direction::ALL
                .into_iter()
                .filter_map(|d| origin.neighbor(d))
                .filter(|&p| gap(p, target) > gap(origin, target))
                .filter_map(|p| Some((p, self.offscreen_step(index, p)?)))
                .min_by_key(|&(p, cost)| (std::cmp::Reverse(gap(p, target)), cost, p.y, p.x));
            return !fixed && self.offscreen_move(index, away);
        }
        if gap(origin, target) == 1 {
            let harmless = actor.has_monster_flag("PACIFIST") || actor.stats.melee_dice == 0;
            let cost = u32::from(actor.stats.attack_cost);
            if harmless || !self.zombies[index].spend(cost.max(1)) {
                return false;
            }
            self.offscreen_strike(index, enemy, at, rolls);
            return true;
        }
        if fixed {
            return false;
        }
        let step = self
            .pursuit_step(&self.zombies[index], target)
            .filter(|&(p, _)| self.offscreen_step(index, p).is_some());
        self.offscreen_move(index, step)
    }

    /// Where the survivor may come in again: a stair or the edge of the map.
    /// A monster that stopped there for good would shut the way.
    fn way_in(&self, p: Point) -> bool {
        p.x == 0
            || p.y == 0
            || p.x + 1 >= self.map.width()
            || p.y + 1 >= self.map.height()
            || self.map.at(p).is_some_and(|c| {
                ["GOES_UP", "GOES_DOWN"]
                    .iter()
                    .any(|f| c.terrain.flags.contains(*f))
            })
    }

    /// The cost of a step to a free square. Parked traps do not spring, so a
    /// monster walks around them. It stays off the ways in.
    fn offscreen_step(&self, index: usize, to: Point) -> Option<u32> {
        let actor = &self.zombies[index];
        if to == self.player
            || self.way_in(to)
            || self.zombies.iter().any(|m| m.position == to)
            || self.traps_on(to).next().is_some()
        {
            return None;
        }
        self.monster_step_cost(actor, actor.position, to)
    }

    fn offscreen_move(&mut self, index: usize, step: Option<(Point, u32)>) -> bool {
        let Some((to, cost)) = step else {
            self.zombies[index].credit = 0;
            return false;
        };
        if !self.zombies[index].spend(cost) {
            return false;
        }
        self.zombies[index].position = to;
        true
    }

    fn offscreen_stumble(&mut self, index: usize, rolls: &mut Random) {
        let origin = self.zombies[index].position;
        let around: Vec<_> = Direction::ALL
            .into_iter()
            .filter_map(|d| origin.neighbor(d))
            .filter(|&p| self.offscreen_step(index, p).is_some())
            .collect();
        if !around.is_empty() {
            self.zombies[index].position = around[rolls.below(around.len() as u64) as usize];
        }
    }

    /// A blow between monsters that nobody sees. It tells no report and
    /// draws nothing from the streams of the survivor's fights.
    fn offscreen_strike(&mut self, index: usize, enemy: usize, at: u64, rolls: &mut Random) {
        let actor = &self.zombies[index];
        let def = self.monster_definition(actor.kind);
        let accuracy = def.map_or(0.0, |d| actor.trained_melee(d.combat.melee_skill))
            + self.condition_hit(actor, at);
        let stats = actor.melee_stats();
        let disarmed = actor.disarmed();
        let attack = hit_roll(rolls, accuracy) as i32;
        let target = &self.zombies[enemy];
        let defenses = self.monster_defenses(target);
        let penalty = defenses.as_ref().map_or(0, |s| i32::from(s.size_penalty));
        let mut report = AttackReport::new(
            Combatant::Monster(actor.kind.id().to_owned()),
            Combatant::Monster(target.kind.id().to_owned()),
            attack.saturating_sub(penalty),
            self.dodge_roll_of(target, defenses.as_deref(), at),
        );
        if report.result != HitResult::Hit {
            return;
        }
        let bash = (0..stats.melee_dice)
            .map(|_| match u64::from(stats.melee_dice_sides) {
                0 => 0,
                sides => 1 + rolls.below(sides) as u16,
            })
            .sum();
        let units = creature_damage(def, bash, disarmed);
        self.monster_hit_units(enemy, &mut report, Impact::ordinary(&units));
        let damage = report.impact_damage();
        let by = self.culprit(&report.attacker);
        let mut blasts = Default::default();
        self.land_blow(enemy, by, |world| {
            world.hit_in(enemy, damage, KillCredit::Other, &mut blasts)
        });
        blasts.resolve(self);
    }
}

fn native_area_gap(a: [i32; 3], b: [i32; 3], side: u16) -> u32 {
    let side = u64::from(side.max(1));
    let axis = |x: i32, y: i32| {
        let d = (i64::from(x) - i64::from(y)).unsigned_abs();
        d.saturating_add(side - 1) / side
    };
    axis(a[0], b[0]).max(axis(a[1], b[1])).min(u32::MAX as u64) as u32
}

fn gap(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map::NativeFloor, Catalog, Map, Survivor, Wave};
    use serde_json::json;
    use std::sync::{Arc, OnceLock};

    fn test_data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    { "type": "terrain", "id": "t_pavement", "name": "pavement", "symbol": ".", "move_cost": 2, "flags": ["TRANSPARENT", "FLAT"] }
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn native_map(origin: [i32; 3]) -> Map<'static> {
        let data = test_data();
        let pavement = data.terrain("t_pavement").unwrap();
        let tile = crate::Cell {
            terrain: pavement,
            furniture: None,
        };
        let mut map = Map::from_cells(data, 120, 120, vec![tile; 120 * 120]);
        map.set_elevation(origin[2] as i8);
        map.native = Some(Arc::new(NativeFloor {
            bare: Default::default(),
            origin,
            saved: (1u128 << 100) - 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: Default::default(),
            sites: Default::default(),
        }));
        map
    }

    /// Distant empty native areas must not starve an adjacent native area on
    /// the same floor (#374), while pre-gate waves keep the legacy tie order.
    #[test]
    fn native_offscreen_ranks_by_origin_distance() {
        let run = |wave: Wave| {
            let mut w = World::new(native_map([2280, 2352, 0]), Point { x: 60, y: 53 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(test_data())).unwrap();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_lifecycle(42).unwrap();
            for x in [1800, 1920, 2040, 2160, 2400] {
                let id = format!("bn/{x}/2352/0");
                let zone = crate::world::zones::Zone {
                    map: native_map([x, 2352, 0]),
                    player: Point { x: 60, y: 53 },
                    ground: Default::default(),
                    monsters: Vec::new(),
                    unplaced: 0,
                    charger: None,
                    paused_at: 0,
                };
                w.zones.parked.insert(id.clone(), Arc::new(zone));
                w.begin_offscreen(id);
            }
            w.offscreen_zones()
        };

        let gated = run(Wave::CURRENT);
        assert_eq!(gated, vec!["bn/2160/2352/0", "bn/2400/2352/0"]);

        let pre_gate = run(Wave::of_release("0.241.0").unwrap());
        assert_eq!(
            pre_gate,
            vec![
                "bn/1800/2352/0",
                "bn/1920/2352/0",
                "bn/2040/2352/0",
                "bn/2160/2352/0",
            ]
        );
    }
}
