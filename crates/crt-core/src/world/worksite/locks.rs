//! Picking locks (BN `iuse::pick_lock`, `lockpick_activity_actor`), cracking
//! safes (BN `iexamine::safe`), and who may open a door that only latches from
//! inside (BN `map::open_door` with `OPENCLOSE_INSIDE`).

use anyhow::{Context, Result};

use super::pry::{
    blocked_refusal, check_work, dice, message, only, placed, riding_refusal, square,
};
use crate::{
    gates,
    random::Random,
    world::{
        items::{has_flag, ItemDrop},
        vehicles,
        work::{
            Activity, Finish, Flow, Interruption, Job, Order, Plan, Resumed, Target, Tool, Words,
            Work, Worker,
        },
        World,
    },
    Bash, Cell, Direction, Item, Point, SiteRules, MOVES_PER_TURN,
};

const FINGERPICK_BIONIC: &str = "bio_lockpick";
/// Largest volume that BN's doors::close_door can move aside, in ml.
const MAX_NUDGE: u64 = 25_000;

/// Loose items encountered while closing a map door. A single item can be
/// named even after it moved to another square or merged into a stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoorNudge {
    TooBig(Item),
    TooMuch,
    NoSpace,
    Pushed(Option<Item>),
}

/// Moves of picking with a lock pick of this quality.
pub(in crate::world) fn pick_moves(quality: i16, dexterity: u8, mechanics: u8) -> u32 {
    let moves =
        60_000 - 6000 * i64::from(quality) - (i64::from(dexterity) + i64::from(mechanics)) * 2300;
    moves.clamp(1000, 60_000) as u32
}

/// How well a pick does, against a lock roll of 1 to 120. `damage` counts the
/// whole levels of CRT, two for each 4 points that BN subtracts per thousand.
pub(in crate::world) fn pick_roll(quality: i16, dexterity: u8, mechanics: u8, damage: u32) -> i32 {
    let skill = 1.3_f64.powi(mechanics.into()) + f64::from(quality) - f64::from(damage) / 2.;
    (5. * skill + f64::from(dexterity) / 4.) as i32
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct Picked {
    pub open: bool,
    pub damaged: bool,
    pub practice: u32,
    /// An alarm on the square goes off.
    pub loud: bool,
}

/// The dice of one finished attempt.
pub(in crate::world) fn pick(
    rolls: &mut Random,
    roll: i32,
    mechanics: u8,
    perfect: bool,
    durable: bool,
) -> Picked {
    let lock = 1 + rolls.below(120) as i32;
    let open = perfect || roll >= lock;
    let damaged = !open && !durable && 2 * i64::from(lock) > 3 * i64::from(roll);
    let mut practice = if open { lock as u32 } else { 0 };
    if !perfect {
        practice += (1u32 << mechanics.min(30)) + 1;
    }
    let loud = !perfect && lock + dice(rolls, 1, 30) > roll;
    Picked {
        open,
        damaged,
        practice,
        loud,
    }
}

/// Seconds of cracking a safe by ear.
pub(super) fn crack_seconds(mechanics: u8, perception: u8, item: bool, hearing: f32) -> u32 {
    let mut seconds = 7200 - 600 * i64::from(mechanics);
    if perception > 10 {
        seconds -= 300 * i64::from(perception - 10);
    }
    if item {
        seconds -= 600;
    }
    // Poor hearing adds time.
    seconds -= (300. * (hearing - 1.)) as i64;
    seconds.clamp(300, i64::from(u32::MAX / 100)) as u32
}

impl World<'_> {
    /// BN `is_deaf`.
    pub(in crate::world) fn cannot_hear(&self) -> bool {
        self.deafness().is_some_and(|d| d.total()) || self.deafened_by_gear()
    }

    fn safecracking_item(&self) -> bool {
        self.items.batches().any(|(_, batch)| {
            batch.position.is_none()
                && self
                    .item_definition(batch.kind)
                    .is_some_and(|d| d.flags.contains("SAFECRACK"))
        })
    }

    /// The `bash` rule of a tile. BN inherits it member by member, so a house
    /// window that writes only its items breaks as `t_window` does. The latch
    /// shuts such a window from outside, and smashing it is the way in.
    /// Earlier rules take each block whole.
    pub(in crate::world) fn bash_rule<'s>(&self, site: &'s SiteRules) -> Option<&'s Bash> {
        if self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            return site.whole.bash.as_ref();
        }
        site.whole_bash
            .as_ref()
            .filter(|_| self.in_wave(gates::W_LOCKS))
            .or(site.bash.as_ref())
    }

    /// Whether somebody at `from` can open or close `door`, as far as its
    /// latch is concerned. Earlier rules have no latch.
    pub(in crate::world) fn may_open(&self, door: Point, from: Point) -> bool {
        !self.in_wave(gates::W_LOCKS) || self.map.latch_yields(door, from)
    }

    /// Probe a door without actuating it. BN includes the door underfoot
    /// in the prompt and checks for the player only after choosing Close.
    pub fn can_operate_door(&self, at: Point, open: bool) -> bool {
        if self.player.x.abs_diff(at.x) > 1
            || self.player.y.abs_diff(at.y) > 1
            || self.vehicle_wall(self.player, at)
        {
            return false;
        }
        if let Some(target) = self.vehicle_door_target(at, open) {
            return target;
        }
        self.map.at(at).is_some_and(|cell| {
            self.may_open(at, self.player) && self.map.door_transition(cell, open).is_some()
        })
    }

    /// A saved area boundary is not a wall. Test the latch on the door's
    /// own map, using the survivor's actual side of the wall.
    fn neighbor_door(&self, dir: Direction, open: bool) -> Option<(String, Point)> {
        if !self.in_wave(gates::B_SCENARIO_NEIGHBORS) || self.boarded_vehicle().is_some() {
            return None;
        }
        let (id, at) = self.scenario_neighbor(dir)?;
        let floor = self.zones.parked.get(&id)?;
        let cell = floor.map.at(at)?;
        if self.vehicle_in_zone(&id, at).is_some()
            || self.npc_in_zone(&id, at).is_some()
            || floor.monsters.iter().any(|monster| monster.position == at)
            || self.in_wave(gates::W_LOCKS)
                && has_flag(cell, "OPENCLOSE_INSIDE")
                && !self.map.inside(self.player)
        {
            return None;
        }
        floor.map.door_transition(cell, open)?;
        Some((id, at))
    }

    pub fn can_operate_neighbor_door(&self, dir: Direction, open: bool) -> bool {
        self.neighbor_door(dir, open).is_some()
    }

    /// The last action's door feedback, including a refusal across a map edge.
    pub fn last_door_nudge(&self) -> Option<DoorNudge> {
        self.last_door_nudge
    }

    /// BN's doors::close_door allows at most 25 L in the way. A safe keeps
    /// its contents, and only a closed NOITEM square displaces loose items.
    pub(in crate::world) fn close_map_door(&mut self, at: Point) -> Option<u32> {
        let cell = self.map.at(at)?;
        // An exposed inside latch used to block this window from both sides.
        // Give it the scenario cost without repricing earlier successful closes.
        let exterior_window = has_flag(cell, "WINDOW")
            && has_flag(cell, "OPENCLOSE_INSIDE")
            && self.map.saved_outside(at) == Some(true);
        if !self.in_wave(gates::W_LOCKS) || (self.scenario_origin().is_none() && !exterior_window) {
            return self.map.change_door(at, false).then_some(MOVES_PER_TURN);
        }
        let closed = self.map.door_transition(cell, false)?;
        let (volume, count) = match cell.furniture.map(|f| f.id.as_str()) {
            Some("f_crate_o") => return None,
            Some("f_safe_o") => (0, 0),
            _ => self.square_load(at, &[]),
        };
        if volume > MAX_NUDGE {
            let large = self
                .ground_instances_at(at)
                .find(|&it| self.dimensions(it).1 > MAX_NUDGE);
            self.last_door_nudge =
                Some(large.map_or(DoorNudge::TooMuch, |it| DoorNudge::TooBig(it.kind)));
            return None;
        }
        let single = (count == 1).then(|| self.ground_instances_at(at).next().unwrap().kind);
        if count > 0 && has_flag(closed, "NOITEM") {
            // Normal overflow may discard an item when every destination is
            // full. Commit the door and all its displaced items together.
            let mut next = self.clone();
            next.map.change_door(at, false).then_some(())?;
            let moved = self.ground_instances_at(at).all(|item| {
                matches!(
                    next.settle_overflowing(at, &[item.id], false),
                    ItemDrop::Placed { .. } | ItemDrop::Merged { .. }
                )
            });
            if !moved {
                self.last_door_nudge = Some(DoorNudge::NoSpace);
                return None;
            }
            *self = next;
        } else {
            self.map.change_door(at, false).then_some(())?;
        }
        self.last_door_nudge = (count > 0).then_some(DoorNudge::Pushed(single));
        Some(vehicles::CLOSE_MOVES + (volume / 500) as u32)
    }

    /// A door or an open window may have been the last square occupied
    /// before crossing. A parked floor must retain a legal return square.
    pub(super) fn neighbor_return_square(
        &self,
        id: &str,
        at: Point,
        changed: crate::Cell<'_>,
    ) -> Option<Point> {
        let floor = self.zones.parked.get(id)?;
        let map = &floor.map;
        if at != floor.player || (map.supported(changed) && changed.move_cost().is_some()) {
            return Some(floor.player);
        }
        self.vacant_square(id, at)
    }

    /// Any other free square of a parked floor.
    pub(in crate::world) fn vacant_square(&self, id: &str, at: Point) -> Option<Point> {
        let floor = self.zones.parked.get(id)?;
        let map = &floor.map;
        (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .find(|&p| {
                p != at
                    && map.standing_cost(p).is_some()
                    && self.npc_in_zone(id, p).is_none()
                    && self.vehicle_in_zone(id, p).is_none()
                    && !floor.monsters.iter().any(|m| m.position == p)
            })
    }

    /// Opening on a bump has the same exceptions as a local step. Reassign
    /// the floor's saved return square when closing the door we walked out of.
    pub(in crate::world) fn operate_neighbor_door(
        &mut self,
        dir: Direction,
        open: bool,
        bump: bool,
    ) -> Option<u32> {
        let (id, at) = self.neighbor_door(dir, open)?;
        let floor = &self.zones.parked[&id];
        let cell = floor.map.at(at)?;
        if bump && (floor.map.standing_cost(at).is_some() || !cell.can_bump_open()) {
            return None;
        }
        let changed = floor.map.door_transition(cell, open)?;
        let reserved = self.neighbor_return_square(&id, at, changed)?;
        // Move the items on the door's own floor. Return to the survivor's
        // map before charging time or updating their line of sight.
        let cost = self.with_parked_area(&id, |w| {
            if open {
                w.map.change_door(at, true).then_some(MOVES_PER_TURN)
            } else {
                w.close_map_door(at)
            }
        })??;
        let zone = std::sync::Arc::make_mut(self.zones.parked.get_mut(&id).expect("adjacent map"));
        zone.player = reserved;
        self.invalidate_visibility();
        Some(cost)
    }

    /// Why the survivor cannot open or close the square next to them by hand,
    /// for a client to say instead of a bare refusal.
    pub fn locked_door(&self, at: Point) -> Option<Words> {
        if !self.in_wave(gates::W_LOCKS) {
            return None;
        }
        let cell = self.map.at(at)?;
        let flag = |name: &str| {
            cell.terrain.flags.contains(name)
                || cell.furniture.is_some_and(|f| f.flags.contains(name))
        };
        let shut = cell.move_cost().is_none();
        let latched = !self.map.latch_yields(at, self.player);
        if shut && flag("LOCKED") {
            Some(Words::new("문이 잠겨 있습니다.", "The door is locked."))
        } else if !latched {
            None
        } else if !shut && cell.terrain.close.is_some() {
            Some(Words::new(
                "문은 안에서만 닫을 수 있습니다.",
                "It closes only from inside.",
            ))
        } else if shut && cell.terrain.open.is_some() && flag("WINDOW") {
            Some(Words::new(
                "창문은 안에서만 열 수 있습니다.",
                "The window opens only from inside.",
            ))
        } else if shut && cell.terrain.open.is_some() {
            Some(Words::new(
                "문은 안에서만 열 수 있습니다.",
                "The door opens only from inside.",
            ))
        } else {
            None
        }
    }
}

/// The square with a lock, and whether the furniture holds it. Furniture
/// without a lock result blocks the terrain below it.
fn lock_target<'a>(
    world: &World<'a>,
    worker: Worker,
    target: &Target,
) -> Option<(Point, Cell<'a>, bool)> {
    let (at, cell) = square(world, worker, target)?;
    let (furniture, next) = match cell.furniture {
        Some(f) => (true, f.site.lock.picked.as_deref()?),
        None => (false, cell.terrain.site.lock.picked.as_deref()?),
    };
    world
        .has_tile(furniture, next)
        .then_some((at, cell, furniture))
}

/// The square with a locked vehicle door (BN `is_pickable`). Furniture with
/// a lock of its own comes first, as `lock_target` decides.
fn door_target(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let (at, cell) = square(world, worker, target)?;
    (cell.furniture.is_none() && world.locked_vehicle_doors(at).is_some()).then_some(at)
}

/// Where a lock pick can work: a lock of the map or of a vehicle door.
fn pickable(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    lock_target(world, worker, target)
        .map(|(at, ..)| at)
        .or_else(|| door_target(world, worker, target))
}

/// The square is beside the worker and free. A vehicle door is part of the
/// vehicle that stands there, so only a creature is in its way.
fn workable(world: &World<'_>, at: Point) -> bool {
    world.work_square(at).is_ok()
        || world.locked_vehicle_doors(at).is_some()
            && world.player.x.abs_diff(at.x) <= 1
            && world.player.y.abs_diff(at.y) <= 1
            && world.npc_at(at).is_none()
            && !world.zombies.iter().any(|m| m.position == at)
}

/// Open the lock and say what BN says. Returns the square.
fn open_lock(
    world: &mut World<'_>,
    at: Point,
    cell: Cell<'_>,
    furniture: bool,
    said: &mut Vec<Words>,
) -> Result<()> {
    let lock = match cell.furniture.filter(|_| furniture) {
        Some(f) => &f.site.lock,
        None => &cell.terrain.site.lock,
    };
    said.push(message(
        &lock.pick_message,
        ("자물쇠가 열립니다…", "The lock opens…"),
    ));
    let next = lock.picked.as_deref().context("nothing to pick")?;
    world.reshape(at, furniture, next)
}

/// The pick of an order, its quality and its flags.
struct Lockpick {
    id: u64,
    quality: i16,
    perfect: bool,
    durable: bool,
    damage: u32,
    most: u32,
    /// Whether this kind can be damaged at all.
    wears: bool,
}

impl World<'_> {
    fn lockpick(&self, tool: Option<u64>) -> Option<Lockpick> {
        let id = tool?;
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        let recipes = self.map.catalog().recipe_catalog().ok()?;
        Some(Lockpick {
            id,
            quality: recipes.quality(self.item_id(item.kind), "LOCKPICK")?,
            perfect: def.flags.contains("PERFECT_LOCKPICK"),
            durable: def.flags.contains("DURABLE_LOCKPICK"),
            damage: self.pick_damage(id),
            most: def.max_damage,
            wears: self.map.catalog().pick_wears(self.item_id(item.kind)),
        })
    }

    fn dexterity(&self) -> u8 {
        self.spell_survivor().map_or(8, |s| s.dexterity)
    }

    /// One level of damage, which destroys a pick at its last level.
    fn damage_pick(&mut self, tool: &Lockpick) -> bool {
        if tool.damage >= tool.most {
            return true;
        }
        self.wear_pick(tool.id);
        false
    }
}

fn plan_pick(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    if world.is_riding() {
        return Err(riding_refusal());
    }
    pickable(world, order.worker, &order.target)
        .filter(|&at| workable(world, at))
        .ok_or_else(blocked_refusal)?;
    // The fingerpick only works through its own job.
    let tool = world.lockpick(order.tool).ok_or_else(|| {
        Words::new(
            "필요한 도구가 손 닿는 곳에 없습니다.",
            "There is no tool for this in reach.",
        )
    })?;
    world.tool_pays(order.tool)?;
    let moves = if tool.perfect {
        500
    } else {
        pick_moves(tool.quality, world.dexterity(), world.skill("mechanics"))
    };
    Ok(Plan { moves, note: None })
}

fn finish_pick(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let target = lock_target(world, work.order.worker, &work.order.target);
    let door = door_target(world, work.order.worker, &work.order.target);
    let at = target.map(|(at, ..)| at).or(door);
    let (Some(at), Some(tool)) = (at, world.lockpick(work.order.tool)) else {
        return Ok(Finish::default());
    };
    let mechanics = world.skill("mechanics");
    let roll = pick_roll(tool.quality, world.dexterity(), mechanics, tool.damage);
    let picked = pick(&mut work.rolls, roll, mechanics, tool.perfect, tool.durable);
    let mut said = Vec::new();
    let mut destroyed = false;
    if picked.open {
        match target {
            Some((at, cell, furniture)) => open_lock(world, at, cell, furniture, &mut said)?,
            None => {
                world.unlock_vehicle_doors(at);
                said.push(Words::new("자물쇠가 열립니다…", "The lock opens…"));
            }
        }
    } else if picked.damaged && tool.wears {
        destroyed = world.damage_pick(&tool);
        said.push(if destroyed {
            Words::new(
                "잠금 장치를 여는데 실패했고, 도구가 파괴되었습니다.",
                "The lock stumps your efforts to pick it, and you destroy your tool.",
            )
        } else {
            Words::new(
                "잠금 장치를 여는데 실패했고, 도구가 손상되었습니다.",
                "The lock stumps your efforts to pick it, and you damage your tool.",
            )
        });
    } else {
        said.push(Words::new(
            "잠금 장치를 여는데 실패했습니다.",
            "The lock stumps your efforts to pick it.",
        ));
    }
    world.practice("mechanics", picked.practice, 99);
    // A picked lock of an alarmed door turns into a door without an alarm.
    let alarmed = world.map.at(at).is_some_and(|cell| {
        cell.terrain.flags.contains("ALARMED")
            || cell.furniture.is_some_and(|f| f.flags.contains("ALARMED"))
    });
    if picked.loud && alarmed {
        world.trip_alarm(90, &mut said);
    } else if picked.loud && door.is_some() {
        // BN sets off the alarm of a vehicle whose security works.
        if let Some(id) = world.vehicle_at(at).map(|v| v.id) {
            if world.set_off_alarm(id) {
                said.push(Words::new("차량 경보가 울립니다!", "The car alarm sounds!"));
            }
        }
    }
    if destroyed {
        world.dismiss_item(tool.id);
    }
    Ok(Finish {
        said,
        ..Finish::default()
    })
}

fn read_lockpick(
    worker: Worker,
    data: &serde_json::Value,
    saved: &crate::world::work::SavedActivity<'_>,
) -> Result<Resumed> {
    // Without a fingerpick BN writes its null item, not JSON null.
    let fake = &data["fake_lockpick"];
    anyhow::ensure!(
        fake.is_null() || fake["typeid"] == "null",
        "the fingerpick is the job pick_lock_bionic"
    );
    let at = (saved.absolute)(&data["target"]).context("the lock is out of reach")?;
    let mut order = super::pry::bare_order(worker, at);
    order.tool = Some((saved.item)(&data["lockpick"]).context("the lock pick is lost")?);
    Ok(Resumed {
        order,
        notes: serde_json::Value::Null,
    })
}

fn lock_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    match pickable(world, work.order.worker, &work.order.target) {
        Some(at) if workable(world, at) => Ok(()),
        _ => Err(blocked_refusal()),
    }
}

pub(super) const PICK: Job = Job {
    id: "pick_lock",
    wave: gates::W_LOCKS,
    name: ("자물쇠 따기", "Pick the lock"),
    activities: &[Activity {
        id: "ACT_LOCKPICK",
        read: |_, worker, saved| read_lockpick(worker, &saved.row["actor"]["actor_data"], saved),
    }],
    tools: &[Tool::Quality("LOCKPICK", 1)],
    interruption: Interruption::Restart,
    choices: |world, worker, target| only(pickable(world, worker, target).is_some()),
    plan: plan_pick,
    start: |world, work| world.pay_tool(work.order.tool),
    ready: |world, work| {
        lock_ready(world, work)?;
        world
            .lockpick(work.order.tool)
            .map(drop)
            .ok_or_else(blocked_refusal)
    },
    pace: |world, work| world.activity_pace("ACT_LOCKPICK", work.order.worker),
    finish: finish_pick,
    check: |_, work| check_work(work, 1, 60_000),
    ..Job::PLAIN
};

impl World<'_> {
    fn fingerpick_cost(&self) -> u64 {
        self.map
            .catalog()
            .bionic(FINGERPICK_BIONIC)
            .map_or(0, |b| b.activation_j.into())
    }
}

pub(super) const FINGERPICK: Job = Job {
    id: "pick_lock_bionic",
    wave: gates::W_LOCKS,
    name: ("손가락 만능열쇠로 따기", "Pick with Fingerpick"),
    interruption: Interruption::Restart,
    choices: |world, worker, target| {
        only(world.has_bionic(FINGERPICK_BIONIC) && pickable(world, worker, target).is_some())
    },
    plan: |world, order| {
        if world.is_riding() {
            return Err(riding_refusal());
        }
        pickable(world, order.worker, &order.target)
            .filter(|&at| workable(world, at))
            .ok_or_else(blocked_refusal)?;
        let cost = world.fingerpick_cost();
        if world.bionic_power_j() < cost {
            return Err(Words::new(
                "생체 전력이 모자랍니다.",
                "Not enough bionic power.",
            ));
        }
        Ok(Plan {
            moves: 500,
            note: Some(Words::new(format!("{cost} J"), format!("{cost} J"))),
        })
    },
    start: |world, _| {
        world.change_implant_power(-(world.fingerpick_cost() as i64));
        Ok(())
    },
    ready: lock_ready,
    pace: |world, work| world.activity_pace("ACT_LOCKPICK", work.order.worker),
    finish: |world, work| {
        let target = lock_target(world, work.order.worker, &work.order.target);
        let door = door_target(world, work.order.worker, &work.order.target);
        if target.is_none() && door.is_none() {
            return Ok(Finish::default());
        }
        let picked = pick(&mut work.rolls, 0, 0, true, true);
        let mut said = Vec::new();
        match (target, door) {
            (Some((at, cell, furniture)), _) => {
                open_lock(world, at, cell, furniture, &mut said)?;
            }
            (None, Some(at)) => {
                world.unlock_vehicle_doors(at);
                said.push(Words::new("자물쇠가 열립니다…", "The lock opens…"));
            }
            (None, None) => {}
        }
        world.practice("mechanics", picked.practice, 99);
        Ok(Finish {
            said,
            ..Finish::default()
        })
    },
    check: |_, work| check_work(work, 1, 500),
    ..Job::PLAIN
};

fn safe_target(world: &World<'_>, worker: Worker, target: &Target) -> Option<Point> {
    let (at, cell) = square(world, worker, target)?;
    let safe = cell
        .furniture
        .is_some_and(|f| f.site.examine.as_deref() == Some("safe"));
    (safe && world.has_tile(true, "f_safe_c") && world.has_tile(true, "f_safe_o")).then_some(at)
}

impl World<'_> {
    fn can_decode(&self) -> bool {
        self.skill("mechanics") >= 5
    }

    /// Whether the survivor cracks safes, by skill or by ear.
    fn cracks_safes(&self) -> bool {
        self.can_decode() || self.hearing_ability() > 1.5 || self.safecracking_item()
    }

    fn deaf_to_tumblers(&self) -> Result<(), Words> {
        if !self.can_decode() && self.cannot_hear() {
            Err(Words::new(
                "귀가 들리지 않으면 금고를 딸 수 없습니다!",
                "You can't crack a safe while deaf!",
            ))
        } else {
            Ok(())
        }
    }
}

fn crack_ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    let at = safe_target(world, work.order.worker, &work.order.target)
        .filter(|&at| world.work_square(at).is_ok());
    at.ok_or_else(blocked_refusal)?;
    if !world.can_decode() && world.cannot_hear() {
        return Err(Words::new(
            "더이상 딸깍거리는 소리가 들리지 않아 멈춥니다.",
            "You can't hear the tumblers anymore, so you stop.",
        ));
    }
    Ok(())
}

pub(super) const CRACK: Job = Job {
    id: "crack_safe",
    wave: gates::W_LOCKS,
    name: ("금고 따기", "Crack the safe"),
    activities: &[Activity {
        id: "ACT_CRACKING",
        read: |_, worker, saved| placed(worker, saved),
    }],
    choices: |world, worker, target| {
        only(safe_target(world, worker, target).is_some() && world.cracks_safes())
    },
    plan: |world, order| {
        if world.is_riding() {
            return Err(riding_refusal());
        }
        safe_target(world, order.worker, &order.target)
            .filter(|&at| world.work_square(at).is_ok())
            .ok_or_else(blocked_refusal)?;
        world.deaf_to_tumblers()?;
        let seconds = crack_seconds(
            world.skill("mechanics"),
            world.perception(),
            world.safecracking_item(),
            world.hearing_ability(),
        );
        Ok(Plan {
            moves: seconds.saturating_mul(100),
            note: None,
        })
    },
    ready: crack_ready,
    pace: |world, work| world.activity_pace("ACT_CRACKING", work.order.worker),
    turn: |world, work| {
        Ok(match crack_ready(world, work) {
            Ok(()) => Flow::Go,
            Err(words) => Flow::Stop(words),
        })
    },
    finish: |world, work| {
        let Some(at) = safe_target(world, work.order.worker, &work.order.target) else {
            return Ok(Finish::default());
        };
        world.reshape(at, true, "f_safe_c")?;
        Ok(Finish {
            said: vec![
                Words::new(
                    "기분좋은 딸깍소리와 함께 금고의 자물쇠가 열립니다!",
                    "With a satisfying click, the lock on the safe opens!",
                ),
                Words::new("이제 문을 열 수 있습니다.", "Now you can open its door."),
            ],
            ..Finish::default()
        })
    },
    check: |_, work| check_work(work, 1, 750_000),
    ..Job::PLAIN
};

pub(super) const DIAL: Job = Job {
    id: "try_dial",
    wave: gates::W_LOCKS,
    name: ("금고 다이얼 돌려 보기", "Try the dial"),
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        only(safe_target(world, worker, target).is_some() && !world.cracks_safes())
    },
    plan: |world, order| {
        if world.is_riding() {
            return Err(riding_refusal());
        }
        safe_target(world, order.worker, &order.target)
            .filter(|&at| world.work_square(at).is_ok())
            .ok_or_else(blocked_refusal)?;
        Ok(Plan {
            moves: 1000,
            note: Some(Words::new("운에 맡김", "pure luck")),
        })
    },
    ready: |world, work| {
        safe_target(world, work.order.worker, &work.order.target)
            .filter(|&at| world.work_square(at).is_ok())
            .map(drop)
            .ok_or_else(blocked_refusal)
    },
    finish: |world, work| {
        let Some(at) = safe_target(world, work.order.worker, &work.order.target) else {
            return Ok(Finish::default());
        };
        let said = if work.rolls.below(27_000) == 0 {
            world.reshape(at, true, "f_safe_o")?;
            Words::new(
                "도구 없이 열 기술이 없어 다이얼을 무턱대고 만지작거려보니... 열렸습니다!",
                "Lacking the skill to crack this without tools, you mess with the dial for a little bit… and it opens!",
            )
        } else {
            Words::new(
                "도구 없이 열 기술이 없어 다이얼을 무턱대고 만지작거립니다.",
                "Lacking the skill to crack this without tools, you mess with the dial for a little bit.",
            )
        };
        Ok(Finish {
            said: vec![said],
            ..Finish::default()
        })
    },
    check: |_, work| check_work(work, 1000, 1000),
    ..Job::PLAIN
};
