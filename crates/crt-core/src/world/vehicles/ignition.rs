//! Engine start time, cold start, starter battery draw, lock state and
//! generated vehicle locks (BN `vehicle_use.cpp:1015-1183`, `vehicle.cpp:652-771`).

pub(super) mod starter;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use starter::{fahrenheit, Faults, Starter};

use super::{
    noise::Backfire,
    systems::{Case, System},
    PartDefinition, Vehicle, VehicleAction, VehicleCatalog, VehiclePart, VehicleReport, World,
};
use crate::{
    fingerprint::Fingerprint,
    random::Random,
    world::{
        disturbed::{Disturbed, WorkSpan},
        gates,
    },
    MOVES_PER_TURN,
};

const KIND_START: u8 = 1;
pub(super) const KIND_SMASH: u8 = 2;
pub(super) const KIND_ALARM: u8 = 3;
const KIND_LOCK: u8 = 4;

const DICE_SALT: u64 = 0x7665_685f_6967_6e69;
/// Mild default (°F) when no environment/weather rules are active.
const MILD_FAHRENHEIT: i32 = 20;
const MIN_START_MOVES: u32 = MOVES_PER_TURN;

pub(super) const IGNITION: System = System {
    name: "ignition",
    wave: gates::VEH_IGNITION,
    reads: &[
        "flags",
        "noise_factor",
        "backfire_threshold",
        "backfire_freq",
    ],
    check: Some(check),
    pass: super::security::ring,
    dark: super::security::silence,
    ..System::NONE
};

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Saved state of lock, alarm and roll counter for one vehicle.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ignition {
    /// No key and not hotwired yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alarm: bool,
    /// Starts and disarm attempts so far. Each has dice of its own.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tries: u32,
}

/// Outcome of attempting to start the engines.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    Started,
    Partly,
    NoPower,
    Grinding,
    Fault,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct IgnitionReport {
    pub result: Start,
    pub drawn_j: u64,
    pub backfire: bool,
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let Some(ig) = &case.vehicle.systems.ignition else {
        return Ok(());
    };
    ensure!(*ig != Ignition::default(), "empty ignition state");
    ensure!(
        case.vehicle.folded_item.is_none() || (!ig.locked && !ig.alarm),
        "folded vehicle cannot be locked or ringing"
    );
    Ok(())
}

/// Populated from `PartSystems::faults` under `gates::ITEMS_ENGINE_FAULTS`.
fn faults(part: &VehiclePart) -> Faults {
    super::faults::ignition_faults(part)
}

pub(super) fn ignition_dice(seed: u64, kind: u8, id: u32, n: u64) -> Random {
    let mut hash = Fingerprint::new();
    hash.record(&(seed, DICE_SALT, kind, id, n))
        .expect("dice identity");
    Random(hash.finish())
}

/// BN `needsHotwire`: unbroken controls, no prototype flag against locking,
/// and no muscle-, animal- or wind-powered engine.
pub(super) fn lockable(v: &Vehicle, data: &VehicleCatalog) -> bool {
    if !v.working(data).any(|(_, d)| d.flags.contains("CONTROLS")) {
        return false;
    }
    if let Some(proto) = data.prototypes().get(&v.prototype) {
        if let Ok(Some(flags)) = proto.extra.get::<Vec<String>>("flags") {
            if flags.iter().any(|f| f == "VEHICLE_NO_HOTWIRE") {
                return false;
            }
        }
    }
    const FREE: [&str; 4] = ["MUSCLE_LEGS", "MUSCLE_ARMS", "ANIMAL_CTRL", "WIND_POWERED"];
    !v.parts.iter().any(|p| {
        FREE.iter()
            .any(|f| data.parts()[&p.part].flags.contains(*f))
    })
}

fn engine_fuelled(
    v: &Vehicle,
    def: &PartDefinition,
    data: &VehicleCatalog,
    wind: bool,
    animal: bool,
) -> bool {
    def.fuels.iter().any(|fuel| match fuel.as_str() {
        "muscle" => true,
        "wind" => wind,
        "animal" => animal && v.has_harnessed_animal(data),
        "battery" => v.battery_j > 0,
        _ => v.fuel(fuel) > 0,
    })
}

impl Vehicle {
    pub fn locked(&self) -> bool {
        self.systems.ignition.as_ref().is_some_and(|i| i.locked)
    }

    pub fn alarm(&self) -> bool {
        self.systems.ignition.as_ref().is_some_and(|i| i.alarm)
    }

    pub(super) fn set_ignition(&mut self, change: impl FnOnce(&mut Ignition)) {
        let mut ig = self.systems.ignition.clone().unwrap_or_default();
        change(&mut ig);
        self.systems.ignition = (ig != Ignition::default()).then_some(ig);
    }
}

/// Hand-over for `b-vehicle-links` (BN import of `is_locked` and `is_alarm_on`).
#[allow(dead_code)]
pub(in crate::world) fn keep(v: &mut Vehicle, locked: bool, alarm: bool) {
    v.set_ignition(|ig| {
        ig.locked = locked;
        ig.alarm = alarm;
    });
}

impl World<'_> {
    pub(super) fn ignition_enabled(&self) -> bool {
        self.in_wave(gates::VEH_IGNITION)
    }

    pub(super) fn ignition_seed(&self) -> u64 {
        self.environment.as_ref().map_or(0, |e| e.seed)
    }

    fn ignition_temp_f(&self) -> i32 {
        self.local_temperature_c()
            .map_or(MILD_FAHRENHEIT, fahrenheit)
    }

    /// Apply a lock already rolled by `Condition` (vehicles from `place/notes.rs`).
    pub(super) fn apply_condition_lock(&mut self, id: u32, locked: bool) {
        if !self.ignition_enabled() || !locked {
            return;
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        if self.vehicle(id).is_some_and(|v| lockable(v, &data)) {
            self.vehicle_mut(id).set_ignition(|ig| ig.locked = true);
        }
    }

    /// Roll locks and broken alarms for vehicles created by ordinary, convoy,
    /// camp or ranch placements. Never touches the main placement RNG stream.
    pub(in crate::world) fn lock_vehicles(&mut self, made: &[(u32, i64)], seed: u64) {
        if !self.ignition_enabled() || made.is_empty() {
            return;
        }
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut broke_part = false;
        for &(id, status) in made {
            let mut rolls = ignition_dice(seed, KIND_LOCK, id, 0);
            let locked = match status {
                0 => true,
                -1 => rolls.below(100) < 67,
                1 => rolls.below(100) < 34,
                _ => false,
            };
            let break_alarm = status != 0 && rolls.below(3) != 0;
            let Some(v) = self.vehicle(id) else {
                continue;
            };
            let can_lock = locked && lockable(v, &data);
            let v = self.vehicle_mut(id);
            if break_alarm {
                for part in &mut v.parts {
                    if data.part_def(part).flags.contains("SECURITY") && part.hp != 0 {
                        part.hp = 0;
                        broke_part = true;
                    }
                }
            }
            if can_lock {
                v.set_ignition(|ig| ig.locked = true);
            }
        }
        if broke_part {
            self.refresh_vehicle_sight();
        }
    }

    /// Start every working engine on `id` after paying the longest start time.
    /// Failed starts still return `Ok` so time, battery drain and noises stick.
    /// `pauses`: a disturbance stops the starter.
    pub(super) fn ignite(&mut self, id: u32, pauses: bool) -> Result<VehicleReport> {
        // The controls can be on any deck. The switch is on the lowest one.
        let own = id;
        let base = self.lowest_deck(id).context("unknown vehicle")?.clone();
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        ensure!(!base.locked(), "no key: hotwire the vehicle first");
        if !self.can_start_engine(own) {
            let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
            let ready = self.boarded_vehicle().is_some_and(|v| {
                let lead = self.lead_deck(v);
                v.id == own
                    && !lead.locked()
                    && !lead.engine_on
                    && self.berth(v, &data) == Some(self.player)
            });
            ensure!(
                !(ready
                    && self.whole(&base).has_working_engine(&data, animal)
                    && self.drive_source(&base, &data, 2).is_none()),
                super::drive::DriveRefusal::OutOfFuel
            );
            bail!("engine unavailable");
        }
        self.ensure_nobody_stands_in(&base)?;
        let v = self.whole(&base).into_owned();
        let temp = self.ignition_temp_f();
        let mut moves = MIN_START_MOVES;
        let wind = self.in_wave(crate::world::gates::VEH_WIND_ENGINE);
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        for (part, def) in v.working(&data).filter(|(p, d)| {
            !p.systems.engine_off
                && d.flags.contains("ENGINE")
                && (d.power > 0 || animal && d.fuels.iter().any(|f| f == "animal"))
        }) {
            let fuelled = engine_fuelled(&v, def, &data, wind, animal);
            let starter = Starter::of(part, def, fuelled, faults(part))?;
            moves = moves.max(starter.moves(temp));
        }
        self.turn_starter(own, WorkSpan::new(self.elapsed_moves, moves), pauses)
    }

    /// Whether the survivor is at the wheel of a vehicle that can start.
    pub(in crate::world) fn can_start_engine(&self, id: u32) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        self.boarded_vehicle().is_some_and(|v| {
            let base = self.lead_deck(v);
            v.id == id
                && !base.locked()
                && !base.engine_on
                && self.berth(v, &fleet.data) == Some(self.player)
                && self.drive_source(base, &fleet.data, 2).is_some()
        })
    }

    /// [`VehicleAction::Start`] until something disturbs it, as BN's activity.
    /// [`World::take_disturbed`] then has what is left.
    pub fn start_engine(&mut self, id: u32) -> Result<VehicleReport> {
        let id = self.handled_deck(id, &VehicleAction::Start);
        let v = self.vehicle(id).context("unknown vehicle")?;
        let remote = self.ensure_in_hand(v, &VehicleAction::Start)?;
        if remote || !self.ignition_enabled() || !self.in_wave(gates::LOST_WORK_ASKS) {
            return self.vehicle_action(id, VehicleAction::Start);
        }
        self.ignite(id, true)
    }

    /// Go on with the starter at the moment when something disturbed it.
    pub fn start_on(&mut self, work: &Disturbed) -> Result<VehicleReport> {
        self.ensure_can_go_on(work)?;
        match *work {
            Disturbed::Engine { vehicle, span } => self.turn_starter(vehicle, span, true),
            _ => bail!("not a starter"),
        }
    }

    fn turn_starter(
        &mut self,
        own: u32,
        mut span: WorkSpan,
        pauses: bool,
    ) -> Result<VehicleReport> {
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        next.hold_blows();
        let done = if pauses {
            next.pass_span(&mut span, Self::advance_activity)?
        } else {
            next.advance_time(span.left())?;
            true
        };

        let elapsed = next.elapsed_moves - self.elapsed_moves;
        let still_at_wheel = next.hp > 0
            && !next.passed_out()
            && next
                .boarded_vehicle()
                .is_some_and(|v| v.id == own && next.berth(v, &data) == Some(next.player));
        if !still_at_wheel || !done {
            let report = VehicleReport {
                elapsed,
                broken: if pauses { next.release_blows() } else { vec![] },
                ignition: Some(IgnitionReport {
                    result: Start::Interrupted,
                    drawn_j: 0,
                    backfire: false,
                }),
                ..VehicleReport::default()
            };
            if pauses {
                next.pause_work(Disturbed::Engine { vehicle: own, span });
            }
            *self = next;
            return Ok(report);
        }

        let id = next.lowest_deck(own).context("unknown vehicle")?.id;
        let after_temp = next.ignition_temp_f();
        let now = next.elapsed_moves;
        let tries = next
            .vehicle(id)
            .expect("checked")
            .systems
            .ignition
            .as_ref()
            .map_or(0, |i| i.tries);
        let mut rolls = ignition_dice(next.ignition_seed(), KIND_START, id, u64::from(tries));

        let animal = next.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        let engine_parts: Vec<usize> = next
            .whole(next.vehicle(id).expect("checked"))
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let d = &data.parts()[&p.part];
                p.hp > 0
                    && !p.systems.engine_off
                    && d.flags.contains("ENGINE")
                    && (d.power > 0 || animal && d.fuels.iter().any(|f| f == "animal"))
            })
            .map(|(i, _)| i)
            .collect();

        let mut started_any = false;
        let mut fuelled_total = 0usize;
        let mut fuelled_started = 0usize;
        let mut last_fail = Start::Fault;
        let mut drawn_j = 0u64;
        let mut banged = false;

        let wind = self.in_wave(crate::world::gates::VEH_WIND_ENGINE);
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        for part_idx in engine_parts {
            let cur = next.vehicle(id).expect("checked");
            let cur = next.whole(cur).into_owned();
            let part = &cur.parts[part_idx];
            let def = &data.parts()[&part.part];
            let fuelled = engine_fuelled(&cur, def, &data, wind, animal);
            if !fuelled {
                last_fail = Start::Fault;
                continue;
            }
            fuelled_total += 1;
            let starter = Starter::of(part, def, true, faults(part))?;
            let noise_vol = def.extra.get::<u8>("noise_factor")?.unwrap_or(0).min(165);
            if let Some(vol) = starter.backfires(&mut rolls) {
                banged = true;
                if let Some(at) = next.mount_square(&cur, part.offset) {
                    next.backfire(at, vol, now);
                }
                next.vehicle_mut(id).systems.noise =
                    Some(Backfire::new(now / u64::from(MOVES_PER_TURN)));
            }
            if starter.faults.immobiliser {
                next.sound_mount_at(&cur, part.offset, 60, now);
                last_fail = Start::Fault;
                continue;
            }
            if starter.epower_w < 0 {
                if starter.faults.starter {
                    next.sound_mount_at(&cur, part.offset, noise_vol, now);
                    last_fail = Start::Fault;
                    continue;
                }
                let draw = starter.draw(after_temp);
                let rest = next.draw_vehicle_power(id, draw);
                drawn_j = drawn_j.saturating_add(draw - rest);
                if rest > 0 {
                    next.sound_mount_at(&cur, part.offset, noise_vol, now);
                    last_fail = Start::NoPower;
                    continue;
                }
            }
            if starter.faults.pump {
                next.sound_mount_at(&cur, part.offset, noise_vol, now);
                last_fail = Start::Fault;
                continue;
            }
            if starter.grinds(&mut rolls) {
                next.sound_mount_at(&cur, part.offset, noise_vol, now);
                last_fail = Start::Grinding;
                continue;
            }
            next.sound_mount_at(&cur, part.offset, noise_vol, now);
            started_any = true;
            fuelled_started += 1;
        }

        let result = if started_any && fuelled_started == fuelled_total {
            Start::Started
        } else if started_any {
            Start::Partly
        } else {
            last_fail
        };
        let v = next.vehicle_mut(id);
        v.engine_on = started_any;
        v.set_ignition(|ig| ig.tries = ig.tries.saturating_add(1));
        next.reconcile_vehicle_power();
        next.refresh_vehicle_sight();
        let broken = next.release_blows();
        let report = VehicleReport {
            elapsed,
            broken,
            ignition: Some(IgnitionReport {
                result,
                drawn_j,
                backfire: banged,
            }),
            ..VehicleReport::default()
        };
        *self = next;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Direction::East, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    fn test_world() -> World<'static> {
        let items = Box::leak(Box::new(
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
                    {"type":"GENERIC","id":"plate","name":"plate","volume":"1 L","weight":"1 kg"},
                    {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"1 kg"},
                    {"type":"BATTERY","id":"pack","name":"pack","volume":"1 L","weight":"1 kg","max_capacity":100}
                ])
                .to_string(),
            )
            .unwrap(),
        ));
        let data = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
                    "durability":100,"flags":["MOUNTABLE"]},
                {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":100,"flags":["WHEEL","STEERABLE"]},
                {"type":"vehicle_part","id":"desk","item":"plate","symbol":"#","durability":100,
                    "flags":["SEAT","BOARDABLE","CONTROLS"]},
                {"type":"vehicle_part","id":"siren","item":"plate","symbol":"!","durability":35,
                    "epower":-10,"flags":["SECURITY"]},
                {"type":"vehicle_part","id":"cell","item":"pack","symbol":"O","durability":100,"flags":[]},
                {"type":"vehicle_part","id":"pedal","item":"plate","symbol":"*","durability":100,
                    "power":150,"energy_consumption":0,"fuel_type":"muscle",
                    "flags":["ENGINE","MUSCLE_LEGS","E_STARTS_INSTANTLY"]},
                {"type":"vehicle_part","id":"sail_test","item":"plate","symbol":"M","durability":150,
                    "power":4000,"energy_consumption":0,"fuel_type":"wind",
                    "flags":["ENGINE","CONTROLS","WIND_POWERED","E_STARTS_INSTANTLY"]},
                {"type":"vehicle_part","id":"motor_test","item":"plate","symbol":"E","durability":100,
                    "power":50000,"energy_consumption":400,"fuel_type":"battery",
                    "flags":["ENGINE","E_STARTS_INSTANTLY"]},
                {"type":"vehicle","id":"car","name":"car","parts":[
                    {"x":0,"y":0,"parts":["frame","desk","siren","cell","wheel"]},
                    {"x":1,"y":0,"parts":["frame","wheel"]}]},
                {"type":"vehicle","id":"ev_test","name":"ev","parts":[
                    {"x":0,"y":0,"parts":["frame","desk","motor_test","cell","wheel"]},
                    {"x":1,"y":0,"parts":["frame","wheel"]}]},
                {"type":"vehicle","id":"bike","name":"bike","parts":[
                    {"x":0,"y":0,"parts":["frame","desk","pedal","wheel"]},
                    {"x":1,"y":0,"parts":["frame","wheel"]}]},
                {"type":"vehicle","id":"cart","name":"cart","parts":[
                    {"x":0,"y":0,"parts":["frame","wheel"]}]},
                {"type":"vehicle","id":"sloop","name":"sloop","parts":[
                    {"x":0,"y":0,"parts":["frame","desk","sail_test","wheel"]},
                    {"x":1,"y":0,"parts":["frame","wheel"]}]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": vec![".".repeat(12); 12], "fill_ter": "t_road"}))
                .unwrap();
        let mut w = World::new(spec.build(items).unwrap(), Point { x: 4, y: 4 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(items)).unwrap();
        w.enable_vehicles(&data, crate::Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w
    }

    /// Generation locks follow BN status odds (0 always, -1 ~67%, 1 ~34%, 50
    /// none), break alarms 2/3 of the time except status 0, and never lock
    /// bicycles or trailers without controls.
    #[test]
    fn generation_locks_follow_status_odds() {
        let (mut s0, mut sm1, mut s1, mut s50, mut broken_m1, mut broken_0) = (0, 0, 0, 0, 0, 0);
        for seed in 0..600u64 {
            let mut w = test_world();
            let a = w
                .spawn_vehicle("car", Point { x: 1, y: 1 }, East, 50)
                .unwrap();
            let b = w
                .spawn_vehicle("car", Point { x: 1, y: 4 }, East, 50)
                .unwrap();
            let c = w
                .spawn_vehicle("car", Point { x: 1, y: 7 }, East, 50)
                .unwrap();
            let d = w
                .spawn_vehicle("car", Point { x: 1, y: 10 }, East, 50)
                .unwrap();
            let bike = w
                .spawn_vehicle("bike", Point { x: 8, y: 1 }, East, 0)
                .unwrap();
            let cart = w
                .spawn_vehicle("cart", Point { x: 8, y: 4 }, East, 0)
                .unwrap();
            w.lock_vehicles(
                &[(a, 0), (b, -1), (c, 1), (d, 50), (bike, 0), (cart, 0)],
                seed,
            );
            s0 += usize::from(w.vehicle(a).unwrap().locked());
            sm1 += usize::from(w.vehicle(b).unwrap().locked());
            s1 += usize::from(w.vehicle(c).unwrap().locked());
            s50 += usize::from(w.vehicle(d).unwrap().locked());
            broken_0 += usize::from(
                w.vehicle(a)
                    .unwrap()
                    .parts
                    .iter()
                    .any(|p| p.part == "siren" && p.hp == 0),
            );
            broken_m1 += usize::from(
                w.vehicle(b)
                    .unwrap()
                    .parts
                    .iter()
                    .any(|p| p.part == "siren" && p.hp == 0),
            );
            assert!(!w.vehicle(bike).unwrap().locked());
            assert!(!w.vehicle(cart).unwrap().locked());
        }
        assert_eq!(s0, 600);
        assert_eq!(s50, 0);
        assert_eq!(broken_0, 0);
        assert!((340..=460).contains(&sm1), "{sm1}");
        assert!((150..=260).contains(&s1), "{s1}");
        assert!((340..=460).contains(&broken_m1), "{broken_m1}");
    }

    /// What: a `WIND_POWERED` sail engine starts without liquid fuel or
    /// battery, moves the craft, and stays valid across snapshot reload; waves
    /// before `VEH_WIND_ENGINE` reject it.
    /// Why: `sail` and `sail_large` specify `fuel_type: "wind"`, which
    /// `power.rs::source` and `ignition.rs::engine_fuelled` omitted (`#255`).
    /// How: board `sloop`, verify `start_engine` + `Drive` + reload on
    /// `Wave::CURRENT`, and confirm `0.232.0` cannot start it.
    #[test]
    fn wind_powered_sail_starts_and_moves_on_current_wave() {
        let mut w = test_world();
        let id = w
            .spawn_vehicle("sloop", Point { x: 4, y: 5 }, East, 0)
            .unwrap();
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        assert!(w.can_start_engine(id));
        w.start_engine(id).unwrap();
        assert!(w.vehicle(id).unwrap().engine_on);
        let drive = VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        };
        w.vehicle_action(id, drive).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
        let snap = w.snapshot().unwrap();
        let mut restored = test_world();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert!(restored.vehicle(id).unwrap().engine_on);
        assert_eq!(restored.vehicle(id).unwrap().speed, 1);

        let mut old = test_world();
        old.wave = Some(Wave::of_release("0.232.0").unwrap());
        let old_id = old
            .spawn_vehicle("sloop", Point { x: 4, y: 5 }, East, 0)
            .unwrap();
        old.vehicle_action(old_id, VehicleAction::Board).unwrap();
        assert!(!old.can_start_engine(old_id));
        assert!(old.start_engine(old_id).is_err());
    }

    /// What: starting a working combustion/electric engine with zero fuel or
    /// charge returns `DriveRefusal::OutOfFuel` instead of generic
    /// `"engine unavailable"` (`#460`).
    /// Why: players got a silent `refused/not_now` on `$ -> e` after draining
    /// a gas tank on the highway.
    /// How: spawn `car` in `test_world()` with `fuel_pct = 0`, board, and call
    /// `start_engine`, asserting `DriveRefusal::OutOfFuel`.
    #[test]
    fn empty_working_engine_returns_out_of_fuel() {
        let mut w = test_world();
        let id = w
            .spawn_vehicle("ev_test", Point { x: 4, y: 5 }, East, 0)
            .unwrap();
        w.vehicle_mut(id).battery_j = 0;
        w.vehicle_action(id, VehicleAction::Board).unwrap();
        let err = w.start_engine(id).expect_err("empty engine must refuse");
        assert_eq!(
            err.downcast_ref::<super::super::DriveRefusal>(),
            Some(&super::super::DriveRefusal::OutOfFuel),
            "unexpected error: {err:#}"
        );
    }

    /// What: under `VEH_FUEL_LOAD_SCALING`, cruising at speed `1` scales fuel
    /// demand to `25%` (`acoustics::load(1, 1)` = `250`), while pre-gate waves
    /// keep `1000` (`100%`) peak demand (`#460`).
    /// Why: billing peak `energy_consumption` on every slow road tile drained
    /// 28.4 L in 1.4 km at 12 km/h.
    /// How: compare `drive_load(1, 1)` vs `(0, 1)` and `source_with_load` on
    /// `Wave::CURRENT` vs `VEH_FUEL_LOAD_SCALING - 1`.
    #[test]
    fn fuel_load_scaling_reduces_slow_cruise_demand_and_respects_gate() {
        let mut w = test_world();
        let id = w
            .spawn_vehicle("ev_test", Point { x: 4, y: 5 }, East, 100)
            .unwrap();
        let ev = w.vehicle(id).unwrap();
        assert_eq!(w.drive_load(ev, 0, 1), 1000);
        assert_eq!(w.drive_load(ev, 1, 1), 250);
        assert_eq!(w.drive_load(ev, 2, 2), 500);
        assert_eq!(w.drive_load(ev, 3, 3), 750);
        assert_eq!(w.drive_load(ev, 4, 4), 1000);

        let data = w.fleet.as_ref().unwrap().data.clone();
        w.vehicle_mut(id).battery_j = 1_000;
        let full = w
            .vehicle(id)
            .unwrap()
            .source_with_load(&data, 2, true, true, 1000);
        let cruise = w
            .vehicle(id)
            .unwrap()
            .source_with_load(&data, 2, true, true, 250);
        let (
            Some(super::super::power::Source::Battery(full_j)),
            Some(super::super::power::Source::Battery(cruise_j)),
        ) = (full, cruise)
        else {
            panic!("expected battery source");
        };
        assert_eq!(full_j, 400);
        assert_eq!(cruise_j, 100);

        w.wave = Some(Wave::try_from(gates::VEH_FUEL_LOAD_SCALING - 1).unwrap());
        assert_eq!(w.drive_load(w.vehicle(id).unwrap(), 1, 1), 1000);
    }

    /// BN exempts electric motors from the reverse reduction. Drive the same
    /// 400 W EV backward once under old and new rules, then maintain speed.
    #[test]
    fn an_electric_motor_uses_full_reverse_thrust_only_in_new_games() {
        let old = Wave::try_from(gates::VEH_ELECTRIC_REVERSE - 1).unwrap();
        for (wave, skill, acceleration, cruise) in [
            (old, 0, 240, 100),
            (Wave::CURRENT, 0, 400, 100),
            (Wave::CURRENT, 4, 360, 90),
        ] {
            let mut w = test_world();
            w.wave = Some(wave);
            let mut profile =
                crate::character::CharacterProfile::valley(Survivor::new(w.map.catalog()), 0);
            profile.skills.insert("driving".into(), skill);
            w.enable_training(&profile).unwrap();
            let id = w
                .spawn_vehicle("ev_test", Point { x: 4, y: 5 }, East, 100)
                .unwrap();
            w.vehicle_mut(id).battery_j = 10_000;
            w.vehicle_action(id, VehicleAction::Board).unwrap();
            w.vehicle_action(id, VehicleAction::Start).unwrap();
            for (throttle, cost) in [(-1, acceleration), (0, cruise)] {
                let before = w.vehicle(id).unwrap().battery_j;
                let report = w
                    .vehicle_action(id, VehicleAction::Drive { steer: 0, throttle })
                    .unwrap();
                assert_eq!(report.moved, 1);
                let ev = w.vehicle(id).unwrap();
                assert_eq!(ev.speed, -1);
                assert_eq!(before - ev.battery_j, cost, "{wave:?}, throttle {throttle}");
            }
        }
    }

    /// What: driving diagonally into a native BN zone border returns
    /// `DriveRefusal::AlignCardinalBorder` instead of a generic error (`#455`).
    /// Why: `native_vehicle_crossing` returns `None` for diagonal directions,
    /// which stalled vehicles with `지금은 할 수 없습니다.`.
    /// How: call `transfer_vehicle` with `Route::Native(None)` and
    /// `Direction::SouthWest` and verify the typed refusal.
    #[test]
    fn diagonal_native_border_crossing_requests_cardinal_alignment() {
        let mut w = test_world();
        let id = w
            .spawn_vehicle("ev_test", Point { x: 4, y: 5 }, East, 100)
            .unwrap();
        let mut v = w.vehicle(id).unwrap().clone();
        let data = w.fleet.as_ref().unwrap().data.clone();
        let mut cost = 0u16;
        let mut report = VehicleReport::default();
        let err = w
            .transfer_vehicle(
                &mut v,
                &data,
                crate::Direction::SouthWest,
                super::super::travel::Route::Native(None),
                &mut cost,
                &mut report,
            )
            .expect_err("diagonal native border crossing must refuse");
        assert_eq!(
            err.downcast_ref::<super::super::DriveRefusal>(),
            Some(&super::super::DriveRefusal::AlignCardinalBorder),
            "unexpected error: {err:#}"
        );
    }
}
