//! Vehicle door locks, remote `DOOR_MOTOR` control, initial open/lock state
//! on generated vehicles, and `NEEDS_WINDOW`/`DOOR_MOTOR` mount rules
//! (`veh-door-fittings`, BN `vehicle.cpp:812-838,909-926,1839-1852,1928-1938`,
//! `vehicle_use.cpp:181-254`, `map.cpp:4834-4850`).

use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

use super::super::{
    systems::{Case, System},
    PartDefinition, Vehicle, VehicleCatalog, VehicleWork, World,
};
use crate::{
    random::Random,
    world::{gates, worksite::locks as lock_rules, YOUR_FOLLOWERS},
    Point,
};

/// Battery energy consumed per door/curtain toggled via a `DOOR_MOTOR`.
pub const DOOR_MOTOR_COST_J: u64 = 100;

/// Salt for the dedicated door-fitting dice stream during vehicle generation.
pub(in crate::world) const DOOR_STREAM: u64 = 0x7665_685f_646f_6f72;

const PICK_SALT: u64 = 0x7665_685f_7069_636b;

pub(in crate::world) const LOCKS: System = System {
    name: "locked",
    wave: gates::VEH_DOOR_FITTINGS,
    check: Some(check_locks),
    ..System::NONE
};

fn check_locks(case: &Case<'_, '_>) -> Result<()> {
    for part in &case.vehicle.parts {
        if part.systems.is_locked() {
            let flags = &case.data.parts()[&part.part].flags;
            ensure!(
                flags.contains("OPENABLE"),
                "only an openable part can be locked"
            );
            ensure!(!part.systems.is_open(), "an open door cannot stay locked");
        }
    }
    Ok(())
}

/// Action requested from the driver seat for vehicles with `DOOR_MOTOR` parts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotorAction {
    Toggle(usize),
    OpenCurtains,
    OpenAll,
    CloseDoors,
    CloseAll,
}

/// Why a remote `DOOR_MOTOR` command could not complete.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotorRefusal {
    NotEnabled,
    NotDriver,
    BrokenMotor,
    NoPower,
    NoTarget,
    Occupied(Point),
}

/// One door or curtain controlled by a working `DOOR_MOTOR`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MotorDoor {
    pub part: usize,
    pub name: String,
    pub open: bool,
    pub curtain: bool,
    pub blocked: Option<Point>,
}

/// Result of running a `DOOR_MOTOR` command.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MotorReport {
    pub changed: Vec<usize>,
    pub blocked: Vec<(usize, Point)>,
    pub drained_j: u64,
}

/// Result of attempting to pick a locked vehicle door.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DoorPickReport {
    pub unlocked: bool,
    pub damaged: bool,
    pub broken: bool,
    pub moves: u32,
}

/// Whether the vehicle prototype forbids automatically locking doors.
pub(super) fn prototype_forbids_locks(v: &Vehicle, data: &VehicleCatalog) -> bool {
    data.prototypes()
        .get(&v.prototype)
        .and_then(|proto| proto.extra.get::<Vec<String>>("flags").ok().flatten())
        .is_some_and(|flags| flags.iter().any(|f| f == "VEHICLE_NO_LOCKS"))
}

/// BN `vehicle.cpp:816-818`: `OPENABLE && BOARDABLE && !CURTAIN && !VEHICLEPART_NO_LOCKS`.
pub(super) fn part_eligible_for_lock(def: &PartDefinition) -> bool {
    def.flags.contains("OPENABLE")
        && def.flags.contains("BOARDABLE")
        && !def.flags.contains("CURTAIN")
        && !def.flags.contains("VEHICLEPART_NO_LOCKS")
}

impl Vehicle {
    /// BN `is_owned_by(*you)`: true when owned by the player's faction.
    pub(super) fn is_player_owned(&self) -> bool {
        self.identity.as_ref().and_then(|id| id.owner.as_deref()) == Some(YOUR_FOLLOWERS)
    }

    /// BN `map.cpp:4840`: a locked door yields only to its owner while the
    /// vehicle itself is unlocked (has key / hotwired).
    pub(super) fn may_open_locked(&self) -> bool {
        self.is_player_owned() && !self.locked()
    }

    /// Whether a working `DOOR_MOTOR` sits on the same mount as `index`.
    fn has_motor_at(&self, data: &VehicleCatalog, offset: [i16; 2]) -> bool {
        self.working(data)
            .any(|(p, d)| p.offset == offset && d.flags.contains("DOOR_MOTOR"))
    }

    /// Apply initial door locks and the BN 1/4 open roll on a generated vehicle.
    /// Linked `MULTISQUARE` panels open together, and opening a door clears its lock.
    pub(in crate::world) fn init_door_fittings(
        &mut self,
        data: &VehicleCatalog,
        lock_doors: bool,
        rolls: &mut Random,
    ) {
        if lock_doors && !prototype_forbids_locks(self, data) {
            for i in 0..self.parts.len() {
                if self.available(i)
                    && !self.parts[i].systems.is_open()
                    && part_eligible_for_lock(&data.parts()[&self.parts[i].part])
                {
                    self.parts[i].systems.set_locked(true);
                }
            }
        }
        let len = self.parts.len();
        for i in 0..len {
            if self.available(i)
                && self.flag(data, i, "OPENABLE")
                && !self.parts[i].systems.is_open()
                && rolls.below(4) == 0
            {
                let leaves = self.leaves(data, i);
                for leaf in leaves {
                    self.parts[leaf].systems.set_open(true);
                    self.parts[leaf].systems.set_locked(false);
                }
            }
        }
    }
}

/// Check `NEEDS_WINDOW` and `DOOR_MOTOR` requirements when installing `def` at `offset`.
pub(in crate::world) fn fitting_support_reason(
    v: &Vehicle,
    data: &VehicleCatalog,
    def: &PartDefinition,
    offset: [i16; 2],
) -> Option<&'static str> {
    if def.flags.contains("NEEDS_WINDOW")
        && !v
            .working(data)
            .any(|(p, d)| p.offset == offset && d.flags.contains("WINDOW"))
    {
        return Some("window required");
    }
    if def.flags.contains("DOOR_MOTOR")
        && !v
            .working(data)
            .any(|(p, d)| p.offset == offset && d.flags.contains("OPENABLE"))
    {
        return Some("openable part required");
    }
    None
}

/// Check whether removing `remove_idx` would strand a working `NEEDS_WINDOW` or
/// `DOOR_MOTOR` part on the same mount.
pub(in crate::world) fn fitting_remove_reason(
    v: &Vehicle,
    data: &VehicleCatalog,
    remove_idx: usize,
) -> Option<&'static str> {
    let target = v.parts.get(remove_idx)?;
    let offset = target.offset;
    let def = &data.parts()[&target.part];
    if def.flags.contains("WINDOW") {
        let other_window = v.parts.iter().enumerate().any(|(i, p)| {
            i != remove_idx
                && p.offset == offset
                && p.hp > 0
                && data.parts()[&p.part].flags.contains("WINDOW")
        });
        let dependent = v.parts.iter().enumerate().any(|(i, p)| {
            i != remove_idx
                && p.offset == offset
                && p.hp > 0
                && data.parts()[&p.part].flags.contains("NEEDS_WINDOW")
        });
        if dependent && !other_window {
            return Some("remove attached window fitting first");
        }
    }
    if def.flags.contains("OPENABLE") {
        let other_openable = v.parts.iter().enumerate().any(|(i, p)| {
            i != remove_idx
                && p.offset == offset
                && p.hp > 0
                && data.parts()[&p.part].flags.contains("OPENABLE")
        });
        let dependent = v.parts.iter().enumerate().any(|(i, p)| {
            i != remove_idx
                && p.offset == offset
                && p.hp > 0
                && data.parts()[&p.part].flags.contains("DOOR_MOTOR")
        });
        if dependent && !other_openable {
            return Some("remove attached door motor first");
        }
    }
    None
}

impl World<'_> {
    pub fn door_fittings_enabled(&self) -> bool {
        self.in_wave(gates::VEH_DOOR_FITTINGS)
    }

    /// Whether the vehicle door at `at` is currently locked.
    pub fn vehicle_door_locked(&self, at: Point) -> bool {
        if !self.door_fittings_enabled() {
            return false;
        }
        let Some(v) = self.vehicle_at(at) else {
            return false;
        };
        let Some(offset) = v.mount_at(at) else {
            return false;
        };
        let data = self.parts_data();
        v.stack(data, offset)
            .into_iter()
            .any(|(i, d)| d.flags.contains("OPENABLE") && v.parts[i].systems.is_locked())
    }

    /// Preview why a `NEEDS_WINDOW` or `DOOR_MOTOR` install/remove cannot proceed.
    pub fn vehicle_work_preview_reason(&self, id: u32, work: &VehicleWork) -> Option<String> {
        if !self.door_fittings_enabled() {
            return None;
        }
        let v = self.vehicle(id)?;
        let data = self.parts_data();
        match work {
            VehicleWork::Install { part, offset } => {
                let def = data.parts().get(part)?;
                fitting_support_reason(v, data, def, *offset).map(str::to_owned)
            }
            VehicleWork::Remove(index) => fitting_remove_reason(v, data, *index).map(str::to_owned),
            VehicleWork::Repair(_) => None,
        }
    }

    /// All openable parts on `id` that share a mount with a working `DOOR_MOTOR`.
    pub fn vehicle_motor_doors(&self, id: u32) -> Vec<MotorDoor> {
        if !self.door_fittings_enabled() {
            return Vec::new();
        }
        let Some(v) = self.vehicle(id) else {
            return Vec::new();
        };
        let data = self.parts_data();
        let occupied = |p: Point| {
            p == self.player
                || self.npc_at(p).is_some()
                || self.zombies.iter().any(|z| z.position == p)
        };
        let mut out = Vec::new();
        for (i, part) in v.parts.iter().enumerate() {
            let def = &data.parts()[&part.part];
            if part.hp > 0 && def.flags.contains("OPENABLE") && v.has_motor_at(data, part.offset) {
                let blocked = if part.systems.is_open() {
                    v.leaves(data, i)
                        .into_iter()
                        .filter_map(|leaf| v.position(v.parts[leaf].offset))
                        .find(|&p| occupied(p))
                } else {
                    None
                };
                out.push(MotorDoor {
                    part: i,
                    name: part.part.clone(),
                    open: part.systems.is_open(),
                    curtain: def.flags.contains("CURTAIN"),
                    blocked,
                });
            }
        }
        out
    }

    /// Toggle one or more motor-driven doors/curtains from the driver seat.
    pub fn control_vehicle_doors(
        &mut self,
        id: u32,
        action: MotorAction,
    ) -> std::result::Result<MotorReport, MotorRefusal> {
        if !self.door_fittings_enabled() {
            return Err(MotorRefusal::NotEnabled);
        }
        let v = self.vehicle(id).ok_or(MotorRefusal::NoTarget)?.clone();
        let data = self.parts_data().clone();
        let is_driver = self.boarded_vehicle().is_some_and(|b| b.id == id)
            && self.berth(&v, &data) == Some(self.player);
        if !is_driver {
            return Err(MotorRefusal::NotDriver);
        }
        if !v
            .working(&data)
            .any(|(_, d)| d.flags.contains("DOOR_MOTOR"))
        {
            return Err(MotorRefusal::BrokenMotor);
        }
        let occupied = |p: Point| {
            p == self.player
                || self.npc_at(p).is_some()
                || self.zombies.iter().any(|z| z.position == p)
        };
        let targets: Vec<(usize, bool)> = match action {
            MotorAction::Toggle(part) => {
                let Some(p) = v.parts.get(part) else {
                    return Err(MotorRefusal::NoTarget);
                };
                if p.hp == 0 || !v.flag(&data, part, "OPENABLE") || !v.has_motor_at(&data, p.offset)
                {
                    return Err(MotorRefusal::NoTarget);
                }
                vec![(part, !p.systems.is_open())]
            }
            MotorAction::OpenCurtains => v
                .parts
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    p.hp > 0
                        && !p.systems.is_open()
                        && v.flag(&data, i, "OPENABLE")
                        && v.flag(&data, i, "CURTAIN")
                        && v.has_motor_at(&data, p.offset)
                })
                .map(|(i, _)| (i, true))
                .collect(),
            MotorAction::OpenAll => v
                .parts
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    p.hp > 0
                        && !p.systems.is_open()
                        && v.flag(&data, i, "OPENABLE")
                        && v.has_motor_at(&data, p.offset)
                })
                .map(|(i, _)| (i, true))
                .collect(),
            MotorAction::CloseDoors => v
                .parts
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    p.hp > 0
                        && p.systems.is_open()
                        && v.flag(&data, i, "OPENABLE")
                        && !v.flag(&data, i, "CURTAIN")
                        && v.has_motor_at(&data, p.offset)
                })
                .map(|(i, _)| (i, false))
                .collect(),
            MotorAction::CloseAll => v
                .parts
                .iter()
                .enumerate()
                .filter(|&(i, p)| {
                    p.hp > 0
                        && p.systems.is_open()
                        && v.flag(&data, i, "OPENABLE")
                        && v.has_motor_at(&data, p.offset)
                })
                .map(|(i, _)| (i, false))
                .collect(),
        };
        if targets.is_empty() {
            return Err(MotorRefusal::NoTarget);
        }

        let mut next = v;
        let mut report = MotorReport::default();
        let mut handled = BTreeSet::new();
        for (part, open) in targets {
            if handled.contains(&part) || next.parts[part].systems.is_open() == open {
                continue;
            }
            if !open {
                if let Some(p) = next
                    .leaves(&data, part)
                    .into_iter()
                    .filter_map(|leaf| next.position(next.parts[leaf].offset))
                    .find(|&p| occupied(p))
                {
                    if matches!(action, MotorAction::Toggle(_)) {
                        return Err(MotorRefusal::Occupied(p));
                    }
                    report.blocked.push((part, p));
                    continue;
                }
            }
            if next.battery_j < DOOR_MOTOR_COST_J {
                if report.changed.is_empty() {
                    return Err(MotorRefusal::NoPower);
                }
                break;
            }
            next.battery_j -= DOOR_MOTOR_COST_J;
            report.drained_j += DOOR_MOTOR_COST_J;
            let leaves = next.leaves(&data, part);
            for leaf in leaves {
                next.parts[leaf].systems.set_open(open);
                if open {
                    next.parts[leaf].systems.set_locked(false);
                }
                handled.insert(leaf);
            }
            report.changed.push(part);
        }
        if !report.changed.is_empty() {
            *self.vehicle_mut(id) = next;
            self.refresh_vehicle_sight();
            self.refresh_senses();
        }
        Ok(report)
    }

    /// Pick the locked vehicle door at `at` using `w-locks`'s time and odds.
    pub fn pick_vehicle_door(
        &mut self,
        at: Point,
        tool: Option<u64>,
        seed: u64,
    ) -> Result<DoorPickReport> {
        ensure!(self.door_fittings_enabled(), "door locks disabled");
        ensure!(
            self.player.x.abs_diff(at.x) <= 1 && self.player.y.abs_diff(at.y) <= 1,
            "door out of reach"
        );
        let id = self.vehicle_at(at).context("no vehicle here")?.id;
        let v = self.vehicle(id).expect("checked").clone();
        let data = self.parts_data().clone();
        let offset = v.mount_at(at).context("no vehicle part here")?;
        let locked_parts: Vec<usize> = v
            .stack(&data, offset)
            .into_iter()
            .filter_map(|(i, d)| {
                (d.flags.contains("OPENABLE") && v.parts[i].systems.is_locked()).then_some(i)
            })
            .collect();
        ensure!(!locked_parts.is_empty(), "door is not locked");

        let tool_id = tool.context("lockpick required")?;
        let item = self.instance(tool_id).context("lockpick missing")?;
        let def = self.item_definition(item.kind).context("invalid item")?;
        let recipes = self.map.catalog().recipe_catalog()?;
        let quality = recipes
            .quality(self.item_id(item.kind), "LOCKPICK")
            .context("item is not a lockpick")?;
        let perfect = def.flags.contains("PERFECT_LOCKPICK");
        let durable = def.flags.contains("DURABLE_LOCKPICK");
        let damage = self.pick_damage(tool_id);
        let max_damage = def.max_damage;
        let wears = self.map.catalog().pick_wears(self.item_id(item.kind));
        let dex = self.spell_survivor().map_or(8, |s| s.dexterity);
        let mech = self.skill("mechanics");
        let moves = if perfect {
            500
        } else {
            lock_rules::pick_moves(quality, dex, mech)
        };
        let roll = lock_rules::pick_roll(quality, dex, mech, damage);
        let mut rolls = Random(
            seed ^ PICK_SALT
                ^ ((u64::from(id)) << 32)
                ^ ((self.elapsed_moves).wrapping_mul(0x9e37_79b9_7f4a_7c15)),
        );
        let picked = lock_rules::pick(&mut rolls, roll, mech, perfect, durable);
        let mut broken = false;
        if picked.damaged && wears {
            if damage >= max_damage {
                broken = true;
                self.dismiss_item(tool_id);
            } else {
                self.wear_pick(tool_id);
            }
        }
        if picked.open {
            let mut next = v;
            for i in locked_parts {
                next.parts[i].systems.set_locked(false);
            }
            *self.vehicle_mut(id) = next;
        }
        // BN `lockpick_activity_actor::finish`: a noisy attempt sets off a
        // working alarm, whether or not the door opened.
        if picked.loud {
            self.set_off_alarm(id);
        }
        self.advance_time(moves.max(1))?;
        Ok(DoorPickReport {
            unlocked: picked.open,
            damaged: picked.damaged && wears,
            broken,
            moves,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::data as catalog,
        world::vehicles::{DoorRefusal, VehicleIdentity},
        Calendar, Direction, MapSpec, Survivor, Wave,
    };
    use serde_json::json;

    fn test_catalog() -> VehicleCatalog {
        let part = |id: &str, location: &str, flags: &[&str]| {
            json!({
                "type": "vehicle_part",
                "id": id,
                "item": "steel_chunk",
                "location": location,
                "symbol": "+",
                "durability": 100,
                "flags": flags
            })
        };
        let mount = |x: i16, y: i16, parts: &[&str]| json!({"x": x, "y": y, "parts": parts});
        let rows = json!([
            part("f", "structure", &["MOUNTABLE", "INITIAL_PART"]),
            part("seat", "center", &["SEAT", "BOARDABLE", "CONTROLS"]),
            part("door", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE"]),
            part("nolock", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE", "VEHICLEPART_NO_LOCKS"]),
            part("curtain", "on_roof", &["OPENABLE", "CURTAIN", "BOARDABLE"]),
            part("panel", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE", "MULTISQUARE"]),
            {
                "type": "vehicle",
                "id": "v_std",
                "name": "v_std",
                "parts": [
                    mount(0, 0, &["f", "seat"]),
                    mount(0, 1, &["f", "door"]),
                    mount(1, 0, &["f", "nolock"]),
                    mount(1, 1, &["f", "curtain"]),
                    mount(2, 0, &["f", "panel"]),
                    mount(2, 1, &["f", "panel"])
                ]
            },
            {
                "type": "vehicle",
                "id": "v_nolock",
                "name": "v_nolock",
                "flags": ["VEHICLE_NO_LOCKS"],
                "parts": [
                    mount(0, 0, &["f", "seat"]),
                    mount(0, 1, &["f", "door"])
                ]
            }
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    }

    /// Checks lock eligibility (`VEHICLE_NO_LOCKS`, `VEHICLEPART_NO_LOCKS`,
    /// `CURTAIN`), 1/4 initial open rate with linked `MULTISQUARE` panels
    /// disabling their locks, and owner+unlocked ignition opening a locked door.
    #[test]
    fn init_door_fittings_and_owner_unlock_rules() {
        let map = json!({"rows": vec![".".repeat(20); 20], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let here = Point { x: 10, y: 12 };
        let door_at = Point { x: 10, y: 11 };
        let cat = test_catalog();
        let mut w = World::new(spec.build(catalog()).unwrap(), here).unwrap();
        w.set_survivor(Survivor::new(catalog())).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(&cat, Calendar::default()).unwrap();

        let id = w
            .spawn_vehicle("v_std", Point { x: 10, y: 10 }, Direction::East, 50)
            .unwrap();
        let id_no = w
            .spawn_vehicle("v_nolock", Point { x: 4, y: 4 }, Direction::East, 50)
            .unwrap();

        // VEHICLE_NO_LOCKS never locks its door.
        let mut rolls = Random(0x1234_5678_9abc_def0);
        w.vehicle_mut(id_no)
            .init_door_fittings(&cat, true, &mut rolls);
        assert!(w
            .vehicle(id_no)
            .unwrap()
            .parts
            .iter()
            .all(|p| !p.systems.is_locked()));

        // Force a locked door on v_std and test owner + key rule directly.
        let door_idx = w
            .vehicle(id)
            .unwrap()
            .parts
            .iter()
            .position(|p| p.part == "door")
            .unwrap();
        w.vehicle_mut(id).parts[door_idx].systems.set_locked(true);
        assert_eq!(
            w.door_refusal(here, door_at, true),
            Some(DoorRefusal::Locked)
        );

        // Owner with locked ignition -> still refused.
        w.vehicle_mut(id).identity = Some(VehicleIdentity {
            name: None,
            owner: Some(YOUR_FOLLOWERS.to_owned()),
            old_owner: None,
            theft_time: None,
        });
        w.vehicle_mut(id).set_ignition(|ig| ig.locked = true);
        assert_eq!(
            w.door_refusal(here, door_at, true),
            Some(DoorRefusal::Locked)
        );

        // Owner with unlocked ignition -> allowed, and opening clears lock.
        w.vehicle_mut(id).set_ignition(|ig| ig.locked = false);
        assert_eq!(w.door_refusal(here, door_at, true), None);
        assert!(w.use_vehicle_door(here, door_at, true));
        assert!(!w.vehicle_door_locked(door_at));
        assert_eq!(w.vehicle_door(door_at), Some(true));

        // Verify eligibility rules and linked panel open/unlock behavior.
        let mut opened = 0usize;
        let mut locked_seen = 0usize;
        for seed in 1u64..=80 {
            let mut v = w
                .instantiate_vehicle("v_std", Point { x: 10, y: 10 }, Direction::East, 0)
                .unwrap();
            let mut r = Random(seed);
            v.init_door_fittings(&cat, true, &mut r);
            // nolock & curtain must never be locked.
            for p in &v.parts {
                if p.part == "nolock" || p.part == "curtain" {
                    assert!(!p.systems.is_locked());
                }
                if p.systems.is_open() {
                    assert!(!p.systems.is_locked());
                }
            }
            let panels: Vec<bool> = v
                .parts
                .iter()
                .filter(|p| p.part == "panel")
                .map(|p| p.systems.is_open())
                .collect();
            assert_eq!(
                panels[0], panels[1],
                "linked MULTISQUARE panels open together"
            );
            if v.parts[door_idx].systems.is_open() {
                opened += 1;
            }
            if v.parts[door_idx].systems.is_locked() {
                locked_seen += 1;
            }
        }
        assert!(
            opened > 0 && opened < 80,
            "expected ~1/4 open, got {opened}/80"
        );
        assert!(locked_seen > 0, "expected closed eligible doors to lock");
    }

    /// Picking a car door rings the alarm in BN only when the attempt is
    /// loud (`lock + 1d30 > pick roll`): some seeds ring, some do not.
    #[test]
    fn a_loud_pick_sets_off_the_car_alarm() {
        let map = json!({"rows": vec![".".repeat(30); 30], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let mut w = World::new(spec.build(catalog()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.set_survivor(Survivor::new(catalog())).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_vehicles(catalog().vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        let id = w
            .spawn_vehicle("car", Point { x: 12, y: 12 }, Direction::East, 50)
            .unwrap();
        let data = w.parts_data().clone();
        let v = w.vehicle(id).unwrap();
        let (door, at) = v
            .parts
            .iter()
            .enumerate()
            .find_map(|(i, p)| {
                let def = &data.parts()[&p.part];
                (def.flags.contains("OPENABLE") && !def.flags.contains("CURTAIN"))
                    .then(|| (i, v.position(p.offset).unwrap()))
            })
            .unwrap();
        w.vehicle_mut(id).parts[door].systems.set_locked(true);
        w.player = Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find(|&p| w.vehicle_at(p).is_none())
            .unwrap();
        let pick = catalog().item_kind("picklocks").unwrap();
        let tool = w.give_starting_item(pick).unwrap();
        let rang: Vec<bool> = (0..40)
            .map(|seed| {
                let mut tried = w.clone();
                tried.pick_vehicle_door(at, Some(tool), seed).unwrap();
                tried.vehicle(id).unwrap().alarm()
            })
            .collect();
        assert!(rang.contains(&true) && rang.contains(&false), "{rang:?}");
    }
}
