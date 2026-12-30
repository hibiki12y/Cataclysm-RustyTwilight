//! Hotwiring job, car alarm ringing and smashing the security system, from
//! BN `vehicle_use.cpp:464-551, 1611` and `activity_handlers.cpp:1841-1870`.

mod odds;

use anyhow::{ensure, Context, Result};
use odds::{call, hotwire, smash, Call, Wire};
use serde_json::{json, Value};

use super::{
    damage::Blow,
    ignition::{ignition_dice, KIND_ALARM, KIND_SMASH},
    Vehicle, VehicleCatalog, World,
};
use crate::{
    world::{
        gates,
        work::{
            Choice, Finish, Interruption, Job, Order, Pace, Plan, Target, Tool, Words, Work, Worker,
        },
    },
    DamageType, MOVES_PER_TURN,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MAX_SKILL: u8 = 10;

/// Status of a vehicle's lock and car alarm.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Security {
    pub locked: bool,
    pub ringing: bool,
    /// Own battery > 0 kJ and an unbroken `SECURITY` part.
    pub works: bool,
    /// Unlocked, ringing, and controls + device share a mount.
    pub disarm: bool,
    /// Unbroken `SECURITY` part exists (even with an empty battery).
    pub has_device: bool,
    /// Controls on the same mount as the device have HP below max.
    pub controls_damaged: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hit {
    Missed,
    Damaged,
    Broken,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Disarm {
    pub stopped: bool,
    pub controls: Hit,
    pub device: Hit,
}

pub(in crate::world) const HOTWIRE: Job = Job {
    id: "hotwire",
    wave: gates::VEH_IGNITION,
    name: ("점화선 직결", "Hotwire the vehicle"),
    activities: &[],
    tools: &[Tool::Quality("SCREW", 1)],
    interruption: Interruption::Resume,
    choices,
    plan,
    start,
    ready,
    pace,
    finish,
    check,
    ..Job::PLAIN
};

/// First unbroken `SECURITY` part in part order, and an unbroken `CONTROLS`
/// part on the same mount if present.
pub(super) fn controls_and_security(
    v: &Vehicle,
    data: &VehicleCatalog,
) -> Option<(usize, Option<usize>)> {
    let device = v
        .parts
        .iter()
        .position(|p| p.hp > 0 && data.parts()[&p.part].flags.contains("SECURITY"))?;
    let offset = v.parts[device].offset;
    let controls = v.parts.iter().position(|p| {
        p.hp > 0 && p.offset == offset && data.parts()[&p.part].flags.contains("CONTROLS")
    });
    Some((device, controls))
}

/// BN `has_security_working`: own battery > 0 kJ (never the network) and an
/// unbroken `SECURITY` part. Controls are not needed.
pub(super) fn alarm_works(v: &Vehicle, data: &VehicleCatalog) -> bool {
    v.charge() > 0 && controls_and_security(v, data).is_some()
}

/// Called by `System::pass` once per action for each unfolded vehicle.
pub(super) fn ring(world: &mut World<'_>, id: u32, start: u64) {
    let Some(v) = world.vehicle(id) else {
        return;
    };
    if !v.alarm() || !world.is_heard(v) {
        return;
    }
    let data = world.fleet.as_ref().expect("enabled").data.clone();
    let works = alarm_works(&world.whole(v), &data);
    let origin = v.origin;
    let seed = world.ignition_seed();
    let first = start / SECOND + 1;
    let last = world.elapsed_moves / SECOND;
    let mut stop = false;
    for second in first..=last {
        let mut rolls = ignition_dice(seed, KIND_ALARM, id, second);
        match call(works, &mut rolls) {
            None => {
                stop = true;
                break;
            }
            Some(Call::None) => {}
            Some(Call::Sound(volume)) => {
                if world.map.at(origin).is_some() {
                    world.noise(origin, volume, second * SECOND);
                }
            }
            Some(Call::Last(volume)) => {
                if world.map.at(origin).is_some() {
                    world.noise(origin, volume, second * SECOND);
                }
                stop = true;
                break;
            }
        }
    }
    if stop {
        world.vehicle_mut(id).set_ignition(|ig| ig.alarm = false);
    }
}

/// Called by `System::dark` when another consumer empties the battery.
pub(super) fn silence(v: &mut Vehicle) {
    if v.alarm() {
        v.set_ignition(|ig| ig.alarm = false);
    }
}

fn locked_at(world: &World<'_>, at: crate::Point) -> Option<(u32, VehicleCatalog)> {
    let fleet = world.fleet.as_ref()?;
    let v = world.vehicle_at(at).filter(|v| {
        v.zone == world.active_zone()
            && v.folded_item.is_none()
            && world.lowest_deck(v.id).is_some_and(Vehicle::locked)
    })?;
    let has_controls = v.parts.iter().any(|p| {
        v.position(p.offset) == Some(at) && fleet.data.parts()[&p.part].flags.contains("CONTROLS")
    });
    has_controls.then(|| (v.base(), fleet.data.clone()))
}

fn choices(world: &World<'_>, worker: Worker, target: &Target) -> Vec<Choice> {
    if worker != Worker::Survivor {
        return Vec::new();
    }
    let Target::Square(at) = *target else {
        return Vec::new();
    };
    if locked_at(world, at).is_some() {
        vec![Choice::default()]
    } else {
        Vec::new()
    }
}

fn no_vehicle() -> Words {
    Words::new(
        "직결할 차량이 없습니다.",
        "There is no vehicle to hotwire here.",
    )
}

fn plan(world: &World<'_>, order: &Order) -> Result<Plan, Words> {
    let Target::Square(at) = order.target else {
        return Err(no_vehicle());
    };
    let (id, data) = locked_at(world, at).ok_or_else(no_vehicle)?;
    let v = world.vehicle(id).expect("checked");
    if v.speed != 0 {
        return Err(Words::new("먼저 제동하세요.", "Brake first."));
    }
    let skill = world.skill("mechanics").min(MAX_SKILL);
    if skill == 0 && !v.alarm() && !alarm_works(&world.whole(v), &data) {
        return Err(Words::new(
            "직결하려면 기계 기술이 필요합니다.",
            "You need some mechanics skill to hotwire this.",
        ));
    }
    let moves = 6000 / u32::from(skill.max(1)) * MOVES_PER_TURN;
    Ok(Plan {
        moves,
        ..Plan::default()
    })
}

fn start(world: &mut World<'_>, work: &mut Work) -> Result<()> {
    let Target::Square(at) = work.order.target else {
        anyhow::bail!("no vehicle to hotwire");
    };
    let (id, _) = locked_at(world, at).context("no vehicle to hotwire")?;
    let skill = world.skill("mechanics").min(MAX_SKILL);
    work.notes = json!({"vehicle": id, "skill": skill});
    Ok(())
}

fn read_notes(work: &Work) -> Result<(u32, u8)> {
    let map = work.notes.as_object().context("invalid hotwire notes")?;
    ensure!(map.len() == 2, "invalid hotwire notes");
    let id = map
        .get("vehicle")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .context("invalid hotwire vehicle")?;
    let skill = map
        .get("skill")
        .and_then(Value::as_u64)
        .and_then(|n| u8::try_from(n).ok())
        .filter(|&s| s <= MAX_SKILL)
        .context("invalid hotwire skill")?;
    Ok((id, skill))
}

fn check(world: &World<'_>, work: &Work) -> Result<()> {
    let (id, _) = read_notes(work)?;
    ensure!(world.vehicle(id).is_some(), "unknown hotwire vehicle");
    Ok(())
}

fn ready(world: &World<'_>, work: &Work) -> Result<(), Words> {
    let Target::Square(at) = work.order.target else {
        return Err(no_vehicle());
    };
    let Ok((saved_id, _)) = read_notes(work) else {
        return Err(no_vehicle());
    };
    let (id, _) = locked_at(world, at).ok_or_else(no_vehicle)?;
    if id != saved_id {
        return Err(no_vehicle());
    }
    if world.vehicle(id).is_some_and(|v| v.speed != 0) {
        return Err(Words::new("먼저 제동하세요.", "Brake first."));
    }
    Ok(())
}

fn pace(world: &World<'_>, work: &Work) -> Pace {
    world.activity_pace("ACT_HOTWIRE_CAR", work.order.worker)
}

fn finish(world: &mut World<'_>, work: &mut Work) -> Result<Finish> {
    let (id, skill) = read_notes(work)?;
    let data = world
        .fleet
        .as_ref()
        .context("vehicles disabled")?
        .data
        .clone();
    let v = world.vehicle(id).context("unknown hotwire vehicle")?;
    let was_ringing = v.alarm();
    let works = alarm_works(&world.whole(v), &data);
    let mut said = Vec::new();
    let (unlocked, alarm) = match hotwire(skill, was_ringing, &mut work.rolls) {
        Wire::Clean => {
            said.push(Words::new(
                "이 전선을 합선시키면 엔진에 시동이 걸릴 것입니다.",
                "This wire will start the engine.",
            ));
            (true, was_ringing)
        }
        Wire::Rough => {
            said.push(Words::new(
                "이 전선을 합선시키면 엔진에 시동이 걸릴 것 같습니다.",
                "This wire will probably start the engine.",
            ));
            (true, works)
        }
        Wire::Last => {
            said.push(Words::new(
                "소거법으로 이야기하자면, 이 전선을 합선시키면 엔진에 시동이 걸릴 것입니다.",
                "By process of elimination, this wire will start the engine.",
            ));
            (true, was_ringing)
        }
        Wire::Wrong => {
            said.push(Words::new(
                "시동이 걸리는건 항상 빨간 전선이더라. 안 그래?",
                "The red wire always starts the engine, doesn't it?",
            ));
            (false, works)
        }
    };
    if !was_ringing && alarm {
        said.push(Words::new(
            "도난 경보가 울립니다!",
            "The car alarm goes off!",
        ));
    }
    world.vehicle_mut(id).set_ignition(|ig| {
        if unlocked {
            ig.locked = false;
        }
        ig.alarm = alarm;
    });
    Ok(Finish {
        said,
        ..Finish::default()
    })
}

impl World<'_> {
    pub fn vehicle_security(&self, id: u32) -> Option<Security> {
        if !self.ignition_enabled() {
            return None;
        }
        let v = &*self.whole(self.vehicle(id)?);
        let data = &self.fleet.as_ref()?.data;
        let pair = controls_and_security(v, data);
        let works = v.charge() > 0 && pair.is_some();
        let controls_damaged = pair
            .and_then(|(_, c)| c)
            .is_some_and(|i| v.parts[i].hp < data.parts()[&v.parts[i].part].durability);
        Some(Security {
            locked: v.locked(),
            ringing: v.alarm(),
            works,
            disarm: !v.locked() && v.alarm() && pair.is_some_and(|(_, c)| c.is_some()),
            has_device: pair.is_some(),
            controls_damaged,
        })
    }

    /// Sets off a working alarm without requiring the vehicle to be locked,
    /// for a loud lock pick. BN never rings it for mere damage.
    pub(in crate::world) fn set_off_alarm(&mut self, id: u32) -> bool {
        if !self.ignition_enabled() {
            return false;
        }
        let Some(data) = self.fleet.as_ref().map(|f| f.data.clone()) else {
            return false;
        };
        let Some(v) = self.lowest_deck(id) else {
            return false;
        };
        if v.alarm() || !alarm_works(&self.whole(v), &data) {
            return false;
        }
        let id = v.id;
        self.vehicle_mut(id).set_ignition(|ig| ig.alarm = true);
        true
    }

    /// The lowest deck, which has the lock and the alarm.
    fn ensure_security_access(&self, id: u32) -> Result<Vehicle> {
        ensure!(self.ignition_enabled(), "vehicle security disabled");
        let v = self.lowest_deck(id).context("unknown vehicle")?.clone();
        ensure!(
            self.hp > 0
                && !self.grabbed()
                && self.nearby(self.deck_here(&v))
                && (self.boarded_vehicle().is_none() || self.is_aboard(id)),
            "vehicle out of reach"
        );
        ensure!(v.speed == 0, "brake first");
        Ok(v)
    }

    /// Trigger the working alarm on a locked vehicle. Costs no time.
    pub fn trigger_alarm(&mut self, id: u32) -> Result<()> {
        let v = self.ensure_security_access(id)?;
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        ensure!(v.locked() && !v.alarm(), "cannot trigger alarm now");
        ensure!(alarm_works(&self.whole(&v), &data), "alarm does not work");
        self.vehicle_mut(v.id).set_ignition(|ig| ig.alarm = true);
        Ok(())
    }

    /// BN `smash_security_system`: one roll for controls, device and silencing.
    /// Costs no time and uses `DamageType::True` so mount armor cannot absorb it.
    pub fn disarm_alarm(&mut self, id: u32) -> Result<Disarm> {
        let lead = self.ensure_security_access(id)?;
        let id = lead.id;
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        ensure!(!lead.locked() && lead.alarm(), "cannot disarm alarm now");
        // The device can be on another deck than the lock.
        let mut v = self
            .decks(id)
            .find(|deck| matches!(controls_and_security(deck, &data), Some((_, Some(_)))))
            .unwrap_or(&lead)
            .clone();
        let (device_idx, Some(controls_idx)) =
            controls_and_security(&v, &data).context("no working security system")?
        else {
            anyhow::bail!("no working controls with the alarm");
        };
        let tries = lead.systems.ignition.as_ref().map_or(0, |i| i.tries);
        let mut rolls = ignition_dice(self.ignition_seed(), KIND_SMASH, id, u64::from(tries));
        let roll = 1 + rolls.below(100) as u8;
        let outcome = smash(self.skill("mechanics"), roll);

        let mut controls_hit = Hit::Missed;
        let mut device_hit = Hit::Missed;
        let mut stopped = false;

        if outcome.controls {
            let dmg = data.parts()[&v.parts[controls_idx].part].durability / 4;
            let before = v.parts[controls_idx].hp;
            self.strike_part(
                &mut v,
                &data,
                controls_idx,
                Blow::new(DamageType::True, dmg, 0),
            );
            let after = v.parts[controls_idx].hp;
            controls_hit = if after == 0 {
                stopped = true;
                Hit::Broken
            } else if after < before {
                Hit::Damaged
            } else {
                Hit::Missed
            };
        }
        if outcome.device {
            let dmg = data.parts()[&v.parts[device_idx].part].durability / 5;
            let before = v.parts[device_idx].hp;
            self.strike_part(
                &mut v,
                &data,
                device_idx,
                Blow::new(DamageType::True, dmg, 0),
            );
            let after = v.parts[device_idx].hp;
            device_hit = if after == 0 {
                stopped = true;
                Hit::Broken
            } else if after < before {
                Hit::Damaged
            } else {
                Hit::Missed
            };
            if outcome.at_once {
                stopped = true;
            }
        }
        let deck = v.id;
        *self.vehicle_mut(deck) = v;
        self.vehicle_mut(id).set_ignition(|ig| {
            ig.tries = ig.tries.saturating_add(1);
            if stopped {
                ig.alarm = false;
            }
        });
        self.settle_broken_parts();
        self.refresh_vehicle_sight();
        Ok(Disarm {
            stopped,
            controls: controls_hit,
            device: device_hit,
        })
    }
}
