//! BN's monster movement: which square a monster tries, what it does there
//! (step, open, push, bash), where an idle or stunned one stumbles to, and
//! what follows a step: the footfall, the ground and the trap. Older games
//! keep the plain pursuit of `chase.rs`.

mod rules;
mod state;

use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub(in crate::world) use rules::Gait;
use rules::{bash_rating, choose, closer, Choice};
pub(in crate::world) use state::{
    Buried, ImportedGait, Pushed, Retreat, Route, Shoved, LONGEST_RUN,
};

use super::super::{death::KillCredit, gates, items::has_flag, Monster, World, MOVES_PER_TURN};
use super::targets::Hunt;
use crate::{
    attitude::Stance, random::Random, DamageType, Direction, FieldKind, Map, MonsterAttitude,
    MonsterDefinition, Point,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const TAG: u64 = 0x6761_6974_0000_0001;

/// The purposes that draw from their own numbers within one action.
mod salt {
    pub(super) const CHOICE: u64 = 1;
    pub(super) const STUMBLE: u64 = 2;
    pub(super) const SHOVE: u64 = 3;
    pub(super) const GROUND: u64 = 4;
    pub(super) const MOUND: u64 = 5;
}

/// What a monster does with its action.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Nothing to try: a planned route or a stumble.
    Idle,
    /// The planned way no longer starts beside the monster.
    Stale,
    Walk(Point, u32),
    Door(Point),
    Bash(Point),
    Push(Point),
    /// A blow at the monster on the square.
    Strike(Point),
    /// The chosen square turned out to be closed.
    Fail,
}

pub(super) fn offset(p: Point, (x, y): (i32, i32)) -> Option<Point> {
    Some(Point {
        x: u16::try_from(i32::from(p.x) + x).ok()?,
        y: u16::try_from(i32::from(p.y) + y).ok()?,
    })
}

fn gap(a: Point, b: Point) -> (i32, i32) {
    (
        i32::from(b.x) - i32::from(a.x),
        i32::from(b.y) - i32::from(a.y),
    )
}

pub(super) fn adjacent(a: Point, b: Point) -> bool {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) == 1
}

/// BN's monster::stability_roll. The number and the faces of the dice are
/// swapped on purpose.
fn stability(actor: &Monster<'_>, size: i16, stunned: bool, rolls: &mut Random) -> i32 {
    let stats = actor.stats;
    let faces = u64::from(stats.melee_dice);
    let mut total: i32 = if faces == 0 {
        0
    } else {
        (0..stats.melee_dice_sides)
            .map(|_| 1 + rolls.below(faces) as i32)
            .sum()
    };
    total += match size {
        30 => -7,
        15 => -3,
        -10 => 5,
        -20 => 10,
        _ => 0,
    };
    if stunned {
        total -= 1 + rolls.below(5) as i32;
    }
    total
}

impl<'a> World<'a> {
    fn gait_definition<'b>(&self, actor: &Monster<'b>) -> Option<&'b MonsterDefinition>
    where
        'a: 'b,
    {
        self.monster_def(actor)
    }

    /// Flags of the individual. The fixed actors have no definition of their
    /// own, so the catalog answers for their species.
    pub(in crate::world) fn gait_flag(&self, actor: &Monster<'_>, flag: &str) -> bool {
        actor.has_monster_flag(flag)
            || actor.definition.is_none()
                && self
                    .gait_definition(actor)
                    .is_some_and(|d| d.has_flag(flag))
    }

    fn size_of(&self, actor: &Monster<'_>) -> i16 {
        self.gait_definition(actor)
            .map_or(0, |d| d.combat.size_penalty)
    }

    pub(in crate::world) fn gait(&self, actor: &Monster<'_>) -> Gait {
        let def = self.gait_definition(actor);
        Gait::new(
            |flag| {
                actor.has_monster_flag(flag)
                    || (actor.definition.is_none() && def.is_some_and(|d| d.has_flag(flag)))
            },
            def.map_or(0, |d| d.combat.size_penalty),
            actor.timers.state.buried.is_some(),
        )
    }

    /// Random numbers of one action. They read the combat stream without
    /// advancing it, so no other draw moves.
    fn gait_rolls(&self, index: usize, now: u64, salt: u64) -> Random {
        let actor = &self.zombies[index];
        let mut rolls = Random(self.combat.0 ^ TAG);
        for part in [
            now,
            actor.spawn_index as u64,
            actor.credit + actor.move_debt_hundredths(),
            salt,
        ] {
            rolls = Random(rolls.next() ^ part);
        }
        rolls
    }

    fn solid_field(&self, p: Point) -> bool {
        self.fields_at(p)
            .any(|(kind, _)| kind == FieldKind::Foamcrete)
    }

    /// BN's g->is_in_sunlight.
    fn sunlit(&self, p: Point, now: u64) -> bool {
        self.map.outside(p)
            && self.ambient_light() >= 40
            && self
                .senses
                .as_ref()
                .map_or(true, |s| !s.calendar.at(now).is_night)
            && self
                .weather()
                .map_or(true, |w| !self.map.catalog().climate.sunless(&w.id))
    }

    /// monster::will_move_to without the other creatures. None if the square
    /// is closed to this monster, else the price of the step from `from`.
    pub(in crate::world) fn gait_cost(
        &self,
        actor: &Monster<'_>,
        from: Point,
        to: Point,
        now: u64,
    ) -> Option<u32> {
        let vehicles = self.monsters_meet_vehicles();
        let to_veh = self.vehicle_at(to);
        if to_veh.is_some() && !vehicles {
            return None;
        }
        if vehicles && self.vehicle_wall(from, to) {
            return None;
        }
        let cell = self.map.resident(to)?;
        let gait = self.gait(actor);
        let tile = |flag| has_flag(cell, flag);
        let flag = |id: &str| self.gait_flag(actor, id);
        if let Some(v) = to_veh {
            if flag("AQUATIC") && self.mount_has(to, "BOARDABLE") {
                return None;
            }
            let dest = self.vehicle_foothold(&self.map, v, to)?;
            if self.hazard_fields_enabled() && self.avoids_field(actor, to) {
                return None;
            }
            if gait.flies {
                return Some(100);
            }
            let source = match self.vehicle_at(from) {
                Some(vf) => self.vehicle_foothold(&self.map, vf, from).unwrap_or(0),
                None => self.map.at(from)?.move_cost().unwrap_or(0),
            };
            let cost = (50 * u32::from(source) + 50 * u32::from(dest)) / 2;
            return (cost > 0).then_some(cost);
        }
        if vehicles && self.vehicle_at(from).is_some() {
            if cell.move_cost().is_none()
                || tile("DEEP_WATER") && !gait.submerges && !gait.flies
                || flag("AQUATIC") && !tile("SWIMMABLE")
                || flag("SUNDEATH") && self.sunlit(to, now)
                || self.size_of(actor) < 0
                    && cell
                        .terrain
                        .flag_bits
                        .has(crate::catalog::flags::TileFlags::SMALL_PASSAGE)
                || self.shuns(
                    actor,
                    to,
                    actor.attitude(self.player) == MonsterAttitude::Attack,
                )
            {
                return None;
            }
            if gait.flies {
                return Some(100);
            }
            let vf = self.vehicle_at(from).expect("checked");
            let source = self.vehicle_foothold(&self.map, vf, from).unwrap_or(0);
            let dest = cell.move_cost()?;
            let cost = (50 * u32::from(source) + 50 * u32::from(dest)) / 2;
            return (cost > 0).then_some(cost);
        }
        if !self.map.supported(cell) && !gait.flies {
            return None;
        }
        if cell.move_cost().is_none() || self.solid_field(to) {
            let open = if gait.digging() {
                tile("BURROWABLE")
            } else {
                (gait.flies || flag("CLIMBS")) && tile("CLIMBABLE") && self.map.open_above(to)
            };
            if !open {
                return None;
            }
        }
        if tile("DEEP_WATER") && !gait.submerges && !gait.flies
            || flag("AQUATIC") && !tile("SWIMMABLE")
            || flag("DIGS") && !cell.terrain.diggable && !tile("BURROWABLE")
            || flag("SUNDEATH") && self.sunlit(to, now)
            || self.size_of(actor) < 0
                && cell
                    .terrain
                    .flag_bits
                    .has(crate::catalog::flags::TileFlags::SMALL_PASSAGE)
            || self.shuns(
                actor,
                to,
                actor.attitude(self.player) == MonsterAttitude::Attack,
            )
        {
            return None;
        }
        gait.step_cost(self.map.at(from)?, cell, self.map.open_above(to))
    }

    /// The PATH_AVOID_* tests of monster::will_move_to. An attacking monster
    /// does not mind sharp ground.
    pub(in crate::world) fn shuns(&self, actor: &Monster<'_>, to: Point, attacking: bool) -> bool {
        let Some(cell) = self.map.at(to) else {
            return true;
        };
        let flag = |id: &str| self.gait_flag(actor, id);
        let tile = |id| has_flag(cell, id);
        let fly = flag("FLIES");
        let tiny = self.size_of(actor) == 30;
        let air = tile("NO_FLOOR") && !self.deck_holds(self.active_zone(), to);
        let complex = flag("PATH_AVOID_DANGER_2");
        let simple = complex || flag("PATH_AVOID_DANGER_1");
        (simple || flag("PATH_AVOID_FIRE")) && cell.terrain.id == "t_lava"
            || (simple || flag("PATH_AVOID_FALL"))
                && !fly
                && (air
                    || !tiny
                        && !flag("CLIMBS")
                        && matches!(
                            cell.terrain.id.as_str(),
                            "t_pit" | "t_pit_spiked" | "t_pit_glass"
                        ))
            || simple && !attacking && !fly && !tiny && tile("SHARP")
            || complex
                && flag("SEES")
                && !tile("NO_FLOOR")
                && self.unsafe_stair_trap(self.active_zone(), &self.map, to)
            || self.hazard_fields_enabled() && self.avoids_field(actor, to)
    }

    /// map::can_open_door for a monster standing on `from`.
    fn can_open(&self, actor: &Monster<'_>, from: Point, door: Point) -> bool {
        let Some(cell) = self.map.at(door) else {
            return false;
        };
        let opens = |d: &crate::Definition| d.open.as_deref().map(|id| id != "t_null");
        if self.monsters_meet_vehicles() && self.vehicle_at(door).is_some() {
            return self.gait_flag(actor, "CAN_OPEN_DOORS")
                && self.vehicle_door(door) == Some(false)
                && !self.vehicle_wall(from, door);
        }
        self.gait_flag(actor, "CAN_OPEN_DOORS")
            && self.vehicle_at(door).is_none()
            && opens(cell.terrain)
                .or_else(|| cell.furniture.and_then(opens))
                .unwrap_or(false)
            && (!has_flag(cell, "OPENCLOSE_INSIDE") || !self.map.outside(from))
    }

    /// Whether the monster stands on an obstacle that it climbs over. The
    /// answer says whether the obstacle is furniture.
    pub fn climbing(&self, actor: &Monster<'_>) -> Option<bool> {
        let cell = self.map.at(actor.position)?;
        (cell.move_cost().is_none()
            && has_flag(cell, "CLIMBABLE")
            && !self.gait_flag(actor, "FLIES")
            && self.in_wave(gates::COMBAT_MONSTER_GAIT))
        .then(|| {
            cell.furniture
                .is_some_and(|f| f.flag_bits.has(crate::catalog::flags::TileFlags::CLIMBABLE))
        })
    }

    /// Whether the monster is underground.
    pub fn burrowed(&self, actor: &Monster<'_>) -> bool {
        self.in_wave(gates::COMBAT_MONSTER_GAIT) && self.gait(actor).digging()
    }

    /// ATTACKMON: a brute strikes whatever monster is in its way. One that can
    /// push does that instead.
    fn whacks(&self, actor: &Monster<'_>) -> bool {
        self.faction_fights()
            && self.gait_flag(actor, "ATTACKMON")
            && !self.gait_flag(actor, "PUSH_MON")
            && !self.gait_flag(actor, "STATIONARY")
            && !actor.on_survivors_side()
    }

    /// The other creature on `p` as a candidate square of the monster.
    fn candidate(&self, index: usize, p: Point, routed: bool, now: u64) -> Choice {
        let actor = &self.zombies[index];
        if p == self.player
            || self.npc_at(p).is_some()
            || !self.monsters_meet_vehicles() && self.vehicle_at(p).is_some()
        {
            return Choice::Closed;
        }
        let mut occupied = false;
        if let Some(other) = self.zombies.iter().find(|m| m.position == p) {
            let fights = self.faction_fights();
            if fights && self.attitude_to_monster(actor, other) == Stance::Hostile {
                return Choice::Enemy;
            }
            // Without fights a friend of the survivor is an enemy that this
            // rule does not attack.
            let spared = !fights
                && other.attitude(self.player) == MonsterAttitude::Friend
                && actor.attitude(self.player) != MonsterAttitude::Friend;
            let pushes = self.advanced_tactics_enabled() && self.gait_flag(actor, "PUSH_MON");
            if spared || !pushes && !self.whacks(actor) {
                return Choice::Closed;
            }
            occupied = true;
        }
        if self.can_open(actor, actor.position, p) {
            return Choice::Door;
        }
        let passable = self.gait_cost(actor, actor.position, p, now).is_some();
        if !passable && !routed {
            return match self.monster_bash_force(index, p) {
                Some((force, min, max)) if bash_rating(force, min, max) > 0 => {
                    Choice::Bash(bash_rating(force, min, max))
                }
                _ => Choice::Closed,
            };
        }
        if occupied {
            Choice::Occupied
        } else {
            Choice::Free
        }
    }

    /// One decision of monster::decide_action towards `goal`, which may lie
    /// off the map.
    fn gait_choice(&self, index: usize, goal: (i32, i32), now: u64, free: u64) -> Step {
        let actor = &self.zombies[index];
        let origin = actor.position;
        let squares = actor
            .timers
            .state
            .route
            .as_ref()
            .map_or(&[][..], |r| &r.squares[..]);
        let toward = |p: Point| (i32::from(p.x), i32::from(p.y));
        let (destination, routed) = match squares.first() {
            None => (goal, false),
            Some(&next) if adjacent(origin, next) => (
                toward(next),
                squares.last().is_some_and(|&p| toward(p) == goal),
            ),
            Some(_) => return Step::Stale,
        };
        let d = (
            destination.0 - i32::from(origin.x),
            destination.1 - i32::from(origin.y),
        );
        let offsets = if routed { vec![d] } else { closer(d) };
        let options: Vec<_> = offsets
            .into_iter()
            .filter_map(|step| {
                let p = offset(origin, step)?;
                self.map.at(p)?;
                Some((step, self.candidate(index, p, routed, now)))
            })
            .collect();
        let mut rolls = self.gait_rolls(index, now, salt::CHOICE + 16 * free);
        let stumbles = self.gait_flag(actor, "STUMBLES");
        let Some(chosen) = choose(&options, d, stumbles, routed, || rolls.below(2) == 0) else {
            return Step::Idle;
        };
        let (step, choice) = options[chosen];
        let p = offset(origin, step).expect("candidate on the map");
        let other = self.zombies.iter().any(|m| m.position == p);
        match (choice, self.gait_cost(actor, origin, p, now)) {
            (Choice::Enemy, _) => Step::Strike(p),
            (Choice::Door, _) => Step::Door(p),
            (Choice::Bash(_), _) => Step::Bash(p),
            (_, None) if self.monster_bash_force(index, p).is_some() => Step::Bash(p),
            (_, _) if other && self.whacks(actor) => Step::Strike(p),
            (_, _) if other => Step::Push(p),
            (_, Some(cost)) => Step::Walk(p, cost),
            (_, None) => Step::Fail,
        }
    }

    /// Whether this monster ever plans a way round.
    pub(super) fn plans(&self, index: usize) -> bool {
        self.gait_definition(&self.zombies[index])
            .is_some_and(|d| d.path.max_dist > 0)
    }

    fn ask_route(&mut self, index: usize) {
        if self.plans(index) {
            self.zombies[index]
                .timers
                .state
                .route
                .get_or_insert_with(Default::default)
                .asked = true;
        }
    }

    fn drop_route(&mut self, index: usize) {
        let state = &mut self.zombies[index].timers.state;
        if let Some(route) = &mut state.route {
            route.squares.clear();
            if **route == Route::default() {
                state.route = None;
            }
        }
    }

    /// An action that does nothing costs 100 moves and asks for a route.
    fn action_failed(&mut self, index: usize) -> bool {
        if !self.zombies[index].spend(MOVES_PER_TURN) {
            return false;
        }
        self.drop_route(index);
        self.ask_route(index);
        true
    }

    /// BN's default planner with its weights: the shortest sum from the goal
    /// back to the monster. None if the species cannot reach it by plan.
    pub(super) fn plan_route(&self, index: usize, goal: Point) -> Option<Vec<Point>> {
        let actor = &self.zombies[index];
        let def = self.gait_definition(actor)?;
        let path = def.path;
        let origin = actor.position;
        let (dx, dy) = gap(origin, goal);
        if origin == goal || f64::from(dx).hypot(f64::from(dy)) > f64::from(path.max_dist) {
            return None;
        }
        let speed = u64::from(actor.stats.speed.max(1));
        let limit = match path.max_length {
            Some(n) => 50 * u64::from(n),
            None => 250 * u64::from(path.max_dist),
        } * speed;
        let flag = |id: &str| self.gait_flag(actor, id);
        let gait = self.gait(actor);
        let attacking = actor.attitude(self.player) == MonsterAttitude::Attack;
        let avoid_sharp = path.avoid_sharp
            || !attacking && (flag("PATH_AVOID_DANGER_1") || flag("PATH_AVOID_DANGER_2"));
        let avoid_traps = path.avoid_traps || flag("PATH_AVOID_DANGER_2") && flag("SEES");
        let strength = path.bash_strength.unwrap_or(def.bashing_strength());
        // The price of entering `p` from `from`, beside the price of `from`.
        let enter = |p: Point| -> Option<u64> {
            // BN never reads the tile of the goal (pathfinding.cpp 607-609).
            if p == goal {
                return Some(0);
            }
            let cell = self.map.resident(p)?;
            if p != origin
                && (!gait.flies && !self.map.supported(cell)
                    || avoid_sharp && has_flag(cell, "SHARP")
                    || avoid_traps && self.unsafe_stair_trap(self.active_zone(), &self.map, p))
            {
                return None;
            }
            match cell.move_cost() {
                Some(mc) => Some(if path.avoid_rough && mc > 2 {
                    1600 * speed
                } else {
                    0
                }),
                None if path.allow_open_doors && self.map.opens(p) => Some(200 * speed),
                None if flag("CLIMBS") && has_flag(cell, "CLIMBABLE") => Some(300 * speed),
                None => {
                    let bash = self.bash_rule(&cell.furniture.unwrap_or(cell.terrain).site)?;
                    match bash_rating(strength, bash.min, bash.max) {
                        0 => None,
                        1 => Some(24000 * speed),
                        rating => Some(2000 * speed / u64::from(rating)),
                    }
                }
            }
        };
        let step = |from: Point, to: Point| {
            let mc = self.map.at(from).and_then(|c| c.move_cost()).unwrap_or(0);
            u64::from(mc)
                * if from.x != to.x && from.y != to.y {
                    75
                } else {
                    50
                }
        };
        let width = usize::from(self.map.width());
        let height = usize::from(self.map.height());
        let len = width * height;
        let slot = |p: Point| usize::from(p.y) * width + usize::from(p.x);
        if width > 0
            && height > 0
            && width <= crt_kernel::DIJKSTRA_MAX_W
            && height <= crt_kernel::DIJKSTRA_MAX_H
            && limit < u64::from(u32::MAX / 2)
        {
            struct KernelGaitScratch {
                costs: Box<crt_kernel::DijkstraCostSoA>,
                scratch: Box<crt_kernel::DijkstraScratchSoA>,
            }
            impl Default for KernelGaitScratch {
                fn default() -> Self {
                    Self {
                        costs: Box::new(crt_kernel::DijkstraCostSoA::default()),
                        scratch: Box::new(crt_kernel::DijkstraScratchSoA::default()),
                    }
                }
            }
            thread_local! {
                static KERNEL_GAIT: std::cell::RefCell<KernelGaitScratch> =
                    std::cell::RefCell::new(KernelGaitScratch::default());
            }
            let result = KERNEL_GAIT.with(|cell| {
                let mut k = cell.borrow_mut();
                let KernelGaitScratch { costs, scratch } = &mut *k;
                costs.width = width as u16;
                costs.height = height as u16;
                for bx in 0..=(width + 1) {
                    costs.enter_extra[0][bx] = u32::MAX;
                    costs.move_cost[0][bx] = 0;
                    costs.enter_extra[height + 1][bx] = u32::MAX;
                    costs.move_cost[height + 1][bx] = 0;
                }
                for by in 1..=height {
                    costs.enter_extra[by][0] = u32::MAX;
                    costs.move_cost[by][0] = 0;
                    costs.enter_extra[by][width + 1] = u32::MAX;
                    costs.move_cost[by][width + 1] = 0;
                }
                let mut zero_cost = false;
                for y in 0..height {
                    for x in 0..width {
                        let p = Point {
                            x: x as u16,
                            y: y as u16,
                        };
                        let mc = self.map.at(p).and_then(|c| c.move_cost()).unwrap_or(0);
                        let extra = match enter(p) {
                            Some(e) if e <= limit => e as u32,
                            _ => u32::MAX,
                        };
                        if mc == 0 && p != goal && extra == 0 {
                            zero_cost = true;
                        }
                        costs.enter_extra[y + 1][x + 1] = extra;
                        costs.move_cost[y + 1][x + 1] = mc;
                    }
                }
                if zero_cost {
                    return None;
                }
                let reachable = crt_kernel::dijkstra_grid(
                    costs,
                    scratch,
                    [origin.x + 1, origin.y + 1],
                    [goal.x + 1, goal.y + 1],
                    limit as u32,
                );
                if !reachable {
                    return Some(None);
                }
                let mut way = Vec::new();
                let mut at = origin;
                while at != goal {
                    let at_best =
                        u64::from(scratch.best[usize::from(at.y) + 1][usize::from(at.x) + 1]);
                    at = Direction::ALL
                        .into_iter()
                        .filter_map(|dir| at.neighbor(dir))
                        .find(|&next| {
                            self.map.at(next).is_some() && {
                                let ny = usize::from(next.y) + 1;
                                let nx = usize::from(next.x) + 1;
                                let nb = scratch.best[ny][nx];
                                let extra = costs.enter_extra[ny][nx];
                                nb != u32::MAX
                                    && extra != u32::MAX
                                    && u64::from(nb) + step(at, next) + u64::from(extra) == at_best
                            }
                        })?;
                    way.push(at);
                }
                Some(Some(way))
            });
            if let Some(found) = result {
                return found;
            }
        }
        #[derive(Default)]
        struct GaitScratch {
            epoch: u32,
            seen: Vec<u32>,
            best: Vec<u64>,
            queue: BinaryHeap<Reverse<(u64, u16, u16)>>,
        }
        thread_local! {
            static GAIT_SCRATCH: std::cell::RefCell<GaitScratch> =
                std::cell::RefCell::new(GaitScratch::default());
        }
        GAIT_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            if scratch.seen.len() < len {
                scratch.seen.resize(len, 0);
                scratch.best.resize(len, u64::MAX);
            }
            if scratch.epoch == u32::MAX {
                scratch.seen.fill(0);
                scratch.epoch = 1;
            } else {
                scratch.epoch += 1;
            }
            scratch.queue.clear();
            let epoch = scratch.epoch;
            let GaitScratch {
                seen, best, queue, ..
            } = &mut *scratch;
            let goal_slot = slot(goal);
            seen[goal_slot] = epoch;
            best[goal_slot] = 0;
            queue.push(Reverse((0, goal.y, goal.x)));
            while let Some(Reverse((sum, y, x))) = queue.pop() {
                let at = Point { x, y };
                let at_slot = slot(at);
                if seen[at_slot] != epoch || sum > best[at_slot] {
                    continue;
                }
                if at == origin {
                    break;
                }
                let Some(extra) = enter(at) else {
                    continue;
                };
                for dir in Direction::ALL {
                    let Some(from) = at.neighbor(dir).filter(|&p| self.map.at(p).is_some()) else {
                        continue;
                    };
                    let total = sum + step(from, at) + extra;
                    let from_slot = slot(from);
                    let cur = if seen[from_slot] == epoch {
                        best[from_slot]
                    } else {
                        u64::MAX
                    };
                    if total <= limit && total < cur {
                        seen[from_slot] = epoch;
                        best[from_slot] = total;
                        queue.push(Reverse((total, from.y, from.x)));
                    }
                }
            }
            let origin_slot = slot(origin);
            if seen[origin_slot] != epoch || best[origin_slot] == u64::MAX {
                return None;
            }
            let mut way = Vec::new();
            let mut at = origin;
            while at != goal {
                let at_best = best[slot(at)];
                at = Direction::ALL
                    .into_iter()
                    .filter_map(|dir| at.neighbor(dir))
                    .find(|&next| {
                        self.map.at(next).is_some()
                            && seen[slot(next)] == epoch
                            && best[slot(next)] != u64::MAX
                            && enter(next).is_some_and(|extra| {
                                best[slot(next)] + step(at, next) + extra == at_best
                            })
                    })?;
                way.push(at);
            }
            Some(way)
        })
    }

    /// What a fleeing monster gets away from. BN takes the nearest creature
    /// in sight, a resident too (monmove.cpp 661-681); the survivor keeps a
    /// tie. Without a resident in sight the clue stays.
    pub(super) fn flight_source_with(
        &self,
        index: usize,
        clue: Option<Point>,
        now: u64,
        cached_sees: Option<bool>,
    ) -> Option<Point> {
        let actor = &self.zombies[index];
        let near = |p: Point| {
            actor
                .position
                .x
                .abs_diff(p.x)
                .max(actor.position.y.abs_diff(p.y))
        };
        let sees = cached_sees.unwrap_or_else(|| self.sees_survivor(actor, now));
        let survivor = sees.then(|| near(self.player));
        self.npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .filter(|n| self.sees_actor_at(actor, n.position, 100, now))
            .map(|n| n.position)
            .min_by_key(|&p| near(p))
            .filter(|&p| survivor.map_or(true, |d| near(p) < d))
            .or(clue)
    }

    /// Hunt or flee for one action. `seen` says that the target is the
    /// survivor in sight, and `free` counts the doors this act has opened.
    /// False once the monster has to wait for more moves.
    pub(super) fn gait_act(
        &mut self,
        index: usize,
        target: Point,
        seen: bool,
        flee: bool,
        now: u64,
        free: &mut u64,
    ) -> bool {
        self.gait_act_with_plan(index, target, seen, flee, now, free, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn gait_act_with_plan(
        &mut self,
        index: usize,
        target: Point,
        seen: bool,
        flee: bool,
        now: u64,
        free: &mut u64,
        planned: Option<&super::speculative::RoutePlan>,
    ) -> bool {
        if self.zombies[index].credit < 50 * SECOND {
            return false;
        }
        let origin = self.zombies[index].position;
        let at = (i32::from(target.x), i32::from(target.y));
        let goal = if flee {
            (
                2 * i32::from(origin.x) - at.0,
                2 * i32::from(origin.y) - at.1,
            )
        } else {
            at
        };
        let on_map = offset(Point { x: 0, y: 0 }, goal).filter(|&p| self.map.at(p).is_some());
        // A goal that is not a target in sight asks for a route when it changes.
        if self.plans(index) && !seen {
            let route = self.zombies[index]
                .timers
                .state
                .route
                .get_or_insert_with(Default::default);
            if route.goal != on_map {
                route.goal = on_map;
                route.asked = true;
            }
        }
        let mut step = self.gait_choice(index, goal, now, *free);
        let asked = self.zombies[index]
            .timers
            .state
            .route
            .as_ref()
            .is_some_and(|r| r.asked);
        // An action without a step answers a request for a way. A way that
        // was lost is planned again at once. Any other way is kept while
        // something is in it.
        let stale = matches!(step, Step::Stale);
        let replan = stale || asked && matches!(step, Step::Idle);
        if stale {
            self.drop_route(index);
            step = Step::Idle;
        }
        if let (true, Some(goal_square)) = (replan, on_map) {
            let way = match planned.filter(|p| p.matches(self, index, goal_square)) {
                Some(p) => {
                    #[cfg(test)]
                    debug_assert_eq!(p.route, self.plan_route(index, goal_square));
                    p.route.clone()
                }
                None => self.plan_route(index, goal_square),
            };
            let route = self.zombies[index]
                .timers
                .state
                .route
                .get_or_insert_with(Default::default);
            route.asked = false;
            let has_way = way.is_some();
            route.squares = way.unwrap_or_default();
            if has_way {
                step = self.gait_choice(index, goal, now, *free);
            }
        }
        match step {
            // BN's stationary monster acts in every way but walking.
            Step::Walk(..) if self.gait_flag(&self.zombies[index], "STATIONARY") => {
                return self.zombies[index].spend(MOVES_PER_TURN);
            }
            Step::Walk(p, cost) => {
                let (slot, mon, from) = (
                    self.zombies[index].spawn_index,
                    self.zombies[index].kind.id().to_owned(),
                    self.zombies[index].position,
                );
                if !self.lua_allow_monster_move(slot, &mon, from, p, false) {
                    self.zombies[index].credit = 0;
                    return false;
                }
                if self.shove_and_step(index, goal, p, now) {
                    return self.hp > 0;
                }
                if !self.zombies[index].spend(cost) {
                    return false;
                }
                self.zombies[index].finish_rally(now);
                self.arrive_monster(index, p, now);
            }
            Step::Door(p) => {
                *free += 1;
                if *free > 8 {
                    return false;
                }
                self.open_monster_door(index, p, now);
            }
            Step::Bash(p) => {
                if self.zombies[index].credit < 100 * SECOND {
                    return false;
                }
                if !self.monster_bash_at(index, p, now) {
                    return self.action_failed(index);
                }
            }
            Step::Push(p) => {
                if self.zombies[index].credit < 100 * SECOND {
                    return false;
                }
                let slot = self.zombies[index].spawn_index;
                if !self.shove(index, p, 0, 0, now) {
                    return self
                        .monster_index(slot)
                        .is_some_and(|i| self.action_failed(i));
                }
            }
            Step::Strike(p) => {
                let actor = &self.zombies[index];
                let tame = self.gait_flag(actor, "PACIFIST") || actor.stats.melee_dice == 0;
                let enemy = self.zombies.iter().position(|m| m.position == p);
                let Some(enemy) = enemy.filter(|_| !tame) else {
                    return self.action_failed(index);
                };
                return self.strike_rival(index, enemy, now) == Hunt::Acted;
            }
            Step::Fail => return self.action_failed(index),
            Step::Idle | Step::Stale => {
                if !self.zombies[index].spend(MOVES_PER_TURN) {
                    return false;
                }
                if self.may_stumble(index) {
                    self.wander_step(index, now);
                }
            }
        }
        true
    }

    /// monster::push_to. True if the pusher got its way.
    fn shove(&mut self, index: usize, at: Point, boost: i32, depth: u8, now: u64) -> bool {
        let pusher = &self.zombies[index];
        if !self.advanced_tactics_enabled()
            || !self.gait_flag(pusher, "PUSH_MON")
            || depth > 2
            || pusher.timers.state.shoved.is_some()
        {
            return false;
        }
        let Some(victim) = self.zombies.iter().position(|m| m.position == at) else {
            return false;
        };
        let other = &self.zombies[victim];
        let origin = pusher.position;
        if other.webbed() > 0
            || other.down_until() > now
            || other.leash_state().tied
            || other.bound().is_some()
            || self.gait_cost(pusher, origin, at, now).is_none()
        {
            return false;
        }
        let pusher_slot = pusher.spawn_index;
        let victim_slot = other.spawn_index;
        let mut rolls = self.gait_rolls(index, now, salt::SHOVE + 16 * u64::from(depth));
        let defend = stability(
            other,
            self.size_of(other),
            other.stunned_until() >= now.max(1),
            &mut rolls,
        );
        let attack = stability(
            pusher,
            self.size_of(pusher),
            pusher.stunned_until() >= now.max(1),
            &mut rolls,
        ) + boost;
        if defend > attack {
            return false;
        }
        let terrain_cost = |w: &Self, p| {
            (!w.solid_field(p))
                .then(|| w.map.at(p).and_then(|c| c.move_cost()))
                .flatten()
        };
        let from = 50 * u32::from(terrain_cost(self, at).unwrap_or(0));
        let price = i32::try_from(from)
            .unwrap_or(i32::MAX)
            .max(200 - 10 * (attack - defend))
            .max(0) as u32;
        self.zombies[index].timers.state.shoved = Some(Box::new(Shoved {
            until: now.div_ceil(SECOND) * SECOND + SECOND,
        }));
        let way = gap(origin, at);
        for _ in 0..6 {
            let step = (rolls.below(3) as i32 - 1, rolls.below(3) as i32 - 1);
            if step == (0, 0) {
                continue;
            }
            let turn = (step.0 - way.0).abs() + (step.1 - way.1).abs();
            if turn > 2 {
                continue;
            }
            let Some(dest) = offset(at, step).filter(|&p| self.map.resident(p).is_some()) else {
                continue;
            };
            let Some(mc) = terrain_cost(self, dest) else {
                continue;
            };
            let cell = self.map.at(dest).expect("square on the map");
            if !self.map.supported(cell) || self.vehicle_at(dest).is_some() {
                continue;
            }
            let roll = attack - (defend + turn + i32::from(mc) - 2);
            if roll < 0 {
                continue;
            }
            // Before the monsters: a ridden animal shares the survivor's
            // square and is never pushed.
            if dest == self.player || self.npc_at(dest).is_some() {
                continue;
            }
            if self.zombies.iter().any(|m| m.position == dest) {
                let Some(v) = self.monster_index(victim_slot) else {
                    return false;
                };
                if !self.shove(v, dest, roll, depth + 1, now) {
                    return false;
                }
                if let Some(i) = self.monster_index(pusher_slot) {
                    if self.zombies.iter().any(|m| m.position == at) {
                        self.zombies[i].push_moves(price);
                    } else {
                        self.shove_forward(i, at, price, now);
                    }
                }
                if let Some(v) = self.monster_index(victim_slot) {
                    self.zombies[v].push_moves(50 * u32::from(mc));
                }
                return true;
            }
            if self.gait_flag(&self.zombies[victim], "IMMOBILE") {
                return true;
            }
            self.zombies[victim].position = dest;
            self.knock_down(victim, now, from / 100 + 1);
            self.invalidate_visibility();
            self.check_leash_range(victim);
            if let Some(i) = self.monster_index(pusher_slot) {
                self.shove_forward(i, at, price, now);
            }
            return true;
        }
        if boost > 0 || attack < 2 * defend {
            return false;
        }
        // Trample: the two change places.
        self.zombies[victim].position = origin;
        self.zombies[index].position = at;
        if !self.gait_flag(&self.zombies[victim], "STUN_IMMUNE") {
            let turns = rolls.below(3);
            let other = &mut self.zombies[victim];
            other.timers.stunned_until =
                (other.timers.stunned_until.max(now) + turns * SECOND).min(now + 255 * SECOND);
            if from <= 100 {
                other.push_moves(from);
            }
            other.credit = 0;
        } else if from <= 100 {
            self.zombies[victim].push_moves(from);
        }
        if from > 100 {
            self.knock_down(victim, now, from / 100 + 1);
        }
        self.zombies[index].push_moves(price);
        self.invalidate_visibility();
        true
    }

    /// The most a monster may owe for the movement rules, in hundredths of a
    /// move. BN sets no bound, and pushes can add up: every pusher may charge
    /// the same victim again, an immobile one included. So who owes for a
    /// push has only the limit by elapsed time. Otherwise only a crossing owes.
    pub(in crate::world) fn gait_debt_limit(&self, m: &Monster<'_>) -> u64 {
        if !self.in_wave(gates::COMBAT_MONSTER_GAIT) {
            0
        } else if m.timers.state.pushed.is_some() {
            u64::MAX
        } else if self.gait_flag(m, "CLIMBS") || self.gait_flag(m, "FLIES") {
            150 * u64::from(MOVES_PER_TURN)
        } else {
            0
        }
    }

    fn knock_down(&mut self, index: usize, now: u64, turns: u32) {
        let actor = &mut self.zombies[index];
        actor.timers.down_until = actor
            .timers
            .down_until
            .max(now + u64::from(turns.min(255)) * SECOND);
    }

    /// The pusher steps into the square that it cleared and pays for both.
    fn shove_forward(&mut self, index: usize, to: Point, price: u32, now: u64) {
        let (slot, mon, from) = (
            self.zombies[index].spawn_index,
            self.zombies[index].kind.id().to_owned(),
            self.zombies[index].position,
        );
        if !self.lua_allow_monster_move(slot, &mon, from, to, false) {
            self.zombies[index].credit = 0;
            return;
        }
        let actor = &self.zombies[index];
        let cost = self.gait_cost(actor, actor.position, to, now).unwrap_or(0);
        let actor = &mut self.zombies[index];
        actor.push_moves(cost);
        actor.push_moves(price);
        actor.finish_rally(now);
        self.arrive_monster(index, to, now);
    }

    /// Everything of monster::move_to after the payment. The actor may be
    /// gone afterwards.
    pub(in crate::world) fn arrive_monster(&mut self, index: usize, to: Point, now: u64) {
        if !self.in_wave(gates::COMBAT_MONSTER_GAIT) {
            self.zombies[index].position = to;
            self.on_monster_trap(index, now);
            return;
        }
        let before = self.gait(&self.zombies[index]);
        let slot = self.zombies[index].spawn_index;
        self.zombies[index].position = to;
        let state = &mut self.zombies[index].timers.state;
        if let Some(route) = &mut state.route {
            if route.squares.first() == Some(&to) {
                route.squares.remove(0);
                if **route == Route::default() {
                    state.route = None;
                }
            }
        }
        self.footfall(index, before, now);
        let cell = self.map.at(to).expect("arrived on the map");
        let dived = before.dives(cell);
        self.zombies[index].timers.state.buried =
            (before.can_dig && dived).then(|| Box::new(Buried {}));
        if before.touches_ground() {
            self.rough_ground(index, now);
        }
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        self.on_monster_trap(index, now);
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let Some(cell) = self.map.at(self.zombies[index].position) else {
            return;
        };
        if before.can_dig && before.submerges && !dived && cell.terrain.diggable {
            self.zombies[index].timers.state.buried = Some(Box::new(Buried {}));
        }
        self.raise_mound(index, now);
    }

    /// Sharp and rough ground. The armor is a threshold and is not subtracted.
    fn rough_ground(&mut self, index: usize, now: u64) {
        let actor = &self.zombies[index];
        let Some(cell) = self.map.at(actor.position) else {
            return;
        };
        let sharp = has_flag(cell, "SHARP");
        let rough = has_flag(cell, "ROUGH");
        if !sharp && !rough {
            return;
        }
        let mut rolls = self.gait_rolls(index, now, salt::GROUND);
        let first = 1 + rolls.below(10) as u32;
        let second = 1 + rolls.below(2) as u32;
        let armor = self
            .monster_defenses(actor)
            .map_or(0, |stats| stats.resistance(DamageType::Cut));
        let mut damage = 0;
        if sharp && rolls.below(4) != 0 && armor < first {
            damage += first;
        }
        if rough && rolls.below(6) == 0 && armor < second {
            damage += second;
        }
        if damage > 0 {
            self.apply_monster_hit(index, damage, KillCredit::Other);
        }
    }

    /// A burrower pushes up a mound of dirt where it passes.
    fn raise_mound(&mut self, index: usize, now: u64) {
        let actor = &self.zombies[index];
        let p = actor.position;
        let gait = self.gait(actor);
        let Some(cell) = self.map.at(p) else {
            return;
        };
        if !gait.digging()
            || !cell.terrain.diggable
            || cell.terrain.id == "t_dirtmound"
            || !self.settlement_enabled()
            || self.crop_at(p).is_some()
        {
            return;
        }
        let Some(mound) = self.map.catalog().terrain("t_dirtmound") else {
            return;
        };
        if self
            .gait_rolls(index, now, salt::MOUND)
            .below(gait.mound_chance())
            == 0
        {
            self.edit_site(
                p,
                crate::Cell {
                    terrain: mound,
                    furniture: cell.furniture,
                },
            );
        }
    }

    pub(in crate::world) fn open_monster_door(&mut self, index: usize, door: Point, now: u64) {
        if self.monsters_meet_vehicles() && self.vehicle_at(door).is_some() {
            let from = self.zombies[index].position;
            if self.use_vehicle_door(from, door, true) {
                self.refresh_door_senses(door);
                self.monster_sound(index, door, 50, now);
            }
            return;
        }
        if self.map.change_door(door, true) {
            self.refresh_door_senses(door);
            self.monster_sound(index, door, 50, now);
        }
    }

    fn footfall(&mut self, index: usize, gait: Gait, now: u64) {
        let actor = &self.zombies[index];
        if let Some(volume) = gait.footstep(self.gait_flag(actor, "LOUDMOVES")) {
            self.monster_sound(index, actor.position, volume, now);
        }
    }

    /// monster::stumble: one time in ten a step to a random free neighbour.
    fn wander_step(&mut self, index: usize, now: u64) {
        let mut rolls = self.gait_rolls(index, now, salt::STUMBLE);
        if rolls.below(10) != 0 {
            return;
        }
        let actor = &self.zombies[index];
        let origin = actor.position;
        let flag = |id| self.gait_flag(actor, id);
        let dry = flag("NO_BREATHE")
            && !flag("SWIMS")
            && !flag("AQUATIC")
            && self
                .map
                .at(origin)
                .is_some_and(|c| !has_flag(c, "SWIMMABLE"));
        let mut around: Vec<_> = Direction::ALL
            .into_iter()
            .filter_map(|dir| origin.neighbor(dir))
            .collect();
        while !around.is_empty() {
            let p = around.remove(rolls.below(around.len() as u64) as usize);
            let Some(cell) = self.map.at(p) else {
                continue;
            };
            if p == self.player
                || self.npc_at(p).is_some()
                || self.zombies.iter().any(|m| m.position == p)
                || cell
                    .terrain
                    .flag_bits
                    .has(crate::catalog::flags::TileFlags::NO_FLOOR)
                || dry && has_flag(cell, "SWIMMABLE")
                || self
                    .gait_cost(&self.zombies[index], origin, p, now)
                    .is_none()
            {
                continue;
            }
            let (slot, mon) = (
                self.zombies[index].spawn_index,
                self.zombies[index].kind.id().to_owned(),
            );
            if !self.lua_allow_monster_move(slot, &mon, origin, p, false) {
                continue;
            }
            let crossing = self
                .gait(&self.zombies[index])
                .crossing(cell, self.map.open_above(p));
            if let Some(cost) = crossing {
                self.zombies[index].charge_moves(cost);
            }
            self.arrive_monster(index, p, now);
            return;
        }
    }

    /// Whether the monster stumbles at all while it has nothing to do.
    fn may_stumble(&self, index: usize) -> bool {
        let actor = &self.zombies[index];
        let def = actor
            .definition
            .is_none()
            .then(|| self.gait_definition(actor))
            .flatten();
        !["IMMOBILE", "RIDEABLE_MECH", "STATIONARY"]
            .iter()
            .any(|flag| {
                actor.has_monster_flag(flag)
                    || (actor.definition.is_none() && def.is_some_and(|d| d.has_flag(flag)))
            })
    }

    /// An idle monster pays 100 moves and stumbles, again and again.
    pub(super) fn idle_step(&mut self, index: usize, now: u64) {
        if !self.may_stumble(index) || self.dormant_in_compartment(index, now, None) {
            self.zombies[index].credit = 0;
            return;
        }
        let slot = self.zombies[index].spawn_index;
        let mut index = index;
        while self.zombies[index].spend(MOVES_PER_TURN) {
            self.wander_step(index, now);
            let Some(found) = self.monster_index(slot) else {
                return;
            };
            index = found;
        }
    }

    /// A stunned monster stumbles once a second and loses all its moves.
    pub(super) fn stunned_step(&mut self, index: usize, now: u64) {
        let actor = &self.zombies[index];
        if actor.stunned_until() >= now
            && actor.down_until() < now
            && actor.webbed() == 0
            && actor.move_debt_hundredths() == 0
            && self.may_stumble(index)
        {
            let slot = actor.spawn_index;
            self.wander_step(index, now);
            if let Some(i) = self.monster_index(slot) {
                self.zombies[i].timers.move_debt = 0;
            }
        }
    }

    /// HIT_AND_RUN: a blow, hit or miss, starts a flight of four turns, or
    /// adds them to a running one.
    pub(in crate::world) fn start_retreat(&mut self, slot: usize, now: u64) {
        if !self.in_wave(gates::COMBAT_MONSTER_GAIT) {
            return;
        }
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[index];
        if actor.stats.melee_dice == 0 || !self.gait_flag(actor, "HIT_AND_RUN") {
            return;
        }
        let turn = now.div_ceil(SECOND) * SECOND;
        let until = match actor.retreat_until() {
            Some(until) if until >= turn + SECOND => until + 4 * SECOND,
            _ => turn + 5 * SECOND,
        };
        self.zombies[index].timers.state.retreat = Some(Box::new(Retreat {
            until: until.min(now + (LONGEST_RUN + 1) * SECOND),
        }));
    }
}

impl Map<'_> {
    /// Whether a route may count on opening the door on `p`, stage by stage.
    /// BN's planner asks whether the door's own square is under a roof, not
    /// where the monster stands (pathfinding.cpp 803-814).
    fn opens(&self, p: Point) -> bool {
        let mut cell = self.at(p);
        if cell.is_some_and(|c| has_flag(c, "OPENCLOSE_INSIDE")) && self.outside(p) {
            return false;
        }
        for _ in 0..3 {
            cell = cell.and_then(|c| self.door_transition(c, true));
            if cell.is_some_and(|c| c.move_cost().is_some()) {
                return true;
            }
        }
        false
    }

    /// Whether no floor covers `p`: the test of BN's can_climb_over.
    fn open_above(&self, p: Point) -> bool {
        if self.at(p).map_or(true, |c| c.terrain.roof.is_some()) {
            return false;
        }
        match self.overhead_at(p) {
            Some(above) => above
                .terrain
                .flag_bits
                .has(crate::catalog::flags::TileFlags::NO_FLOOR),
            None => self.elevation() >= 0 && self.sky_above(p),
        }
    }

    /// Whether `p` itself is open above. An imported map saved for each square
    /// whether any of the nine above it is open. A square is open only if all
    /// nine around it say so, which gives a straight roof edge back.
    fn sky_above(&self, p: Point) -> bool {
        let saved = |q: Point| {
            self.native
                .as_ref()
                .is_some_and(|n| n.sky.contains_key(&(q.x / 12, q.y / 12)))
        };
        self.admits_daylight(p)
            && (!saved(p)
                || (-1..=1)
                    .flat_map(|y| (-1..=1).map(move |x| (x, y)))
                    .filter_map(|step| offset(p, step))
                    .filter(|&q| self.at(q).is_some() && saved(q))
                    .all(|q| self.admits_daylight(q)))
    }

    /// BN's !is_outside, inverted: a square is outside if any of the nine
    /// squares around it is open to the sky. An imported map saved that
    /// answer.
    pub(in crate::world) fn outside(&self, p: Point) -> bool {
        if self.elevation() < 0 {
            return false;
        }
        if self.native.is_some() {
            return self.admits_daylight(p);
        }
        (p.y.saturating_sub(1)..=p.y.saturating_add(1)).any(|y| {
            (p.x.saturating_sub(1)..=p.x.saturating_add(1)).any(|x| {
                let near = Point { x, y };
                self.at(near).is_some() && self.outdoors(near)
            })
        })
    }

    /// Where a monster may be in a game with these rules, whatever its
    /// species: on an open square, over one without floor where fliers go, on
    /// an obstacle that can be climbed, or inside ground that can be burrowed.
    pub(in crate::world) fn perch(&self, p: Point) -> bool {
        self.resident(p).is_some_and(|cell| {
            cell.move_cost().is_some()
                || has_flag(cell, "CLIMBABLE") && self.open_above(p)
                || has_flag(cell, "BURROWABLE")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map::NativeFloor, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::{Arc, OnceLock};

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let monster = |id: &str, flags: &[&str]| {
                json!({"type":"MONSTER","id":id,"hp":100,"speed":100,"aggression":100,
                    "morale":100,"vision_day":20,"vision_night":20,"melee_dice":1,
                    "melee_dice_sides":1,"flags":flags})
            };
            let rows = json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".",
                    "flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_open_air","name":"open air","move_cost":2,
                    "symbol":" ","flags":["TRANSPARENT","NO_FLOOR"]},
                {"type":"terrain","id":"t_roofed","name":"roofed","move_cost":2,"symbol":"_",
                    "roof":"t_dirt"},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#",
                    "roof":"t_dirt"},
                {"type":"terrain","id":"t_door_o","name":"open door","move_cost":2,
                    "symbol":"'","flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_door_locked","name":"locked door","move_cost":0,
                    "symbol":"+","flags":["OPENCLOSE_INSIDE"],"open":"t_door_o","roof":"t_dirt"},
                {"type":"MONSTER","id":"porter","hp":100,"speed":100,"melee_dice":1,
                    "melee_dice_sides":1,"flags":["CAN_OPEN_DOORS"],
                    "path_settings":{"max_dist":20,"allow_open_doors":true}},
                monster("flier", &["FLIES", "SEES", "HEARS"]),
                monster("pusher", &["PUSH_MON", "SEES"]),
                {"type":"MONSTER","id":"brute","hp":100,"speed":100,"melee_dice":10,
                    "melee_dice_sides":10,"flags":["PUSH_MON"]},
                monster("steed", &[]),
            ]);
            Catalog::from_json(&rows.to_string()).unwrap()
        })
    }

    fn map(rows: &[&str]) -> Map<'static> {
        let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_dirt",
            "terrain":{"o":"t_open_air","_":"t_roofed","#":"t_wall","L":"t_door_locked"}}))
        .unwrap();
        spec.build(data()).unwrap()
    }

    fn game(map: Map<'static>) -> World<'static> {
        let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(7);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    }

    /// On an upper floor open air has no floor. A flier may cross it, so a
    /// save taken while it is there must load.
    #[test]
    fn a_flier_over_open_air_can_be_saved() {
        let make = || {
            let mut upper = map(&["..ooo..."]);
            upper.set_elevation(1);
            let mut w = game(upper);
            w.spawn_monster(Point { x: 6, y: 0 }, "flier").unwrap();
            w
        };
        let mut w = make();
        w.zombies[0].position = Point { x: 3, y: 0 };
        let saved = w.snapshot().unwrap();
        let mut copy = make();
        copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(copy.zombies[0].position, Point { x: 3, y: 0 });
    }

    /// A ridden animal shares the square of the survivor. A chain of pushes
    /// must not move it from there.
    #[test]
    fn a_chain_of_pushes_stops_at_the_survivor() {
        for seed in 0..200 {
            let mut w = game(map(&["....."]));
            w.seed_combat(seed);
            for (x, id) in [(3, "pusher"), (2, "pusher"), (1, "steed")] {
                w.spawn_monster(Point { x, y: 0 }, id).unwrap();
            }
            w.zombies[2].position = w.player;
            w.zombies[1].position = Point { x: 1, y: 0 };
            w.zombies[0].position = Point { x: 2, y: 0 };
            w.shove(0, Point { x: 1, y: 0 }, 0, 0, 100);
            let steed = w.zombies.iter().find(|m| m.kind.id() == "steed");
            assert_eq!(steed.unwrap().position, w.player, "{seed}");
        }
    }

    /// BN pushes nobody who cannot move, a netted monster included
    /// (effect.cpp 1284-1295).
    #[test]
    fn a_tied_monster_is_not_pushed() {
        for seed in 0..100 {
            let mut w = game(map(&[".....", "....."]));
            w.seed_combat(seed);
            for (x, id) in [(3, "pusher"), (2, "steed")] {
                w.spawn_monster(Point { x, y: 0 }, id).unwrap();
            }
            w.zombies[1].timers.state.conditions =
                serde_json::from_value(json!({"tied":"net","rules":0})).unwrap();
            assert!(!w.shove(0, Point { x: 2, y: 0 }, 0, 0, 100), "{seed}");
            assert_eq!(w.zombies[1].position, Point { x: 2, y: 0 }, "{seed}");
        }
    }

    /// The planner counts on an inside-only door when the door's own square is
    /// under a roof on all sides, not when the monster is (pathfinding.cpp
    /// 803-814). The door of an outer wall lies under the roof edge, so BN
    /// plans no way through it, even from inside the house.
    #[test]
    fn a_planner_judges_a_locked_door_by_its_own_square() {
        let outer = ["____#....", "____L....", "____#...."];
        let inner = ["__#__", "__L__", "__#__"];
        for (rows, goal, opens) in [(outer, 7, false), (inner, 4, true)] {
            let mut w = game(map(&rows));
            w.spawn_monster(Point { x: 1, y: 1 }, "porter").unwrap();
            let way = w.plan_route(0, Point { x: goal, y: 1 });
            assert_eq!(way.is_some(), opens, "{goal}: {way:?}");
        }
    }

    /// BN never reads the tile of the goal (pathfinding.cpp 607-609), so a way
    /// leads up to a goal inside a wall.
    #[test]
    fn a_planner_reaches_a_goal_in_a_wall() {
        let mut w = game(map(&["....#"]));
        w.spawn_monster(Point { x: 1, y: 0 }, "porter").unwrap();
        let way = w.plan_route(0, Point { x: 4, y: 0 });
        assert_eq!(
            way.and_then(|w| w.last().copied()),
            Some(Point { x: 4, y: 0 })
        );
    }

    /// A pusher can leave without a record, as a summon that expires does, or
    /// turn into a species that does not push, while its victim still owes
    /// for the push. The save must load.
    #[test]
    fn a_push_debt_outlives_its_pusher() {
        let make = |pusher| {
            let mut w = game(map(&["......", "######"]));
            w.spawn_monster(Point { x: 5, y: 0 }, pusher).unwrap();
            w.spawn_monster(Point { x: 4, y: 0 }, "steed").unwrap();
            w
        };
        let mut w = (0..100)
            .find_map(|seed| {
                let mut w = make("brute");
                w.seed_combat(seed);
                w.advance_time(100).unwrap();
                w.zombies[0].position = Point { x: 2, y: 0 };
                w.zombies[1].position = Point { x: 1, y: 0 };
                w.zombies[1].credit = 0;
                w.shove(0, Point { x: 1, y: 0 }, 0, 0, 100);
                (w.zombies[1].move_debt_hundredths() > 0).then_some(w)
            })
            .expect("some seed charges the victim");
        // The pusher turns into a species that does not push.
        w.zombies[0].kind = w.zombies[1].kind;
        w.zombies[0].stats = w.zombies[1].stats;
        let saved = w.snapshot().unwrap();
        let mut copy = make("steed");
        copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert!(copy.zombies[1].move_debt_hundredths() > 0);
    }

    /// An imported map saved for each square only whether one of the nine
    /// above it is open. Below a straight roof edge that must not count the
    /// covered square as open, because BN looks at the one square above.
    #[test]
    fn a_square_under_a_roof_edge_is_covered() {
        let mut m = map(&["......", "......", "......"]);
        // Open sky over x 0..=2, a roof from x 3: the spread mask reaches 3.
        let row = 0b0000_0000_1111;
        m.native = Some(Arc::new(NativeFloor {
            bare: Default::default(),
            origin: [0; 3],
            saved: 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: [((0, 0), [row; 12])].into(),
            sites: Default::default(),
        }));
        assert!(m.open_above(Point { x: 2, y: 1 }));
        assert!(!m.open_above(Point { x: 3, y: 1 }));
    }
}
